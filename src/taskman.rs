//! Servo shares memory between tabs, browser chrome and engine threads.
//! Sample private resident memory and CPU per process, and report tab states
//! separately. Never assign a fraction of the process to an individual tab.

use std::collections::{HashMap, HashSet};
use std::time::Instant;

use serde_json::{Value, json};

use crate::app::App;
use crate::hooks::{Src, WinKind, run};
use crate::tab_sleep::{CHECK_TIMEOUT, can_discard};

type Sample = (u32, u64, u64); // process ID, resident bytes, CPU time in 100 ns

#[derive(Default)]
pub struct TaskState {
    cpu: HashMap<u32, (Instant, u64)>,
    last_total: Option<u64>,
    sampling: bool,
    replies: Vec<Reply>,
    batch: Option<DiscardBatch>,
}

struct Reply {
    src: Src,
    rid: u64,
    view: servo::WebViewId,
    document: u64,
}

impl Reply {
    fn new(app: &App, (src, rid): (Src, u64)) -> Option<Self> {
        let view = app.src_wv(src)?;
        Some(Self { src, rid, view: view.inner().id(), document: view.document_epoch() })
    }

    fn send(self, app: &App, report: Value) {
        if app.src_wv(self.src).is_some_and(|v| v.matches_document(self.view, self.document)) {
            app.respond(self.src, self.rid, report);
        }
    }
}

struct DiscardBatch {
    pending: HashSet<(u64, Instant)>,
    completed: usize,
    replies: Vec<Reply>,
}

#[cfg(windows)]
fn stats(pid: u32) -> Option<(u64, u64)> {
    use windows::Win32::Foundation::{CloseHandle, FILETIME};
    use windows::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2,
    };
    use windows::Win32::System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    // SAFETY: Both structures have writable storage of the advertised size.
    // All paths after OpenProcess close the process handle.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut pmc = PROCESS_MEMORY_COUNTERS_EX2 {
            cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32,
            ..Default::default()
        };
        let memory = GetProcessMemoryInfo(handle, &mut pmc as *mut _ as *mut PROCESS_MEMORY_COUNTERS, pmc.cb);
        let (mut c, mut e, mut k, mut u) =
            (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
        let times = GetProcessTimes(handle, &mut c, &mut e, &mut k, &mut u);
        let _ = CloseHandle(handle);
        memory.ok()?;
        times.ok()?;
        let ticks = |f: FILETIME| ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64;
        Some((pmc.PrivateWorkingSetSize as u64, ticks(k) + ticks(u)))
    }
}

#[cfg(windows)]
fn process_ids() -> Vec<u32> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
    };
    let mut children = HashMap::<u32, Vec<u32>>::new();
    let me = std::process::id();
    // SAFETY: Process32FirstW and Process32NextW use an initialized entry.
    // The snapshot is read only in this scope and then closed.
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return vec![me] };
        let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut ok = Process32FirstW(snapshot, &mut entry).is_ok();
        while ok {
            children.entry(entry.th32ParentProcessID).or_default().push(entry.th32ProcessID);
            ok = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    process_tree(me, |pid| children.remove(&pid).unwrap_or_default())
}

#[cfg(not(windows))]
fn process_ids() -> Vec<u32> {
    let me = std::process::id();
    // The per-thread children files require CONFIG_CHECKPOINT_RESTORE,
    // which is disabled on some kernels. Fall back to the process table.
    if !std::path::Path::new(&format!("/proc/{me}/task/{me}/children")).exists() {
        let mut links = HashMap::<u32, Vec<u32>>::new();
        let Ok(entries) = std::fs::read_dir("/proc") else { return vec![me] };
        for file in entries.flatten() {
            let Some(pid) = file.file_name().to_str().and_then(|id| id.parse().ok()) else { continue };
            let Ok(stat) = std::fs::read(file.path().join("stat")) else { continue };
            if let Some(parent) = linux_parent(&stat) {
                links.entry(parent).or_default().push(pid);
            }
        }
        return process_tree(me, |pid| links.remove(&pid).unwrap_or_default());
    }
    // A helper can be spawned by any Servo thread.
    process_tree(me, |pid| {
        let mut children = Vec::new();
        if let Ok(threads) = std::fs::read_dir(format!("/proc/{pid}/task")) {
            for thread in threads.flatten() {
                if let Ok(line) = std::fs::read_to_string(thread.path().join("children")) {
                    children.extend(line.split_whitespace().filter_map(|id| id.parse::<u32>().ok()));
                }
            }
        }
        children
    })
}

