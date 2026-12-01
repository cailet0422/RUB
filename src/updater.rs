//! Auto update from GitHub Releases.
//!
//! 1. Ask the GitHub API for the latest release of `REPO`.
//! 2. Download `rub.exe` next to the running exe as `rub.exe.new`, checking the
//!    SHA-256 digest GitHub publishes for the asset.
//! 3. On restart: running exe -> `rub.exe.old`, new -> `rub.exe`, start it, exit.
//!    The new process waits for the old one to quit, then deletes `rub.exe.old`.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::app::App;
use crate::hooks::run;
use crate::util;

pub const REPO: &str = "cailet0422/RUB";
/// The release asset this build replaces itself with.
pub const ASSET: &str = if cfg!(windows) { "rub.exe" } else { "rub-linux-x64" };
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Default)]
pub struct Release {
    pub version: String,
    pub url: String,
    pub digest: String,
    pub page: String,
    pub notes: String,
}

#[derive(Default)]
pub struct UpdateState {
    /// idle | checking | uptodate | available | downloading | ready | error | manual
    pub state: String,
    pub release: Option<Release>,
    pub error: String,
    pub progress: f64,
    pub last_check: Option<Instant>,
    pub restart: bool,
}

fn parse_ver(s: &str) -> (u64, u64, u64) {
    let mut it = s.trim().trim_start_matches(['v', 'V']).split(['.', '-', '+']).map(|p| p.parse::<u64>().unwrap_or(0));
    (it.next().unwrap_or(0), it.next().unwrap_or(0), it.next().unwrap_or(0))
}

/// Running version (`RUB_FAKE_VERSION` lets tests pretend to be older).
pub fn current() -> String {
    std::env::var("RUB_FAKE_VERSION").unwrap_or_else(|_| VERSION.to_string())
}

pub fn newer(remote: &str, local: &str) -> bool {
    parse_ver(remote) > parse_ver(local)
}

/// Whether this copy may replace itself (not a dev build or test profile).
pub fn enabled() -> bool {
    std::env::var_os("RUB_UPDATE_TEST").is_some() || (option_env!("RUB_LOCAL_ADBLOCK_BUILD").is_none()
        && !cfg!(debug_assertions) && std::env::var_os("RUB_DATA_DIR").is_none())
}

fn paths() -> Option<(PathBuf, PathBuf, PathBuf)> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?.to_path_buf();
    let name = exe.file_name()?.to_string_lossy().to_string();
    Some((exe, dir.join(format!("{name}.new")), dir.join(format!("{name}.old"))))
}

fn can_write_next_to_exe() -> bool {
    let Some((exe, _, _)) = paths() else { return false };
    let probe = exe.with_extension("write-test");
    let ok = std::fs::write(&probe, b"x").is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}

pub fn check() -> Result<Option<Release>, String> {
    let agent = util::agent();
    let mut r = agent
        .get(&format!("https://api.github.com/repos/{REPO}/releases/latest"))
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", "RUB-updater")
        .call()
        .map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_slice(&r.body_mut().with_config().limit(4 * 1024 * 1024).read_to_vec().map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let tag = v.get("tag_name").and_then(Value::as_str).unwrap_or("").to_string();
    if !newer(&tag, &current()) {
        return Ok(None);
    }
    let asset = v
        .get("assets")
        .and_then(Value::as_array)
        .and_then(|a| a.iter().find(|x| x.get("name").and_then(Value::as_str).map(|n| n.eq_ignore_ascii_case(ASSET)).unwrap_or(false)))
        .ok_or_else(|| format!("릴리즈에 {ASSET}가 없습니다"))?;
    Ok(Some(Release {
        version: tag.trim_start_matches(['v', 'V']).to_string(),
        url: asset.get("browser_download_url").and_then(Value::as_str).unwrap_or("").to_string(),
        digest: asset.get("digest").and_then(Value::as_str).unwrap_or("").trim_start_matches("sha256:").to_ascii_lowercase(),
        page: v.get("html_url").and_then(Value::as_str).unwrap_or("").to_string(),
        notes: v.get("body").and_then(Value::as_str).unwrap_or("").chars().take(4000).collect(),
    }))
}

/// Download and verify into `rub.exe.new`.
pub fn download(rel: &Release, progress: &dyn Fn(f64)) -> Result<(), String> {
    if rel.digest.len() != 64 {
        return Err("업데이트 파일의 SHA-256 정보가 없어 설치하지 않았습니다".into());
    }
    if !rel.url.starts_with("https://github.com/") {
        return Err("알 수 없는 다운로드 주소".into());
    }
    let (_, new, _) = paths().ok_or("실행 파일 위치를 찾을 수 없습니다")?;
    let tmp = new.with_extension("part");
    let resp = util::agent().get(&rel.url).header("User-Agent", "RUB-updater").call().map_err(|e| e.to_string())?;
    let total = resp.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
    let mut reader = resp.into_body().into_reader();
    let mut f = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 128 * 1024];
    let (mut got, mut last) = (0f64, Instant::now());
    loop {
        let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        f.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        got += n as f64;
        if total > 0.0 && last.elapsed() > Duration::from_millis(300) {
            last = Instant::now();
            progress(got / total);
        }
    }
    drop(f);
    let hex: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if hex != rel.digest {
        let _ = std::fs::remove_file(&tmp);
        return Err("다운로드한 파일의 SHA-256이 맞지 않아 설치하지 않았습니다".into());
    }
    let _ = std::fs::remove_file(&new);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755));
    }
    std::fs::rename(&tmp, &new).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn staged() -> bool {
    paths().map(|(_, n, _)| n.is_file()).unwrap_or(false)
}

