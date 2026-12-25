//! RUB's own task manager: one memory figure for RUB *and* its web engine, split
//! per tab, so nothing has to be added up across processes by hand.
//!
//! Memory is the process's private working set — the same number as the
//! "Memory" column in Windows Task Manager (Linux: private resident memory).
//!
//! - Windows: WebView2 lists its processes together with the frames each one
//!   runs; frames are matched to tabs by the main frame id.
//! - Linux: WebKitGTK has no such list, so RUB walks its own child processes;
//!   the total is exact, the per-tab split is not available.

use std::collections::HashMap;
use std::time::Instant;

use serde_json::{Value, json};

use crate::app::App;
use crate::hooks::{Src, WinKind};

/// Who a renderer works for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Owner {
    Tab(u64),
    /// RUB's own screens: tab strip, toolbar, menus.
    Ui,
    Ext,
}

/// One engine (or RUB) process.
#[derive(Clone, Debug)]
pub struct Proc {
    pub pid: u32,
    /// browser | gpu | renderer | utility | helper | rub
    pub kind: &'static str,
    pub owners: Vec<Owner>,
}

/// CPU time samples for the % column: pid -> (when, total cpu time in 100 ns).
#[derive(Default)]
pub struct TaskState {
    pub cpu: HashMap<u32, (Instant, u64)>,
    pub last_total: Option<u64>,
}

// ------------------------------------------------------------------ process stats

/// (private working set bytes, total cpu time in 100 ns units)
#[cfg(windows)]
fn stats(pid: u32) -> Option<(u64, u64)> {
    use windows::Win32::Foundation::{CloseHandle, FILETIME};
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2};
    use windows::Win32::System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut pmc = PROCESS_MEMORY_COUNTERS_EX2 { cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32, ..Default::default() };
        let mem = GetProcessMemoryInfo(h, &mut pmc as *mut _ as *mut PROCESS_MEMORY_COUNTERS, pmc.cb).ok().map(|_| pmc.PrivateWorkingSetSize as u64);
        let (mut c, mut e, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
        let ft = |f: FILETIME| ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64;
        let cpu = GetProcessTimes(h, &mut c, &mut e, &mut k, &mut u).ok().map(|_| ft(k) + ft(u)).unwrap_or(0);
        let _ = CloseHandle(h);
        Some((mem?, cpu))
    }
}

#[cfg(not(windows))]
fn stats(pid: u32) -> Option<(u64, u64)> {
    // Private_Clean + Private_Dirty (kB) from smaps_rollup; CPU from /proc/<pid>/stat.
    let roll = std::fs::read_to_string(format!("/proc/{pid}/smaps_rollup")).ok()?;
    let mut kb = 0u64;
    for l in roll.lines() {
        if l.starts_with("Private_Clean:") || l.starts_with("Private_Dirty:") {
            kb += l.split_whitespace().nth(1).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
        }
    }
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let rest = stat.rsplit_once(')').map(|(_, r)| r).unwrap_or("");
    let f: Vec<&str> = rest.split_whitespace().collect();
    // after ')': state(0) ppid(1) ... utime(11) stime(12)
    let ticks = f.get(11).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0) + f.get(12).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
    let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1) as u64;
    Some((kb * 1024, ticks * 10_000_000 / hz))
}

/// Linux: every process started by RUB (WebKit's web, network and GPU processes).
#[cfg(not(windows))]
fn child_procs() -> Vec<Proc> {
    let me = std::process::id();
    let mut parent: HashMap<u32, u32> = HashMap::new();
    let mut comm: HashMap<u32, String> = HashMap::new();
    if let Ok(rd) = std::fs::read_dir("/proc") {
        for e in rd.flatten() {
            let Some(pid) = e.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else { continue };
            let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else { continue };
            let ppid = stat.rsplit_once(')').and_then(|(_, r)| r.split_whitespace().nth(1)).and_then(|v| v.parse::<u32>().ok()).unwrap_or(0);
            parent.insert(pid, ppid);
            comm.insert(pid, std::fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default().trim().to_string());
        }
    }
    let descends = |mut p: u32| {
        for _ in 0..16 {
            match parent.get(&p) {
                Some(&pp) if pp == me => return true,
                Some(&pp) if pp > 1 => p = pp,
                _ => return false,
            }
        }
        false
    };
    let mut out = vec![];
    for (&pid, c) in &comm {
        if pid != me && descends(pid) {
            let kind = if c.starts_with("WebKitWebProces") {
                "renderer"
            } else if c.starts_with("WebKitNetworkPr") {
                "utility"
            } else if c.starts_with("WebKitGPUProces") {
                "gpu"
            } else {
                "helper"
            };
            out.push(Proc { pid, kind, owners: vec![] });
        }
    }
    out
}

