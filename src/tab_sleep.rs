//! Idle tabs. Hiding a Servo view throttles its timers and animation callbacks.
//! Only dropping a view releases the document, so check the page before doing so.

use std::time::{Duration, Instant};

#[cfg(windows)]
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

use crate::app::{App, Tab, Win, is_web, site_matches, zoom_site};
use crate::hooks::{WinKind, run};
use crate::store::Settings;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Action {
    Sleep,
    Unload,
    PressureUnload,
    ManualUnload,
}

fn low_memory(total: u64, available: u64) -> bool {
    total > 0 && available <= (total / 12).min(1024 * 1024 * 1024)
}

#[cfg(windows)]
fn system_under_pressure() -> bool {
    let mut status = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: dwLength is initialized to the size of our writable status buffer.
    unsafe { GlobalMemoryStatusEx(&mut status) }.is_ok() && low_memory(status.ullTotalPhys, status.ullAvailPhys)
}

#[cfg(not(windows))]
fn system_under_pressure() -> bool {
    std::fs::read_to_string("/proc/meminfo").is_ok_and(|data| linux_memory_pressure(&data))
}

#[cfg(any(not(windows), test))]
fn linux_memory_pressure(data: &str) -> bool {
    // MemAvailable includes reclaimable cache. MemFree alone would evict pages
    // needlessly on most Linux systems.
    let bytes = |key: &str| {
        let mut parts = data.lines().find_map(|line| line.strip_prefix(key))?.split_whitespace();
        let value = parts.next()?.parse::<u64>().ok()?;
        (parts.next() == Some("kB")).then_some(value)?.checked_mul(1024)
    };
    bytes("MemTotal:").zip(bytes("MemAvailable:")).is_some_and(|(total, available)| low_memory(total, available))
}

fn keep_awake(settings: &Settings, url: &str) -> bool {
    !settings.tab_keep_awake_sites.is_empty()
        && zoom_site(url)
            .is_some_and(|host| settings.tab_keep_awake_sites.iter().any(|entry| site_matches(&host, entry)))
}

fn eligible(settings: &Settings, win: &Win, tab: &Tab) -> bool {
    tab.id != win.active
        && !tab.pinned
        && !tab.audio
        && !tab.loading
        && tab.wv.is_some()
        && !keep_awake(settings, &tab.url)
}

fn can_unload(win: &Win, tab: &Tab) -> bool {
    // Source tabs, blob URLs, the browser's own tools and local viewers cannot
    // necessarily be recreated from their address alone.
    win.kind != WinKind::Incognito && is_web(&tab.url)
}

pub(crate) const CHECK_TIMEOUT: Duration = Duration::from_secs(5);

pub(crate) fn can_discard(settings: &Settings, win: &Win, tab: &Tab) -> bool {
    eligible(settings, win, tab) && can_unload(win, tab)
}

fn action(settings: &Settings, win: &Win, tab: &Tab, pressure: bool) -> Option<Action> {
    if !eligible(settings, win, tab) {
        return None;
    }
    idle_action(settings, tab.hidden_since?.elapsed(), can_unload(win, tab), tab.suspended, pressure)
}

fn idle_action(
    settings: &Settings,
    age: Duration,
    discardable: bool,
    suspended: bool,
    pressure: bool,
) -> Option<Action> {
    let due = |minutes: u32| minutes > 0 && age >= Duration::from_secs(u64::from(minutes) * 60);
    if discardable && due(settings.tab_discard_minutes) {
        return Some(Action::Unload);
    }
    if discardable && pressure && settings.tab_sleep_on_pressure && age >= Duration::from_secs(60) {
        return Some(Action::PressureUnload);
    }
    (!suspended && due(settings.tab_sleep_minutes)).then_some(Action::Sleep)
}

impl App {
    pub(crate) fn sleep_tabs(&mut self) {
        let settings = &self.store.settings;
        let pressure = settings.tab_sleep_on_pressure && system_under_pressure();
        let mut candidates = Vec::new();
        let mut oldest = None;
        for win in &self.wins {
            for tab in &win.tabs {
                match action(settings, win, tab, pressure) {
                    Some(Action::PressureUnload) => {
                        // Rotate past tabs vetoed by an editor, frame or media.
                        let rank = (tab.last_sleep_check, tab.hidden_since, tab.id);
                        if oldest.is_none_or(|other| rank < other) {
                            oldest = Some(rank);
                        }
                    }
                    Some(request) => candidates.push((tab.id, request)),
                    None => {}
                }
            }
        }
        if let Some((_, _, id)) = oldest {
            candidates.push((id, Action::PressureUnload));
        }
        for (id, request) in candidates {
            self.check_sleep_candidate(id, request);
        }
    }

    /// The returned instant identifies an outstanding safety check. Only a
    /// subsequent positive reply authorizes releasing this document.
    pub(crate) fn request_discard(&mut self, id: u64) -> Option<Instant> {
        if !self.still_eligible(id, Action::ManualUnload) {
            return None;
        }
        self.check_sleep_candidate(id, Action::ManualUnload)
    }