/// Swap the files and start the new version (called while exiting).
pub fn apply_and_restart() -> Result<(), String> {
    let (exe, new, old) = paths().ok_or("path")?;
    if !new.is_file() {
        return Err("no staged update".into());
    }
    let _ = std::fs::remove_file(&old);
    std::fs::rename(&exe, &old).map_err(|e| e.to_string())?;
    if let Err(e) = std::fs::rename(&new, &exe) {
        let _ = std::fs::rename(&old, &exe);
        return Err(e.to_string());
    }
    let pid = std::process::id().to_string();
    std::process::Command::new(&exe).args(["--after-update", &pid, "--restore"]).spawn().map_err(|e| e.to_string())?;
    Ok(())
}

/// Start a new copy of RUB that restores the session once this one has exited.
pub fn relaunch() {
    if let Ok(exe) = std::env::current_exe() {
        let pid = std::process::id().to_string();
        let _ = std::process::Command::new(exe).args(["--after-update", &pid, "--restore"]).spawn();
    }
}

/// In a freshly started process: wait for the previous one, then clean up.
pub fn after_update(args: &[String]) {
    if let Some(i) = args.iter().position(|a| a == "--after-update") {
        if let Some(pid) = args.get(i + 1).and_then(|p| p.parse::<u32>().ok()) {
            #[cfg(not(windows))]
            {
                // The old process is gone once /proc/<pid> disappears.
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
                use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
                if let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
                    let _ = WaitForSingleObject(h, 15_000);
                    let _ = windows::Win32::Foundation::CloseHandle(h);
                }
            }
        }
    }
    if let Some((_, _, old)) = paths() {
        for _ in 0..10 {
            if !old.exists() || std::fs::remove_file(&old).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(300));
        }
    }
}

// ------------------------------------------------------------------ App integration

impl App {
    pub fn update_json(&self) -> Value {
        let u = &self.update;
        json!({
            "current": current(),
            "latest": u.release.as_ref().map(|r| r.version.clone()),
            "page": u.release.as_ref().map(|r| r.page.clone()).unwrap_or_else(|| format!("https://github.com/{REPO}/releases")),
            "notes": u.release.as_ref().map(|r| r.notes.clone()).unwrap_or_default(),
            "state": if u.state.is_empty() { "idle" } else { u.state.as_str() },
            "error": u.error,
            "progress": u.progress,
            "auto": self.store.settings.auto_update,
            "enabled": enabled(),
        })
    }

    fn push_update(&mut self) {
        let v = self.update_json();
        self.pages_send("update", v.clone());
        self.ui_send_all("update", v);
    }

    /// Check GitHub for a newer version. `manual` = user pressed the button.
    pub fn update_check(&mut self, manual: bool) {
        if matches!(self.update.state.as_str(), "checking" | "downloading") {
            return;
        }
        self.update.state = "checking".into();
        self.update.error.clear();
        self.update.last_check = Some(Instant::now());
        self.push_update();
        let p = self.proxy.clone();
        std::thread::spawn(move || {
            let res = check();
            run(&p, move |app| app.on_update_checked(res, manual));
        });
    }

    fn on_update_checked(&mut self, res: Result<Option<Release>, String>, manual: bool) {
        match res {
            Ok(None) => {
                self.update.state = "uptodate".into();
                self.update.release = None;
            }
            Ok(Some(rel)) => {
                let v = rel.version.clone();
                self.update.release = Some(rel);
                if enabled() && can_write_next_to_exe() {
                    self.update.state = "available".into();
                    if self.store.settings.auto_update || manual {
                        self.update_download();
                        return;
                    }
                    self.toast("update", json!({ "version": v, "ready": false }));
                } else {
                    // Can't replace the exe here (dev build or protected folder): link to the page.
                    self.update.state = "manual".into();
                    if manual || enabled() {
                        self.toast("update", json!({ "version": v, "manual": true }));
                    }
                }
            }
            Err(e) => {
                self.update.state = "error".into();
                self.update.error = e;
            }
        }
        self.push_update();
    }

    pub fn update_download(&mut self) {
        if !enabled() {
            return;
        }
        let Some(rel) = self.update.release.clone() else { return };
        self.update.state = "downloading".into();
        self.update.progress = 0.0;
        self.push_update();
        let p = self.proxy.clone();
        std::thread::spawn(move || {
            let pp = std::sync::Mutex::new(p.clone());
            let prog = move |f: f64| {
                if let Ok(p) = pp.lock() {
                    run(&p, move |app| {
                        app.update.progress = f;
                        app.push_update();
                    });
                }
            };
            let res = download(&rel, &prog);
            run(&p, move |app| match res {
                Ok(()) => {
                    app.update.state = "ready".into();
                    app.update.progress = 1.0;
                    app.push_update();
                    app.toast("update", json!({ "version": rel.version, "ready": true }));
                }
                Err(e) => {
                    app.update.state = "error".into();
                    app.update.error = e;
                    app.push_update();
                }
            });
        });
    }

    /// Restart into the downloaded version.
    pub fn update_restart(&mut self) {
        if enabled() && staged() {
            self.update.restart = true;
            self.exiting = true;
        }
    }

    /// Periodic check (startup + every 6 hours).
    pub fn update_tick(&mut self) {
        if !self.store.settings.auto_update || !enabled() {
            return;
        }
        let due = match self.update.last_check {
            None => self.tick >= 20,
            Some(t) => t.elapsed() > Duration::from_secs(6 * 3600),
        };
        if due && self.update.state != "ready" {
            self.update_check(false);
        }
    }
}

