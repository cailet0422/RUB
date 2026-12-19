//! GitHub Releases updater shared by the stable and beta builds.
//! A feed change invalidates in-flight callbacks, downloads and ready stages.
mod channel;
mod stage;

use std::path::Path;
use std::process::Command;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::app::App;
use crate::hooks::run;
use crate::util;
use channel::{Channel, Release};
use stage::Stage;

pub const REPO: &str = "cailet0422/RUB";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub fn default_channel() -> String {
    Channel::installed().name().into()
}

// Respect the platform trust store, including managed desktops. Hostname
// validation and certificate checks remain mandatory across redirects.
fn agent() -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    ureq::Agent::config_builder()
        .middleware(crate::http_policy::route)
        .tls_config(tls)
        .https_only(true)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(40)))
        .timeout_global(Some(Duration::from_secs(90)))
        .build()
        .into()
}

fn testing() -> bool {
    std::env::var_os("RUB_UPDATE_TEST").is_some()
}

fn current() -> String {
    if testing()
        && let Ok(v) = std::env::var("RUB_FAKE_VERSION")
    {
        return v;
    }
    VERSION.to_string()
}

fn enabled() -> bool {
    testing()
        || (option_env!("RUB_LOCAL_ADBLOCK_BUILD").is_none()
            && !cfg!(debug_assertions)
            && std::env::var_os("RUB_DATA_DIR").is_none()
            && !std::env::args_os().any(|arg| arg == "--incognito"))
}

#[derive(Default)]
pub struct UpdateState {
    pub state: String,
    pub release: Option<Release>,
    error: String,
    progress: f64,
    last_check: Option<Instant>,
    cancelled: Arc<AtomicBool>,
    staged: Option<Stage>,
    pub restart: bool,
}

impl UpdateState {
    fn invalidate(&mut self) {
        self.cancelled.store(true, Ordering::Release);
        *self = Self::default();
    }

    fn owns(&self, token: &Arc<AtomicBool>) -> bool {
        Arc::ptr_eq(&self.cancelled, token) && !token.load(Ordering::Acquire)
    }

    /// Apply same-channel automatic updates on clean exit. A channel change
    /// always requires the user's explicit Restart action.
    pub fn finish(&mut self, auto: bool, relaunch: bool) {
        self.cancelled.store(true, Ordering::Release);
        let same = self
            .release
            .as_ref()
            .is_some_and(|r| r.channel == Channel::installed());
        let restart = self.restart || relaunch;
        if (self.restart || (auto && same))
            && let Some(stage) = self.staged.take()
        {
            match stage.apply(restart) {
                Ok(()) => return,
                Err(e) => util::log(|| format!("Cannot apply RUB update: {e}")),
            }
        }
        if restart && let Ok(exe) = util::app_exe() {
            let _ = restart_command(&exe, true).spawn();
        }
    }
}

// Leave the private launcher environment before executing a different version.
// Stable builds expect the user's original tool path on the first restart.
fn prepare_successor(command: &mut Command) {
    command
        .env_remove("RUB_BUNDLE_EXE")
        .env_remove("RUB_UPDATE_PREVIOUS");
    #[cfg(windows)]
    if util::bundle_exe().is_some() {
        if let Some(path) = std::env::var_os("RUB_USER_PATH") {
            command.env("PATH", path).env_remove("RUB_USER_PATH");
        }
        for name in [
            "GST_PLUGIN_SYSTEM_PATH",
            "GST_PLUGIN_SCANNER",
            "GST_REGISTRY",
        ] {
            command.env_remove(name).env_remove(format!("{name}_1_0"));
        }
    }
}

fn restart_command(path: &Path, restart: bool) -> Command {
    let mut command = Command::new(path);
    prepare_successor(&mut command);
    let pid = std::process::id().to_string();
    if restart {
        command.args(["--after-update", &pid, "--restore"]);
    } else {
        command.args(["--rub-update-cleanup", &pid]);
    }
    command
}

// Only direct invocations, never strings supplied as the URL argument.
pub fn handle_helper(args: &[String], runtime_ok: impl FnOnce() -> bool) -> bool {
    match args {
        [flag, version] if flag == "--rub-update-probe" => {
            let ok = version == VERSION && runtime_ok();
            std::process::exit(if ok { stage::PROBE_OK } else { 1 });
        }
        [flag, _] if flag == "--rub-update-cleanup" => {
            after_update(args);
            true
        }
        _ => false,
    }
}

pub fn after_update(args: &[String]) {
    let Some(i) = args
        .iter()
        .position(|a| matches!(a.as_str(), "--after-update" | "--rub-update-cleanup"))
    else {
        return;
    };
    let Some(pid) = args.get(i + 1).and_then(|p| p.parse::<u32>().ok()) else {
        return;
    };
    #[cfg(not(windows))]
    {
        let proc = std::path::PathBuf::from(format!("/proc/{pid}"));
        for _ in 0..150 {
            if !proc.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Threading::{
            OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
        };
        if let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            let _ = WaitForSingleObject(h, 15_000);
            let _ = windows::Win32::Foundation::CloseHandle(h);
        }
    }
    stage::cleanup_previous();
}

impl App {
    fn channel(&self) -> Channel {
        Channel::setting(&self.store.settings.update_channel)
    }