fn process_tree(root: u32, mut children: impl FnMut(u32) -> Vec<u32>) -> Vec<u32> {
    let mut ids = vec![root];
    let mut seen = HashSet::from([root]);
    let mut i = 0;
    while i < ids.len() {
        let next = children(ids[i]);
        ids.extend(next.into_iter().filter(|pid| seen.insert(*pid)));
        i += 1;
    }
    ids
}

#[cfg(not(windows))]
fn stats(pid: u32) -> Option<(u64, u64)> {
    let roll = std::fs::read_to_string(format!("/proc/{pid}/smaps_rollup")).ok()?;
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // SAFETY: sysconf with _SC_CLK_TCK takes no pointers.
    let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    linux_stats(&roll, &stat, u64::try_from(hz).ok()?)
}

#[cfg(any(not(windows), test))]
fn linux_parent(stat: &[u8]) -> Option<u32> {
    // The process name may contain invalid UTF-8 and parenthesis characters.
    let fields = std::str::from_utf8(&stat[stat.iter().rposition(|b| *b == b')')? + 1..]).ok()?;
    fields.split_whitespace().nth(1)?.parse().ok()
}

#[cfg(any(not(windows), test))]
fn linux_stats(roll: &str, stat: &str, hz: u64) -> Option<(u64, u64)> {
    let kb = |field: &str| -> Option<u64> {
        roll.lines().find_map(|line| line.strip_prefix(field))?.split_whitespace().next()?.parse().ok()
    };
    let mem = kb("Private_Clean:")?.checked_add(kb("Private_Dirty:")?)?.checked_mul(1024)?;
    // The name in parentheses can contain spaces and ')' characters. After
    // the final ')' come state, ppid, ... and then utime and stime at 11,12.
    let mut fields = stat.rsplit_once(')')?.1.split_whitespace();
    let user = fields.nth(11)?.parse::<u64>().ok()?;
    let kernel = fields.next()?.parse::<u64>().ok()?;
    let cpu = user.checked_add(kernel)?.checked_mul(10_000_000)?.checked_div(hz)?;
    Some((mem, cpu))
}

fn samples() -> Vec<Sample> {
    process_ids()
        .into_iter()
        .filter_map(|pid| {
            let (bytes, cpu) = stats(pid)?;
            Some((pid, bytes, cpu))
        })
        .collect()
}

impl TaskState {
    fn report(&mut self, samples: &[Sample], now: Instant, cpus: usize) -> Value {
        let mut previous = std::mem::take(&mut self.cpu);
        let mut processes = Vec::new();
        let (mut total, mut host) = (0, 0);
        for &(pid, bytes, cpu) in samples {
            let usage = previous.remove(&pid).and_then(|(at, before)| {
                let elapsed = now.saturating_duration_since(at).as_secs_f64() * 10_000_000.0;
                let delta = cpu.checked_sub(before)?;
                (elapsed > 0.0).then(|| (delta as f64 / elapsed / cpus.max(1) as f64 * 100.0).min(100.0))
            });
            self.cpu.insert(pid, (now, cpu));
            total += bytes;
            let main = pid == std::process::id();
            if main {
                host = bytes;
            }
            processes.push(json!({
                "pid": pid, "kind": if main { "rub" } else { "helper" },
                "mem": bytes, "cpu": usage,
            }));
        }
        self.last_total = (!samples.is_empty()).then_some(total);
        json!({
            "total": self.last_total, "count": processes.len(),
            "groups": { "rub": host, "engine": total - host },
            "procs": processes, "windows": cfg!(windows),
        })
    }
}