/// Engine processes WebView2 doesn't list (its crash reporter): children of the
/// engine's browser process that aren't in the list yet.
#[cfg(windows)]
fn unlisted_children(procs: &[Proc]) -> Vec<Proc> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
    let parents: Vec<u32> = procs.iter().filter(|p| p.kind == "browser").map(|p| p.pid).collect();
    let known: std::collections::HashSet<u32> = procs.iter().map(|p| p.pid).collect();
    let mut out = vec![];
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut ok = Process32FirstW(snap, &mut e).is_ok();
        while ok {
            if parents.contains(&e.th32ParentProcessID) && !known.contains(&e.th32ProcessID) {
                out.push(Proc { pid: e.th32ProcessID, kind: "helper", owners: vec![] });
            }
            ok = Process32NextW(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    out
}

/// Main frame id of a WebView2 webview (matches the frame ids in the process list).
#[cfg(windows)]
fn main_frame_id(wv: &wry::WebView) -> Option<u32> {
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_20;
    use windows::core::Interface;
    use wry::WebViewExtWindows;
    let mut id = 0u32;
    unsafe { wv.webview().cast::<ICoreWebView2_20>().ok()?.FrameId(&mut id).ok()? };
    Some(id)
}

// ------------------------------------------------------------------ App integration

impl App {
    /// Frame id -> owner, for every live webview.
    #[cfg(windows)]
    fn frame_owners(&self) -> HashMap<u32, Owner> {
        let mut m = HashMap::new();
        for w in &self.wins {
            if let Some(f) = main_frame_id(&w.ui) {
                m.insert(f, Owner::Ui);
            }
            for t in &w.tabs {
                if let Some(f) = t.wv.as_ref().and_then(main_frame_id) {
                    m.insert(f, Owner::Tab(t.id));
                }
            }
        }
        if let Some(f) = self.spare_view().and_then(main_frame_id) {
            m.insert(f, Owner::Ui);
        }
        if let Some(f) = self.popup.wv.as_ref().and_then(main_frame_id) {
            m.insert(f, Owner::Ui);
        }
        if let Some(f) = self.ext_popup.wv.as_ref().and_then(main_frame_id) {
            m.insert(f, Owner::Ext);
        }
        m
    }

    /// Answer `task_info` (asynchronously on Windows: WebView2 builds the list).
    pub fn task_info(&mut self, reply: Option<(Src, u64)>) {
        #[cfg(windows)]
        {
            use webview2_com::GetProcessExtendedInfosCompletedHandler;
            use webview2_com::Microsoft::Web::WebView2::Win32::*;
            use windows::core::Interface;
            let owners = self.frame_owners();
            let Ok(env13) = self.env.cast::<ICoreWebView2Environment13>() else {
                self.finish_task_info(vec![], reply);
                return;
            };
            let p = self.proxy.clone();
            let handler = GetProcessExtendedInfosCompletedHandler::create(Box::new(move |hr, list| {
                let mut procs = vec![];
                if let (Ok(()), Some(list)) = (hr, list) {
                    unsafe {
                        let mut n = 0u32;
                        let _ = list.Count(&mut n);
                        for i in 0..n {
                            let Ok(x) = list.GetValueAtIndex(i) else { continue };
                            let Ok(info) = x.ProcessInfo() else { continue };
                            let (mut pid, mut kind) = (0i32, COREWEBVIEW2_PROCESS_KIND::default());
                            let _ = info.ProcessId(&mut pid);
                            let _ = info.Kind(&mut kind);
                            let kind = match kind {
                                COREWEBVIEW2_PROCESS_KIND_BROWSER => "browser",
                                COREWEBVIEW2_PROCESS_KIND_GPU => "gpu",
                                COREWEBVIEW2_PROCESS_KIND_RENDERER => "renderer",
                                COREWEBVIEW2_PROCESS_KIND_UTILITY => "utility",
                                _ => "helper",
                            };
                            let mut who: Vec<Owner> = vec![];
                            if let Ok(frames) = x.AssociatedFrameInfos() {
                                if let Ok(it) = frames.GetIterator() {
                                    let mut has = windows::core::BOOL::default();
                                    while it.HasCurrent(&mut has).is_ok() && has.as_bool() {
                                        if let Ok(f) = it.GetCurrent() {
                                            // Walk up to the top frame (iframes may run in their own process).
                                            let mut cur = f.cast::<ICoreWebView2FrameInfo2>().ok();
                                            let mut top_id = None;
                                            for _ in 0..32 {
                                                let Some(c) = cur.clone() else { break };
                                                let mut id = 0u32;
                                                let _ = c.FrameId(&mut id);
                                                top_id = Some(id);
                                                cur = c.ParentFrameInfo().ok().and_then(|p| p.cast::<ICoreWebView2FrameInfo2>().ok());
                                            }
                                            if let Some(o) = top_id.and_then(|id| owners.get(&id)) {
                                                if !who.contains(o) {
                                                    who.push(*o);
                                                }
                                            }
                                        }
                                        let mut more = windows::core::BOOL::default();
                                        if it.MoveNext(&mut more).is_err() || !more.as_bool() {
                                            break;
                                        }
                                    }
                                }
                            }
                            procs.push(Proc { pid: pid as u32, kind, owners: who });
                        }
                    }
                }
                crate::hooks::run(&p, move |app| app.finish_task_info(procs, reply));
                Ok(())
            }));
            unsafe {
                if env13.GetProcessExtendedInfos(&handler).is_err() {
                    self.finish_task_info(vec![], reply);
                }
            }
        }
        #[cfg(not(windows))]
        {
            let procs = child_procs();
            self.finish_task_info(procs, reply);
        }
    }

    fn finish_task_info(&mut self, procs: Vec<Proc>, reply: Option<(Src, u64)>) {
        #[cfg(windows)]
        let procs = {
            let mut procs = procs;
            let extra = unlisted_children(&procs);
            procs.extend(extra);
            procs
        };
        let v = self.task_report(procs);
        match reply {
            Some((s, r)) => self.respond(s, r, v),
            // A refresh for the menu: update its memory line in place.
            None => {
                if self.popup.visible && self.popup.kind == "menu" {
                    self.popup_eval(&format!("P.menuMemory({})", self.task.last_total.unwrap_or(0)));
                }
            }
        }
    }

    /// Data for the main menu popup.
    pub fn menu_data(&self) -> Value {
        let z = self.tab(self.active()).map(|t| t.zoom).unwrap_or(1.0);
        #[cfg(windows)]
        let adblock = self.tab(self.active()).and_then(|tab| {
            crate::app::adblock_site(&tab.url).map(|site| {
                json!({ "site": site, "on": !self.is_site_adblock_allowed(&tab.url) })
            })
        }).filter(|_| self.store.settings.ad_blocking);
        #[cfg(not(windows))]
        let adblock: Option<Value> = None;
        #[cfg(windows)]
        let web_app = self.web_app_menu();
        #[cfg(not(windows))]
        let web_app = Value::Null;
        json!({
            "update": if self.update.state == "ready" && !self.update.restart { self.update.release.as_ref().map(|r| r.version.clone()) } else { None },
            "zoom": z,
            "theme": self.store.settings.theme,
            "dark": crate::app::theme_code(&self.store.settings.theme, &self.cw().window) == 2,
            "kind": self.cw().kind.as_str(),
            "back": self.tab(self.active()).is_some_and(|tab| tab.can_back),
            "forward": self.tab(self.active()).is_some_and(|tab| tab.can_fwd),
            "bmBar": self.store.settings.show_bookmark_bar && self.cw().kind != WinKind::WebApp,
            "translate": cfg!(windows) && self.tab(self.active()).is_some_and(|tab| crate::app::is_web(&tab.url)),
            "adblock": adblock,
            "webApp": web_app,
            "mem": self.task.last_total,
        })
    }

    fn task_report(&mut self, mut procs: Vec<Proc>) -> Value {
        procs.push(Proc { pid: std::process::id(), kind: "rub", owners: vec![] });
        let ncpu = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) as f64;
        let now = Instant::now();
        let mut rows = vec![];
        let (mut total, mut g_rub, mut g_ui, mut g_tabs, mut g_engine, mut g_ext) = (0u64, 0u64, 0u64, 0u64, 0u64, 0u64);
        let mut tab_mem: HashMap<u64, (u64, f64, bool)> = HashMap::new();
        // Linux can't tell which page process serves which tab: they all count as "tabs".
        let per_tab = cfg!(windows);
        let mut seen = std::collections::HashSet::new();
        for p in &procs {
            if !seen.insert(p.pid) {
                continue;
            }
            let Some((mem, cpu_t)) = stats(p.pid) else { continue };
            let cpu = match self.task.cpu.get(&p.pid) {
                Some((at, prev)) if cpu_t >= *prev => {
                    let el = now.duration_since(*at).as_secs_f64() * 10_000_000.0;
                    if el > 0.0 { ((cpu_t - prev) as f64 / el / ncpu * 100.0).min(100.0) } else { 0.0 }
                }
                _ => 0.0,
            };
            self.task.cpu.insert(p.pid, (now, cpu_t));
            total += mem;
            let tabs: Vec<u64> = p.owners.iter().filter_map(|o| if let Owner::Tab(t) = o { Some(*t) } else { None }).collect();
            let group = if p.kind == "rub" {
                g_rub += mem;
                "rub"
            } else if !tabs.is_empty() {
                // A process shared by several tabs is split evenly between them.
                let share = mem / tabs.len() as u64;
                for t in &tabs {
                    let e = tab_mem.entry(*t).or_insert((0, 0.0, false));
                    e.0 += share;
                    e.1 += cpu / tabs.len() as f64;
                    e.2 |= tabs.len() > 1;
                }
                g_tabs += mem;
                "tabs"
            } else if !per_tab && p.kind == "renderer" {
                g_tabs += mem;
                "tabs"
            } else if p.owners.contains(&Owner::Ui) {
                g_ui += mem;
                "ui"
            } else if p.owners.contains(&Owner::Ext) {
                g_ext += mem;
                "ext"
            } else {
                g_engine += mem;
                "engine"
            };
            rows.push(json!({ "pid": p.pid, "kind": p.kind, "group": group, "mem": mem, "cpu": (cpu * 10.0).round() / 10.0, "tabs": tabs }));
        }
        let live: std::collections::HashSet<u32> = procs.iter().map(|p| p.pid).collect();
        self.task.cpu.retain(|pid, _| live.contains(pid));
        self.task.last_total = Some(total);
        let mut tabs = vec![];
        for w in &self.wins {
            for t in &w.tabs {
                let (mem, cpu, shared) = tab_mem.get(&t.id).copied().unwrap_or((0, 0.0, false));
                let state = if t.id == w.active {
                    "active"
                } else if t.wv.is_none() {
                    "discarded"
                } else if t.suspended {
                    "sleeping"
                } else {
                    "background"
                };
                tabs.push(json!({
                    "id": t.id,
                    "title": if t.title.trim().is_empty() { crate::protocol::to_display(&t.url) } else { t.title.clone() },
                    "url": crate::protocol::to_display(&t.url),
                    "favicon": t.favicon,
                    "internal": crate::protocol::is_internal(&t.url),
                    "win": w.id,
                    "winKind": w.kind.as_str(),
                    "state": state,
                    "audio": t.audio,
                    "mem": if per_tab { json!(mem) } else { Value::Null },
                    "cpu": (cpu * 10.0).round() / 10.0,
                    "shared": shared,
                }));
            }
        }
        json!({
            "total": total,
            "count": rows.len(),
            "groups": { "rub": g_rub, "ui": g_ui, "tabs": g_tabs, "engine": g_engine, "ext": g_ext },
            "perTab": per_tab,
            "tabs": tabs,
            "procs": rows,
            "wins": self.wins.len(),
        })
    }

    /// Tab actions from the task manager: show | sleep | close.
    pub fn task_tab(&mut self, id: u64, action: &str) -> Value {
        match action {
            "show" => {
                if let Some(w) = self.win_of_tab(id) {
                    self.cur = w;
                    if let Some(win) = self.win(w) {
                        win.window.set_minimized(false);
                        win.window.set_focus();
                    }
                }
                self.activate(id);
            }
            "sleep" => {
                self.discard_tab(id);
            }
            "close" => self.close_tab(id),
            _ => return json!({ "ok": false }),
        }
        json!({ "ok": true })
    }

    /// Release a background tab's page from memory (it reloads when clicked).
    pub fn discard_tab(&mut self, id: u64) -> bool {
        let mut done = false;
        #[cfg(windows)]
        if self.tab_downloading(id) {
            return false;
        }
        for w in self.wins.iter_mut() {
            if w.kind == WinKind::Incognito {
                continue;
            }
            let active = w.active;
            if let Some(t) = w.tabs.iter_mut().find(|t| t.id == id) {
                if t.id != active && t.wv.is_some() {
                    t.wv = None;
                    t.suspended = true;
                    t.pw = None;
                    if t.hidden_since.is_none() {
                        t.hidden_since = Some(Instant::now());
                    }
                    done = true;
                }
            }
        }
        if done {
            self.push_tab(id);
        }
        done
    }

    /// "Sleep every background tab" button.
    pub fn task_sleep_all(&mut self) -> Value {
        let ids: Vec<u64> = self
            .wins
            .iter()
            .filter(|w| w.kind != WinKind::Incognito)
            .flat_map(|w| w.tabs.iter().filter(move |t| t.id != w.active && t.wv.is_some() && !t.audio).map(|t| t.id))
            .collect();
        let n = ids.iter().filter(|id| self.discard_tab(**id)).count();
        json!({ "ok": true, "count": n })
    }
}