    fn check_sleep_candidate(&mut self, id: u64, request: Action) -> Option<Instant> {
        let proxy = self.proxy.clone();
        let tab = self.tab_mut(id)?;
        let wv = tab.wv.as_ref()?;
        let check = Instant::now();
        let view = wv.inner().id();
        let document = wv.document_epoch();
        tab.last_sleep_check = Some(check);
        // Read the offsets in the same script turn as the last form check.
        let probe = concat!("(", include_str!("tab_sleep_probe.js"), ") && [window.scrollX,window.scrollY]");
        wv.evaluate_script_with_callback(probe, move |reply| {
            let scroll = serde_json::from_str::<[f64; 2]>(&reply).ok();
            let quiet = scroll.is_some();
            if !quiet && request != Action::ManualUnload {
                return;
            }
            run(&proxy, move |app| {
                let success = quiet
                    && check.elapsed() < CHECK_TIMEOUT
                    && app.finish_sleep_check(id, request, check, view, document, scroll.unwrap_or_default());
                if request == Action::ManualUnload {
                    app.discard_checked(id, check, success);
                }
            });
        });
        Some(check)
    }

    fn finish_sleep_check(
        &mut self,
        id: u64,
        request: Action,
        check: Instant,
        view: servo::WebViewId,
        document: u64,
        [x, y]: [f64; 2],
    ) -> bool {
        // Re-check after the asynchronous round trip, including tab activation,
        // navigation, settings changes and view replacement.
        if !self.still_eligible(id, request) {
            return false;
        }
        let Some(tab) = self.tab_mut(id) else { return false };
        let Some(wv) = &tab.wv else { return false };
        if tab.last_sleep_check != Some(check) || !wv.matches_document(view, document) {
            return false;
        }
        tab.suspended = true;
        if request == Action::Sleep {
            wv.inner().hide();
        } else {
            tab.discarded_scroll = (x != 0.0 || y != 0.0).then(|| (tab.url.clone(), x, y));
            tab.discarded_history = Some(crate::engine::tools::retain_history(wv, false));
            tab.wv = None;
            tab.pw = None;
            tab.can_back = false;
            tab.can_fwd = false;
            tab.media.clear();
        }
        self.push_tab(id);
        true
    }

    pub(crate) fn restore_discarded_scroll(&mut self, id: u64) {
        let Some(tab) = self.tab_mut(id) else { return };
        let Some((url, x, y)) = tab.discarded_scroll.take() else { return };
        if tab.url == url
            && let Some(wv) = &tab.wv
            && wv.inner().url().is_some_and(|current| current.as_str() == url)
        {
            wv.evaluate_script(&format!("{}({x},{y})", include_str!("engine/restore_scroll.js")));
        }
    }

    fn still_eligible(&self, id: u64, request: Action) -> bool {
        let Some(win) = self.win_of_tab(id).and_then(|id| self.win(id)) else { return false };
        let Some(tab) = win.tabs.iter().find(|tab| tab.id == id) else { return false };
        let settings = &self.store.settings;
        if request == Action::ManualUnload {
            return can_discard(settings, win, tab);
        }
        action(settings, win, tab, request == Action::PressureUnload) == Some(request)
    }

    pub(crate) fn resume_keep_awake_sites(&mut self) {
        let mut changed = Vec::new();
        for win in &mut self.wins {
            for tab in &mut win.tabs {
                if !keep_awake(&self.store.settings, &tab.url) {
                    continue;
                }
                tab.last_sleep_check = None;
                if tab.suspended && tab.wv.is_some() {
                    tab.suspended = false;
                    changed.push(tab.id);
                }
            }
        }
        for id in changed {
            self.push_tab(id);
        }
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
    fn linux_counts_reclaimable_cache_and_requires_valid_units() {
        assert!(linux_memory_pressure("MemTotal: 8000000 kB\nMemAvailable: 200000 kB\n"));
        assert!(!linux_memory_pressure("MemTotal: 8000000 kB\nMemFree: 1 kB\nMemAvailable: 2100000 kB\n"));
        assert!(!linux_memory_pressure("MemTotal: 8000000 kB\nMemFree: 1 kB\n"));
        assert!(!linux_memory_pressure("MemTotal: 8000000 kB\nMemAvailable: 1 GB\n"));
        assert!(!linux_memory_pressure("MemTotal: 18446744073709551615 kB\nMemAvailable: 1 kB\n"));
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
    fn pressure_works_on_sleeping_tabs_and_never_discards_private_pages() {
        let mut settings = Settings::default();
        let minute = Duration::from_secs(60);
        assert_eq!(idle_action(&settings, minute / 2, true, false, true), None);
        assert_eq!(idle_action(&settings, minute, true, false, true), Some(Action::PressureUnload));
        assert_eq!(idle_action(&settings, minute, true, true, true), Some(Action::PressureUnload));
        assert_eq!(idle_action(&settings, minute, false, false, true), None);
        assert_eq!(idle_action(&settings, minute, true, false, false), None);
        settings.tab_sleep_on_pressure = false;
        assert_eq!(idle_action(&settings, minute, true, false, true), None);
        assert_eq!(idle_action(&settings, minute * 10, true, false, true), Some(Action::Sleep));
        assert_eq!(idle_action(&settings, minute * 60, true, true, false), Some(Action::Unload));
        assert_eq!(idle_action(&settings, minute * 60, false, true, true), None);
        settings.tab_discard_minutes = 0;
        settings.tab_sleep_minutes = 0;
        assert_eq!(idle_action(&settings, minute * 600, true, false, true), None);
    }
}