impl App {
    /// Reading smaps can fault in page tables. Keep that work off the paint
    /// thread, and coalesce menu requests and task windows into one sample.
    pub fn task_info(&mut self, reply: Option<(Src, u64)>) {
        // Some documents keep polling while hidden. Skip the OS sample until
        // this task-manager tab is actually visible.
        if let Some((Src::Tab(id), rid)) = reply
            && !self.wins.iter().any(|win| win.active == id)
        {
            self.respond(Src::Tab(id), rid, Value::Null);
            return;
        }
        if let Some(reply) = reply.and_then(|pair| Reply::new(self, pair)) {
            self.task.replies.push(reply);
        }
        if self.task.sampling {
            return;
        }
        self.task.sampling = true;
        let proxy = self.proxy.clone();
        let worker = std::thread::Builder::new().name("rub-memory".into()).spawn(move || {
            let samples = samples();
            run(&proxy, move |app| app.finish_task_info(&samples));
        });
        if worker.is_err() {
            self.finish_task_info(&[]);
        }
    }

    fn finish_task_info(&mut self, samples: &[Sample]) {
        self.task.sampling = false;
        let cpus = std::thread::available_parallelism().map_or(1, usize::from);
        let mut report = self.task.report(samples, Instant::now(), cpus);
        if self.popup.kind == "menu" {
            self.popup_eval(&format!("P.menuMemory({})", report["total"]));
        }
        if self.task.replies.is_empty() {
            return;
        }
        let mut tabs = vec![];
        for win in &self.wins {
            for tab in &win.tabs {
                let state = if tab.id == win.active {
                    "active"
                } else if tab.wv.is_none() {
                    "discarded"
                } else if tab.suspended {
                    "sleeping"
                } else {
                    "background"
                };
                let url = if tab.url.starts_with("data:") {
                    "data:…".into()
                } else {
                    crate::protocol::to_display(&tab.url)
                };
                tabs.push(json!({
                    "id": tab.id, "title": tab.title, "url": url,
                    "favicon": tab.favicon, "internal": crate::protocol::is_internal(&tab.url),
                    "winKind": win.kind.as_str(), "state": state, "audio": tab.audio,
                    "canSleep": can_discard(&self.store.settings, win, tab),
                }));
            }
        }
        report["tabs"] = Value::Array(tabs);
        report["wins"] = json!(self.wins.len());
        if let Some(last) = self.task.replies.pop() {
            for reply in std::mem::take(&mut self.task.replies) {
                reply.send(self, report.clone());
            }
            last.send(self, report);
        }
    }