    pub fn update_json(&self) -> Value {
        let u = &self.update;
        json!({
            "current": current(),
            "channel": self.channel().name(),
            "buildChannel": Channel::installed().name(),
            "latest": u.release.as_ref().map(|r| &r.version),
            "page": u.release.as_ref().map(|r| r.page.clone()).unwrap_or_else(|| format!("https://github.com/{REPO}/releases")),
            "notes": u.release.as_ref().map(|r| &r.notes),
            "state": if u.state.is_empty() { "idle" } else { u.state.as_str() },
            "installing": u.restart,
            "error": u.error,
            "progress": u.progress,
            "auto": self.store.settings.auto_update,
            "enabled": enabled(),
        })
    }

    fn push_update(&mut self) {
        let data = self.update_json();
        self.pages_send("update", data.clone());
        self.ui_send_all("update", data);
    }

    fn update_toast(&mut self, ready: bool, manual: bool) {
        let Some(release) = &self.update.release else {
            return;
        };
        let data = json!({"version": release.version, "ready":ready, "manual":manual,
            "channel": release.channel.name(), "buildChannel": Channel::installed().name()});
        self.toast("update", data);
    }

    pub(crate) fn update_preferences_changed(&mut self, channel_changed: bool) {
        if self.update.restart {
            return;
        }
        self.update.invalidate();
        if self.popup.kind == "toast" && self.popup.visible {
            self.hide_popup();
        }
        self.push_update();
        if channel_changed || self.store.settings.auto_update {
            self.update_check(false);
        }
    }

    pub fn update_check(&mut self, manual: bool) {
        if self.update.restart
            || matches!(
                self.update.state.as_str(),
                "checking" | "downloading" | "ready"
            )
        {
            return;
        }
        self.update.invalidate();
        let token = self.update.cancelled.clone();
        let channel = self.channel();
        self.update.state = "checking".into();
        self.update.last_check = Some(Instant::now());
        self.push_update();
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let result = channel::check(channel);
            run(&proxy, move |app| {
                if app.update.owns(&token) && app.channel() == channel {
                    app.on_update_checked(result, manual);
                }
            });
        });
    }

    fn on_update_checked(&mut self, result: Result<Option<Release>, String>, manual: bool) {
        match result {
            Ok(None) => self.update.state = "uptodate".into(),
            Ok(Some(release)) => {
                let same = release.channel == Channel::installed();
                self.update.release = Some(release);
                if enabled() && stage::can_write() {
                    self.update.state = "available".into();
                    if same && self.store.settings.auto_update {
                        self.update_download();
                        return;
                    }
                    self.update_toast(false, false);
                } else {
                    self.update.state = "manual".into();
                    if manual || enabled() {
                        self.update_toast(false, true);
                    }
                }
            }
            Err(e) => {
                self.update.error = e;
                self.update.state = "error".into();
            }
        }
        self.push_update();
    }

    pub fn update_download(&mut self) {
        if !enabled() || self.update.restart || self.update.state != "available" {
            return;
        }
        let Some(release) = self.update.release.clone() else {
            return;
        };
        if release.channel != self.channel() {
            return;
        }
        let token = self.update.cancelled.clone();
        self.update.state = "downloading".into();
        self.update.progress = 0.0;
        self.push_update();
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let progress = |value| {
                let ticket = token.clone();
                run(&proxy, move |app| {
                    if app.update.owns(&ticket) && app.update.state == "downloading" {
                        app.update.progress = value;
                        app.push_update();
                    }
                });
            };
            let result = stage::download(&release, &token, &progress);
            run(&proxy, move |app| {
                if !app.update.owns(&token) || app.channel() != release.channel {
                    return;
                }
                match result {
                    Ok(stage) => {
                        app.update.staged = Some(stage);
                        app.update.state = "ready".into();
                        app.update.progress = 1.0;
                        app.update_toast(true, false);
                    }
                    Err(e) => {
                        app.update.state = "error".into();
                        app.update.error = e;
                    }
                }
                app.push_update();
            });
        });
    }

    pub fn update_restart(&mut self) {
        if enabled()
            && self.update.staged.is_some()
            && self.update.state == "ready"
            && self
                .update
                .release
                .as_ref()
                .is_some_and(|r| r.channel == self.channel())
        {
            self.update.restart = true;
            self.push_update();
            self.exiting = true;
        }
    }

    pub fn update_tick(&mut self) {
        if !self.store.settings.auto_update || !enabled() {
            return;
        }
        let due = self.update.last_check.map_or(self.tick >= 20, |t| {
            t.elapsed() > Duration::from_secs(6 * 3600)
        });
        if due {
            self.update_check(false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feed_switch_cancels_progress_completion_and_stale_actions() {
        let mut update = UpdateState::default();
        let old = update.cancelled.clone();
        update.state = "downloading".into();
        assert!(update.owns(&old));
        update.invalidate();
        assert!(!update.owns(&old));
        assert!(old.load(Ordering::Acquire));
        assert!(update.release.is_none() && update.staged.is_none());
        assert!(!update.restart && update.state.is_empty());
    }

    #[test]
    fn unknown_preferences_fail_to_stable_and_new_profiles_follow_the_build() {
        assert_eq!(Channel::setting("Beta"), Channel::Stable);
        assert_eq!(Channel::setting("beta"), Channel::Beta);
        assert_eq!(
            crate::store::Settings::default().update_channel,
            default_channel()
        );
    }
}
