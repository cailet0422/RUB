use std::time::{Duration, Instant};

use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_3;
use webview2_com::TrySuspendCompletedHandler;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::core::{BOOL, Interface};
use wry::WebViewExtWindows;

use crate::app::{App, Tab, Win, zoom_site};
use crate::hooks::{WinKind, resume, run};
use crate::store::Settings;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Action { Sleep, Unload, PressureSleep }

fn low_memory(total: u64, available: u64) -> bool {
    total > 0 && available <= (total / 12).min(1024 * 1024 * 1024)
}

pub(crate) fn system_under_pressure() -> bool {
    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default()
    };
    unsafe { GlobalMemoryStatusEx(&mut status) }.is_ok() && low_memory(status.ullTotalPhys, status.ullAvailPhys)
}

fn keep_awake(settings: &Settings, url: &str) -> bool {
    !settings.tab_keep_awake_sites.is_empty() && zoom_site(url).is_some_and(|host|
        settings.tab_keep_awake_sites.iter().any(|entry| crate::app::site_matches(&host, entry)))
}

fn action(settings: &Settings, win: &Win, tab: &Tab, pressure: bool) -> Option<Action> {
    if tab.id == win.active || tab.audio || tab.loading || tab.wv.is_none() || keep_awake(settings, &tab.url) {
        return None;
    }
    idle_action(settings, tab.hidden_since?.elapsed(), win.kind, tab.pinned, tab.suspended, pressure)
}

fn idle_action(settings: &Settings, age: Duration, kind: WinKind, pinned: bool, suspended: bool, pressure: bool) -> Option<Action> {
    let due = |minutes: u32| minutes > 0 && age >= Duration::from_secs(u64::from(minutes) * 60);
    if kind != WinKind::Incognito && due(settings.tab_discard_minutes) { return Some(Action::Unload); }
    if suspended { return None; }
    if due(settings.tab_sleep_minutes) { return Some(Action::Sleep); }
    (pressure && settings.tab_sleep_on_pressure && !pinned && age >= Duration::from_secs(60))
        .then_some(Action::PressureSleep)
}

impl App {
    pub(crate) fn sleep_tabs(&mut self) {
        let settings = &self.store.settings;
        let pressure = settings.tab_sleep_on_pressure && system_under_pressure();
        let mut candidates = Vec::new();
        let mut oldest = None;
        for win in &self.wins {
            for tab in &win.tabs {
                if self.tab_downloading(tab.id) { continue; }
                match action(settings, win, tab, pressure) {
                    Some(Action::PressureSleep) => {
                        // Rotate past tabs whose media or frames prevented a previous attempt.
                        let rank = (tab.last_sleep_check, tab.hidden_since, tab.id);
                        if oldest.is_none_or(|other| rank < other) { oldest = Some(rank); }
                    }
                    Some(request) => candidates.push((tab.id, request)),
                    None => {}
                }
            }
        }
        if let Some((_, _, id)) = oldest { candidates.push((id, Action::PressureSleep)); }
        for (id, request) in candidates { self.check_sleep_candidate(id, request); }
    }

    fn check_sleep_candidate(&mut self, id: u64, request: Action) {
        let proxy = self.proxy.clone();
        let Some(tab) = self.tab_mut(id) else { return };
        let Some(wv) = &tab.wv else { return };
        let check = Instant::now();
        tab.last_sleep_check = Some(check);
        if tab.suspended && request == Action::Unload {
            // A navigation can wake WebView2 without a visible tab switch.
            let mut suspended = BOOL::default();
            let asleep = wv.webview().cast::<ICoreWebView2_3>().is_ok_and(|core|
                unsafe { core.IsSuspended(&mut suspended) }.is_ok() && suspended.as_bool());
            if asleep {
                tab.wv = None;
                tab.pw = None;
                self.push_tab(id);
                return;
            }
            tab.suspended = false;
        }
        let _ = wv.evaluate_script_with_callback(include_str!("tab_sleep_probe.js"), move |reply| {
            if reply == "true" { run(&proxy, move |app| app.suspend_idle_tab(id, check, request)); }
        });
    }