    /// Data for the main menu popup.
    pub fn menu_data(&self) -> Value {
        let z = self.tab(self.active()).map(|t| t.zoom).unwrap_or(1.0);
        let adblock = self
            .tab(self.active())
            .and_then(|tab| {
                crate::app::adblock_site(&tab.url)
                    .map(|site| json!({ "site": site, "on": !self.is_site_adblock_allowed(&tab.url) }))
            })
            .filter(|_| self.store.settings.ad_blocking);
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
            "translate": self.tab(self.active()).is_some_and(|tab| crate::app::is_web(&tab.url)),
            "adblock": adblock,
            "webApp": web_app,
            "mem": self.task.last_total,
        })
    }

    pub fn task_tab(&mut self, id: u64, action: &str) -> Value {
        let Some(win) = self.win_of_tab(id) else { return json!({ "ok": false }) };
        let ok = match action {
            "show" => {
                self.cur = win;
                if let Some(window) = self.win(win) {
                    window.window.set_minimized(false);
                    window.window.focus_window();
                }
                self.activate(id);
                true
            }
            "sleep" => self.discard_tab(id),
            "close" => {
                self.close_tab(id);
                true
            }
            _ => false,
        };
        json!({ "ok": ok })
    }

    pub fn discard_tab(&mut self, id: u64) -> bool {
        self.request_discard(id).is_some()
    }

    /// Each page gets a safety probe. Report the number actually released,
    /// including zero for a batch containing only edited or playing pages.
    pub fn task_sleep_all(&mut self, reply: Option<(Src, u64)>) {
        let reply = reply.and_then(|pair| Reply::new(self, pair));
        if let Some(batch) = &mut self.task.batch {
            batch.replies.extend(reply);
            return;
        }
        let ids: Vec<_> = self.wins.iter().flat_map(|w| w.tabs.iter().map(|tab| tab.id)).collect();
        let pending = ids.into_iter().filter_map(|id| Some((id, self.request_discard(id)?))).collect();
        self.task.batch = Some(DiscardBatch { pending, completed: 0, replies: reply.into_iter().collect() });
        self.expire_task_checks();
    }

    pub(crate) fn discard_checked(&mut self, id: u64, check: Instant, released: bool) {
        let Some(batch) = &mut self.task.batch else { return };
        if batch.pending.remove(&(id, check)) && released {
            batch.completed += 1;
        }
        if batch.pending.is_empty() {
            self.expire_task_checks();
        }
    }

    pub(crate) fn expire_task_checks(&mut self) {
        let Some(batch) = &mut self.task.batch else { return };
        batch.pending.retain(|(_, check)| check.elapsed() < CHECK_TIMEOUT);
        if !batch.pending.is_empty() {
            return;
        }
        if let Some(batch) = self.task.batch.take() {
            for reply in batch.replies {
                reply.send(self, json!({ "ok": true, "count": batch.completed }));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn finds_parent_with_spaces_parentheses_and_non_utf8_process_names() {
        assert_eq!(linux_parent(b"24 (name ) containing \xff) R 132 9 2"), Some(132));
        assert_eq!(linux_parent(b"1 (init) S 0 1"), Some(0));
        assert_eq!(linux_parent(b"2 (bad data"), None);
    }

    #[test]
    fn linux_private_pages_and_cpu_ignore_shared_mappings() {
        let roll = "Rss: 1024 kB\nPrivate_Clean: 111 kB\nPrivate_Dirty: 22 kB\nShared_Clean: 891 kB\n";
        let stat = "20 (name with ) and spaces) R 1 2 3 4 5 6 7 8 9 10 35 15 99";
        assert_eq!(linux_stats(roll, stat, 100), Some((133 * 1024, 5_000_000)));
        assert_eq!(linux_stats(roll, stat, 0), None);
        assert_eq!(linux_stats("Rss: 500 kB", stat, 100), None);
        assert_eq!(linux_stats(roll, "malformed", 100), None);
    }

    #[test]
    fn process_tree_never_counts_a_process_twice() {
        let pids = process_tree(8, |pid| match pid {
            8 => vec![2, 3],
            2 => vec![4, 8],
            3 => vec![4, 5],
            _ => vec![],
        });
        assert_eq!(pids, vec![8, 2, 3, 4, 5]);
    }

    #[test]
    fn cpu_requires_a_delta_and_exited_helpers_are_removed() {
        let mut state = TaskState::default();
        let start = Instant::now();
        let pid = std::process::id();
        let first = state.report(&[(pid, 300, 1), (pid + 1, 40, 200)], start, 2);
        assert_eq!(first["total"], 340);
        assert_eq!(first["groups"]["rub"], 300);
        assert_eq!(first["groups"]["engine"], 40);
        assert!(first["procs"][0]["cpu"].is_null());
        let next = state.report(&[(pid, 400, 10_000_001)], start + Duration::from_secs(1), 2);
        assert_eq!(next["procs"][0]["cpu"], 50.0);
        assert_eq!(state.cpu.len(), 1);
        assert_eq!(state.last_total, Some(400));
    }
}