    fn eligible_after_check(&self, id: u64, check: Instant, request: Action) -> bool {
        let Some(win) = self.win_of_tab(id).and_then(|id| self.win(id)) else { return false };
        let Some(tab) = win.tabs.iter().find(|tab| tab.id == id) else { return false };
        !self.tab_downloading(id) && tab.last_sleep_check == Some(check)
            && action(&self.store.settings, win, tab, request == Action::PressureSleep) == Some(request)
    }

    fn suspend_idle_tab(&mut self, id: u64, check: Instant, request: Action) {
        if !self.eligible_after_check(id, check, request) { return; }
        let Some(wv) = self.tab(id).and_then(|tab| tab.wv.as_ref()) else { return };
        let Ok(core) = wv.webview().cast::<ICoreWebView2_3>() else { return };
        let proxy = self.proxy.clone();
        // WebView2 can veto suspension, for example during media capture.
        let handler = TrySuspendCompletedHandler::create(Box::new(move |hr, success| {
            if hr.is_ok() && success {
                run(&proxy, move |app| {
                    let accept = app.eligible_after_check(id, check, request);
                    let Some(tab) = app.tab_mut(id) else { return };
                    if !accept {
                        if !tab.suspended && let Some(wv) = &tab.wv { resume(wv); }
                        return;
                    }
                    tab.suspended = true;
                    if request == Action::Unload {
                        tab.wv = None;
                        tab.pw = None;
                    }
                    app.push_tab(id);
                });
            }
            Ok(())
        }));
        unsafe { let _ = core.TrySuspend(&handler); }
    }

    pub(crate) fn resume_keep_awake_sites(&mut self) {
        let mut changed = Vec::new();
        for win in &mut self.wins {
            for tab in &mut win.tabs {
                if !keep_awake(&self.store.settings, &tab.url) { continue; }
                tab.last_sleep_check = None;
                if tab.suspended && let Some(wv) = &tab.wv {
                    resume(wv);
                    tab.suspended = false;
                    changed.push(tab.id);
                }
            }
        }
        for id in changed { self.push_tab(id); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn needs_both_relative_and_absolute_physical_memory_pressure() {
        const GIB: u64 = 1 << 30;
        assert!(!low_memory(0, 0));
        assert!(!low_memory(64 * GIB, 2 * GIB));
        assert!(!low_memory(4 * GIB, GIB / 2));
        assert!(low_memory(4 * GIB, GIB / 4));
        assert!(low_memory(64 * GIB, GIB));
    }

    #[test]
    fn older_profiles_and_exact_site_boundaries() {
        let mut settings: Settings = serde_json::from_str(r#"{"tab_sleep_minutes":0}"#).unwrap();
        assert_eq!(settings.tab_sleep_minutes, 0);
        assert!(settings.tab_sleep_on_pressure);
        assert!(settings.tab_keep_awake_sites.is_empty());
        settings.tab_keep_awake_sites.push("example.org".into());
        assert!(keep_awake(&settings, "https://sub.example.org:8080/page"));
        assert!(!keep_awake(&settings, "https://notexample.org/page"));
    }

    #[test]
    fn pressure_only_suspends_idle_unpinned_tabs_and_preserves_timers() {
        let mut settings = Settings::default();
        let age = Duration::from_secs(60);
        assert_eq!(idle_action(&settings, age / 2, WinKind::Normal, false, false, true), None);
        assert_eq!(idle_action(&settings, age, WinKind::Normal, false, false, true), Some(Action::PressureSleep));
        assert_eq!(idle_action(&settings, age, WinKind::Normal, true, false, true), None);
        assert_eq!(idle_action(&settings, age, WinKind::Normal, false, false, false), None);
        settings.tab_sleep_on_pressure = false;
        assert_eq!(idle_action(&settings, age, WinKind::Normal, false, false, true), None);
        assert_eq!(idle_action(&settings, age * 10, WinKind::Normal, false, false, true), Some(Action::Sleep));
        assert_eq!(idle_action(&settings, age * 60, WinKind::Normal, false, true, false), Some(Action::Unload));
        assert_eq!(idle_action(&settings, age * 60, WinKind::Incognito, false, true, false), None);
    }
}
