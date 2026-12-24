//! Engine downloads (WebView2 / WebKitGTK) + the download organizer (labels, categories, actions).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
#[cfg(windows)]
use {
    crate::hooks::{PENDING_DL, pwstr_get, run},
    webview2_com::Microsoft::Web::WebView2::Win32::*,
    webview2_com::{BytesReceivedChangedEventHandler, StateChangedEventHandler},
    windows::core::HSTRING,
};

use crate::app::App;
use crate::store::DlItem;
use crate::{docview, util};

/// Where downloads go (kept in sync with the settings; read from engine callbacks
/// that can't reach the app).
#[derive(Clone)]
#[cfg_attr(windows, allow(dead_code))]
pub struct DlPrefs {
    pub dir: PathBuf,
    pub sort: bool,
    pub lang: String,
    pub ask: bool,
}

pub static DL_PREFS: std::sync::Mutex<Option<DlPrefs>> = std::sync::Mutex::new(None);

/// File path for a new download (`None` = the user cancelled the save dialog).
#[cfg_attr(windows, allow(dead_code))]
pub fn destination_for(suggested: &str, uri: &str) -> Option<PathBuf> {
    let prefs = DL_PREFS.lock().ok().and_then(|p| p.clone())?;
    let mut filename = Path::new(suggested).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| util::file_name_of(uri));
    if filename.is_empty() {
        filename = "download".into();
    }
    let filename = util::sanitize_filename(&filename);
    let cat = util::category_for(&util::ext_of(&filename));
    let mut dir = prefs.dir.clone();
    if prefs.sort {
        dir = dir.join(util::category_folder(cat, &prefs.lang));
    }
    if prefs.ask {
        return rfd::FileDialog::new().set_directory(&dir).set_file_name(&filename).save_file();
    }
    Some(util::unique_path(dir.join(&filename)))
}

/// Per-download runtime speed tracker (in-memory only; not persisted).
#[derive(Clone)]
pub struct DlStat {
    pub started_at: Instant,
    pub last_at: Instant,
    pub last_bytes: i64,
    pub speed_bps: f64,
    /// Last byte count from the engine and when it last changed.
    engine: Option<(i64, Instant)>,
}

impl DlStat {
    pub fn new() -> Self {
        let now = Instant::now();
        Self { started_at: now, last_at: now, last_bytes: 0, speed_bps: 0.0, engine: None }
    }

    /// True once the engine's count has not moved for a few seconds.
    #[cfg_attr(not(windows), allow(dead_code))]
    fn engine_stalled(&mut self, got: Option<i64>, now: Instant) -> bool {
        let Some(got) = got else { return true };
        match self.engine {
            Some((last, since)) if last == got => now.duration_since(since) >= Duration::from_secs(3),
            _ => {
                self.engine = Some((got, now));
                false
            }
        }
    }

    pub fn update(&mut self, got: i64, now: Instant) {
        let got = got.max(0);
        let dt = now.duration_since(self.last_at).as_secs_f64();
        if dt >= 0.25 {
            let delta = (got - self.last_bytes).max(0) as f64;
            let inst = delta / dt;
            self.speed_bps = if self.speed_bps <= 0.0 {
                inst
            } else if delta == 0.0 && dt >= 1.0 {
                self.speed_bps * 0.4
            } else {
                self.speed_bps * 0.6 + inst * 0.4
            };
            if self.speed_bps < 1.0 {
                self.speed_bps = 0.0;
            }
            self.last_at = now;
            self.last_bytes = got;
        } else if self.speed_bps <= 0.0 && got > self.last_bytes {
            let elapsed = now.duration_since(self.started_at).as_secs_f64().max(0.15);
            self.speed_bps = got as f64 / elapsed;
        }
    }
}

#[cfg(windows)]
fn dl_interrupt_label(reason: COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON, lang: &str) -> String {
    let ko = lang.starts_with("ko");
    let ja = lang.starts_with("ja");
    match reason {
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_FAILED => if ko { "네트워크 오류" } else if ja { "ネットワークエラー" } else { "Network error" }.into(),
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_TIMEOUT => if ko { "시간 초과" } else if ja { "タイムアウト" } else { "Timed out" }.into(),
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_DISCONNECTED => if ko { "연결 끊김" } else if ja { "切断されました" } else { "Disconnected" }.into(),
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_SERVER_DOWN => if ko { "서버 응답 없음" } else if ja { "サーバー応答なし" } else { "Server unreachable" }.into(),
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_ACCESS_DENIED => if ko { "파일 접근 거부" } else if ja { "アクセス拒否" } else { "Access denied" }.into(),
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_NO_SPACE => if ko { "저장 공간 부족" } else if ja { "容量不足" } else { "Disk full" }.into(),
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_BLOCKED_BY_POLICY
        | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_MALICIOUS
        | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_SECURITY_CHECK_FAILED => {
            if ko { "보안 정책으로 차단됨" } else if ja { "セキュリティによりブロック" } else { "Blocked by security" }.into()
        }
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_FAILED
        | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_BAD_CONTENT
        | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_UNAUTHORIZED
        | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_CERTIFICATE_PROBLEM
        | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_FORBIDDEN
        | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_UNEXPECTED_RESPONSE
        | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_CONTENT_LENGTH_MISMATCH => {
            if ko { "서버 오류" } else if ja { "サーバーエラー" } else { "Server error" }.into()
        }
        _ => format!("{} ({})", if ko { "오류" } else if ja { "エラー" } else { "Error" }, reason.0),
    }
}

/// Chromium writes to `<name>.crdownload` until the download is complete.
#[cfg(windows)]
fn partial_path(path: &Path) -> PathBuf {
    let mut p = path.as_os_str().to_owned();
    p.push(".crdownload");
    p.into()
}

/// Bytes to report: the engine's count, or the size on disk once the engine stops counting.
#[cfg_attr(not(windows), allow(dead_code))]
fn effective_received(engine: Option<i64>, shown: i64, stalled: bool, on_disk: Option<i64>, total: i64) -> i64 {
    let engine_got = engine.unwrap_or(shown);
    let got = match on_disk {
        Some(disk) if stalled || engine.is_none() => engine_got.max(shown).max(disk),
        _ => engine_got,
    };
    if total > 0 { got.min(total) } else { got }
}

#[cfg(windows)]
impl App {
    /// The engine reports a download only through the webview that started it.
    pub fn tab_downloading(&self, tab: u64) -> bool {
        self.dl_tabs.values().any(|t| *t == tab)
    }

    /// Keep a closed tab's webview alive while it downloads; otherwise destroy it.
    pub fn park_downloads(&mut self, tab: u64, wv: wry::WebView, from: u64) {
        if !self.tab_downloading(tab) {
            return;
        }
        // The tab's window may be about to close too.
        if let Some(w) = self.wins.iter().find(|w| w.id != from) {
            crate::hooks::reparent_tab(&wv, tab, w.hwnd);
        }
        let _ = wv.set_visible(false);
        crate::hooks::set_muted(&wv, true);
        // Stop the page itself; navigating away does not affect its downloads.
        let _ = wv.load_url("about:blank");
        self.dl_parked.push((tab, wv));
    }

    fn finish_from_disk(&mut self, id: u64) {
        let Some(it) = self.store.downloads.get_mut(id) else { return };
        it.state = "done".into();
        it.received = it.total;
        it.finished = util::now_ms();
        let done = json!({ "name": it.filename, "path": it.path, "id": id });
        self.end_engine_download(id);
        self.publish_download_state(id);
        self.toast("dl_done", done);
    }

    /// Forget a finished download and release its webview if the tab was closed.
    fn end_engine_download(&mut self, id: u64) {
        self.dl_ops.remove(&id);
        self.dl_stats.remove(&id);
        self.dl_tabs.remove(&id);
        let busy: std::collections::HashSet<u64> = self.dl_tabs.values().copied().collect();
        self.dl_parked.retain(|(tab, _)| {
            let keep = busy.contains(tab);
            if !keep {
                crate::hooks::forget_tab(*tab);
            }
            keep
        });
    }
}

impl App {
    pub fn record_dl_sample(&mut self, id: u64, got: i64) {
        let now = Instant::now();
        self.dl_stats.entry(id).or_insert_with(DlStat::new).update(got, now);
    }

    pub fn poll_downloads(&mut self) {
        if self.dl_ops.is_empty() && self.dl_cancel.is_empty() {
            return;
        }
        #[cfg(windows)]
        {
            let ids: Vec<u64> = self.dl_ops.keys().copied().collect();
            let mut state_changes = Vec::new();
            for id in ids {
                let Some(op) = self.dl_ops.get(&id).cloned() else { continue };
                let (mut got, mut total) = (0i64, -1i64);
                let mut state = COREWEBVIEW2_DOWNLOAD_STATE::default();
                let (engine, state_known) = unsafe {
                    let engine = op.BytesReceived(&mut got).is_ok().then_some(got.max(0));
                    let _ = op.TotalBytesToReceive(&mut total);
                    (engine, op.State(&mut state).is_ok())
                };
                let stalled = self.dl_stats.get_mut(&id).is_some_and(|st| st.engine_stalled(engine, Instant::now()));
                let (mut is_progress, mut is_paused) = (false, false);
                let mut finished = false;
                if let Some(it) = self.store.downloads.get_mut(id) {
                    if total > 0 || it.total <= 0 {
                        it.total = total;
                    }
                    let on_disk = (it.state == "progress" && (stalled || engine.is_none()))
                        .then(|| std::fs::metadata(partial_path(Path::new(&it.path))).ok())
                        .flatten()
                        .map(|m| m.len() as i64);
                    got = effective_received(engine, it.received, stalled, on_disk, it.total);
                    it.received = got;
                    // The engine can lose track of a file it has already finished.
                    finished = stalled
                        && it.state == "progress"
                        && it.total > 0
                        && !partial_path(Path::new(&it.path)).exists()
                        && std::fs::metadata(&it.path).is_ok_and(|m| m.len() as i64 == it.total);
                    is_progress = it.state == "progress";
                    is_paused = it.state == "paused";
                }
                if is_progress {
                    self.record_dl_sample(id, got);
                }
                if finished && !(state_known && state == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED) {
                    self.finish_from_disk(id);
                } else if state_known && (state == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED ||
                    (state == COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED && !is_paused)) {
                    state_changes.push(id);
                }
            }
            for id in state_changes {
                self.on_dl_state(id);
            }
        }
        let media_ids: Vec<(u64, i64)> = self
            .store
            .downloads
            .items
            .iter()
            .filter(|i| i.state == "progress" && self.dl_cancel.contains_key(&i.id) && i.source != "hls" && i.source != "ytdlp")
            .map(|i| (i.id, i.received))
            .collect();
        for (id, got) in media_ids {
            self.record_dl_sample(id, got);
        }
        if !self.dl_ops.is_empty() || !self.dl_cancel.is_empty() {
            self.push_downloads(true);
        }
    }

    pub fn sync_dl_prefs(&self) {
        let s = &self.store.settings;
        if let Ok(mut p) = DL_PREFS.lock() {
            *p = Some(DlPrefs { dir: s.download_dir(), sort: s.auto_sort_downloads, lang: s.language.clone(), ask: s.ask_download });
        }
    }

    /// Linux: WebKit picked a destination for a download.
    #[cfg(not(windows))]
    pub fn on_gtk_download(&mut self, gid: u64, uri: String, path: PathBuf, mime: String, total: i64) {
        let fname = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let cat = util::category_for(&util::ext_of(&fname));
        let page = self.tab(self.active()).map(|t| t.url.clone()).unwrap_or_default();
        let id = self.store.downloads.add(DlItem {
            url: uri,
            path: path.to_string_lossy().to_string(),
            filename: fname.clone(),
            mime,
            total,
            received: 0,
            state: "progress".into(),
            category: cat.into(),
            source: "web".into(),
            page,
            ..Default::default()
        });
        self.dl_ops.insert(id, gid);
        self.dl_stats.insert(id, DlStat::new());
        self.store.downloads_dirty = true;
        self.toast("dl_start", json!({ "name": fname }));
        self.push_downloads(true);
        self.pages_send("downloads_changed", json!({}));
    }

    #[cfg(not(windows))]
    fn dl_id_of(&self, gid: u64) -> Option<u64> {
        self.dl_ops.iter().find(|(_, g)| **g == gid).map(|(id, _)| *id)
    }

    #[cfg(not(windows))]
    pub fn on_gtk_download_progress(&mut self, gid: u64, got: i64, total: i64) {
        let Some(id) = self.dl_id_of(gid) else { return };
        let Some(it) = self.store.downloads.get_mut(id).filter(|it| it.state != "canceled") else { return };
        it.received = got;
        if total > 0 {
            it.total = total;
        }
        self.record_dl_sample(id, got);
        self.push_downloads(false);
    }

    #[cfg(not(windows))]
    pub fn on_gtk_download_done(&mut self, gid: u64, ok: bool, canceled: bool, error: String) {
        let Some(id) = self.dl_id_of(gid) else { return };
        self.dl_ops.remove(&id);
        self.dl_stats.remove(&id);
        let mut toast = None;
        if let Some(it) = self.store.downloads.get_mut(id) {
            it.finished = util::now_ms();
            if ok {
                it.state = "done".into();
                if let Ok(m) = std::fs::metadata(&it.path) {
                    it.total = m.len() as i64;
                    it.received = it.total;
                }
                toast = Some(("dl_done", json!({ "name": it.filename, "path": it.path, "id": id })));
            } else if canceled || it.state == "canceled" {
                it.state = "canceled".into();
            } else {
                it.state = "failed".into();
                it.error = error;
                toast = Some(("dl_failed", json!({ "name": it.filename })));
            }
        }
        self.publish_download_state(id);
        if let Some((k, d)) = toast {
            self.toast(k, d);
        }
    }

    #[cfg(windows)]
    pub fn on_download_starting(&mut self, pid: u64, tab: u64) {
        let Some((args, deferral)) = PENDING_DL.with(|m| m.borrow_mut().remove(&pid)) else { return };
        let finish = |d: &ICoreWebView2Deferral| unsafe {
            let _ = d.Complete();
        };
        let Ok(op) = (unsafe { args.DownloadOperation() }) else {
            finish(&deferral);
            return;
        };
        let uri = pwstr_get(|p| unsafe { op.Uri(p) });
        let mime = pwstr_get(|p| unsafe { op.MimeType(p) });
        let mut total = -1i64;
        unsafe {
            let _ = op.TotalBytesToReceive(&mut total);
        }
        let suggested = pwstr_get(|p| unsafe { args.ResultFilePath(p) });
        let mut filename = Path::new(&suggested)
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| util::file_name_of(&uri));
        if filename.is_empty() {
            filename = "download".into();
        }
        let ext = util::ext_of(&filename);
        let page = self.tab(tab).map(|t| t.url.clone()).unwrap_or_default();
        let lower_mime = mime.to_ascii_lowercase();
        let lower_uri = uri.to_ascii_lowercase();
        let is_crx = lower_mime == "application/x-chrome-extension"
            || ext == "crx"
            || lower_uri.contains("clients2.google.com/service/update2/crx")
            || lower_uri.contains("clients2.googleusercontent.com/crx/");
        let is_xpi = lower_mime == "application/x-xpinstall"
            || (ext == "xpi" && (lower_uri.contains("addons.mozilla.org") || page.contains("addons.mozilla.org")));
        if is_crx || is_xpi {
            unsafe {
                let _ = args.SetCancel(true);
                let _ = args.SetHandled(true);
            }
            finish(&deferral);
            if is_crx {
                if let Some(id) = crate::extensions::chrome_id_from(&uri)
                    .or_else(|| crate::extensions::chrome_id_from(&filename))
                    .or_else(|| crate::extensions::chrome_id_from(&page))
                {
                    self.ext_install("chrome", &id, None);
                } else {
                    self.ext_install("url", &uri, None);
                }
            } else if let Some(slug) = crate::extensions::amo_slug_from(&page) {
                self.ext_install("firefox", &slug, None);
            } else {
                self.ext_install("url", &uri, None);
            }
            return;
        }
        let cat = util::category_for(&ext);
        let s = &self.store.settings;
        let mut dir = s.download_dir();
        if s.auto_sort_downloads {
            dir = dir.join(util::category_folder(cat, &s.language));
        }
        let mut path = util::unique_path(dir.join(&filename));
        if s.ask_download {
            let picked = rfd::FileDialog::new().set_directory(&dir).set_file_name(&filename).save_file();
            match picked {
                Some(p) => path = p,
                None => unsafe {
                    let _ = args.SetCancel(true);
                    finish(&deferral);
                    return;
                },
            }
        }
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        unsafe {
            let _ = args.SetResultFilePath(&HSTRING::from(path.as_os_str()));
            let _ = args.SetHandled(true);
        }
        let fname = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or(filename);
        let id = self.store.downloads.add(DlItem {
            url: uri,
            path: path.to_string_lossy().to_string(),
            filename: fname.clone(),
            mime,
            total,
            received: 0,
            state: "progress".into(),
            category: cat.into(),
            source: "web".into(),
            page,
            ..Default::default()
        });
        // Register op, stats, and event handlers BEFORE completing deferral so no early progress/completion is lost.
        self.dl_ops.insert(id, op.clone());
        self.dl_tabs.insert(id, tab);
        self.dl_stats.insert(id, DlStat::new());
        unsafe {
            let mut tok = 0i64;
            let p = self.proxy.clone();
            let _ = op.add_BytesReceivedChanged(
                &BytesReceivedChangedEventHandler::create(Box::new(move |_, _| {
                    run(&p, move |app| app.on_dl_progress(id));
                    Ok(())
                })),
                &mut tok,
            );
            let p = self.proxy.clone();
            let _ = op.add_StateChanged(
                &StateChangedEventHandler::create(Box::new(move |_, _| {
                    run(&p, move |app| app.on_dl_state(id));
                    Ok(())
                })),
                &mut tok,
            );
        }
        finish(&deferral);
        self.store.downloads_dirty = true;
        self.toast("dl_start", json!({ "name": fname }));
        self.push_downloads(true);
        self.pages_send("downloads_changed", json!({}));
    }

    #[cfg(windows)]
    pub fn on_dl_progress(&mut self, id: u64) {
        let Some(op) = self.dl_ops.get(&id) else { return };
        let Some(it) = self.store.downloads.get_mut(id).filter(|it| it.state != "canceled") else { return };
        let (mut got, mut total) = (0i64, -1i64);
        unsafe {
            let _ = op.BytesReceived(&mut got);
            let _ = op.TotalBytesToReceive(&mut total);
        }
        if got >= 0 {
            it.received = got;
        }
        if total > 0 || it.total <= 0 {
            it.total = total;
        }
        self.record_dl_sample(id, got);
        self.push_downloads(false);
    }

    #[cfg(windows)]
    pub fn on_dl_state(&mut self, id: u64) {
        let Some(op) = self.dl_ops.get(&id).cloned() else { return };
        let mut state = COREWEBVIEW2_DOWNLOAD_STATE::default();
        let mut reason = COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON::default();
        unsafe {
            if op.State(&mut state).is_err() {
                return;
            }
            let _ = op.InterruptReason(&mut reason);
        }
        if state == COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS
            && self.store.downloads.get(id).is_some_and(|it| it.state == "canceled") {
            return;
        }
        let path = pwstr_get(|p| unsafe { op.ResultFilePath(p) });
        let lang = self.store.settings.language.clone();
        let mut toast = None;
        if let Some(it) = self.store.downloads.get_mut(id) {
            if !path.is_empty() {
                it.path = path.clone();
                it.filename = Path::new(&path).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            }
            if state == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED {
                it.state = "done".into();
                it.finished = util::now_ms();
                if let Ok(m) = std::fs::metadata(&it.path) {
                    it.total = m.len() as i64;
                    it.received = it.total;
                }
                toast = Some(("dl_done", json!({ "name": it.filename, "path": it.path, "id": id })));
            } else if state == COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED {
                if it.state == "paused" {
                    // keep paused
                } else if it.state == "canceled" || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED {
                    it.state = "canceled".into();
                    it.finished = util::now_ms();
                } else {
                    it.state = "failed".into();
                    it.error = dl_interrupt_label(reason, &lang);
                    it.finished = util::now_ms();
                    toast = Some(("dl_failed", json!({ "name": it.filename })));
                }
            } else if it.state != "paused" {
                it.state = "progress".into();
            }
        }
        let terminal = self.store.downloads.get(id).map_or(state != COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS, |it| {
            matches!(it.state.as_str(), "done" | "canceled" | "failed")
        });
        if terminal {
            self.end_engine_download(id);
        }
        self.publish_download_state(id);
        if let Some((k, d)) = toast {
            self.toast(k, d);
        }
    }

    pub fn publish_download_state(&mut self, id: u64) {
        self.store.save_downloads();
        self.push_downloads(true);
        if let Some(item) = self.store.downloads.get(id).filter(|it| it.state != "canceled") {
            self.pages_send("dl_progress", json!([self.dl_item_json(item)]));
        }
        self.pages_send("downloads_changed", json!({}));
    }

    fn dl_item_json(&self, it: &DlItem) -> Value {
        let mut v = json!(it);
        let speed = if it.state == "progress" {
            self.dl_stats.get(&it.id).map(|s| s.speed_bps.round()).unwrap_or(0.0)
        } else {
            0.0
        };
        let eta = if it.state == "progress" && it.total > it.received && speed >= 1.0 && it.source != "hls" && it.source != "ytdlp" {
            ((it.total - it.received) as f64 / speed).ceil() as i64
        } else {
            -1
        };
        if let Some(obj) = v.as_object_mut() {
            obj.insert("speed".into(), json!(speed));
            obj.insert("eta".into(), json!(eta));
        }
        v
    }

    pub fn dl_summary(&self) -> Value {
        let active: Vec<&DlItem> = self.store.downloads.items.iter().filter(|i| i.state == "progress").collect();
        let (mut got, mut tot, mut total_speed, mut any_got) = (0i64, 0i64, 0.0f64, 0i64);
        for i in &active {
            if i.source != "hls" && i.source != "ytdlp" {
                any_got += i.received.max(0);
            }
            if i.total > 0 {
                got += i.received.min(i.total);
                tot += i.total;
            }
            if let Some(st) = self.dl_stats.get(&i.id) {
                total_speed += st.speed_bps;
            }
        }
        let listed = self.store.downloads.items.iter().filter(|i| i.state != "canceled");
        let has_history = listed.clone().any(|i| !matches!(i.state.as_str(), "progress" | "paused"));
        let recent: Vec<Value> = listed.rev().take(6).map(|i| self.dl_item_json(i)).collect();
        json!({
            "active": active.len(),
            "progress": if tot > 0 { got as f64 / tot as f64 } else { -1.0 },
            "speed": total_speed.round(),
            "received": any_got,
            "total": tot,
            "hasHistory": has_history,
            "recent": recent,
        })
    }

    pub fn push_downloads(&mut self, force: bool) {
        if !force && self.dl_last_push.elapsed() < Duration::from_millis(250) {
            return;
        }
        self.dl_last_push = Instant::now();
        let s = self.dl_summary();
        self.ui_send_all("downloads", s.clone());
        if self.popup.kind == "downloads" {
            self.popup_eval(&format!("P.downloadsUpdate({s})"));
        }
        let progress: Vec<Value> = self
            .store
            .downloads
            .items
            .iter()
            .filter(|i| i.state == "progress" || i.state == "paused")
            .map(|i| self.dl_item_json(i))
            .collect();
        if !progress.is_empty() {
            let v = json!(progress);
            self.pages_send("dl_progress", v);
        }
    }

    pub fn downloads_json(&self) -> Value {
        let items: Vec<Value> = self.store.downloads.items.iter().filter(|i| i.state != "canceled").map(|i| self.dl_item_json(i)).collect();
        json!({ "items": items, "labels": self.store.downloads.labels })
    }

    pub fn dl_action(&mut self, id: u64, action: &str) -> Value {
        let Some(it) = self.store.downloads.get(id).cloned() else { return json!({ "ok": false }) };
        let path = PathBuf::from(&it.path);
        match action {
            "open" => {
                if !path.is_file() {
                    return json!({ "ok": false, "error": "missing" });
                }
                self.hide_popups();
                let ext = util::ext_of(&it.path);
                if docview::is_convertible(&ext) || ext == "pdf" {
                    self.open_file(&path);
                } else {
                    util::open_path(&path);
                }
            }
            "open_system" => util::open_path(&path),
            "viewer" => {
                self.hide_popups();
                self.open_viewer(None, &path);
            }
            "folder" => {
                if path.exists() {
                    util::show_in_folder(&path)
                } else if let Some(p) = path.parent() {
                    util::show_in_folder(p)
                }
            }
            "cancel" => {
                if !matches!(it.state.as_str(), "progress" | "paused") {
                    return json!({ "ok": false });
                }
                if let Some(op) = self.dl_ops.get(&id) {
                    #[cfg(windows)]
                    if unsafe { op.Cancel() }.is_err() {
                        self.on_dl_state(id);
                        return json!({ "ok": false });
                    }
                    #[cfg(not(windows))]
                    crate::hooks::cancel_download(*op);
                }
                if let Some(c) = self.dl_cancel.get(&id) {
                    c.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                self.dl_stats.remove(&id);
                if let Some(i) = self.store.downloads.get_mut(id) {
                    i.state = "canceled".into();
                    i.finished = util::now_ms();
                }
            }
            // WebKitGTK can't pause a download.
            #[cfg(windows)]
            "pause" => {
                if let Some(op) = self.dl_ops.get(&id) {
                    unsafe {
                        let _ = op.Pause();
                    }
                    if let Some(i) = self.store.downloads.get_mut(id) {
                        i.state = "paused".into();
                    }
                    if let Some(st) = self.dl_stats.get_mut(&id) {
                        st.speed_bps = 0.0;
                    }
                }
            }
            #[cfg(windows)]
            "resume" => {
                if let Some(op) = self.dl_ops.get(&id) {
                    unsafe {
                        let _ = op.Resume();
                    }
                    let got = self.store.downloads.get(id).map(|i| i.received).unwrap_or(0);
                    if let Some(i) = self.store.downloads.get_mut(id) {
                        i.state = "progress".into();
                    }
                    let now = Instant::now();
                    self.dl_stats.insert(id, DlStat { started_at: now, last_at: now, last_bytes: got, speed_bps: 0.0, engine: None });
                }
            }
            "retry" => {
                if it.source == "web" && !it.url.is_empty() {
                    let a = self.active();
                    if let Some(wv) = self.tab(a).and_then(|t| t.wv.as_ref()) {
                        let _ = wv.load_url(&it.url);
                    }
                }
            }
            "remove" => {
                self.store.downloads.items.retain(|i| i.id != id);
            }
            "delete" => {
                if path.is_file() {
                    util::recycle(&path);
                }
                self.store.downloads.items.retain(|i| i.id != id);
            }
            "star" => {
                if let Some(i) = self.store.downloads.get_mut(id) {
                    i.starred = !i.starred;
                }
            }
            "copy_path" => {
                if let Ok(mut c) = arboard::Clipboard::new() {
                    let _ = c.set_text(it.path.clone());
                }
            }
            _ => return json!({ "ok": false }),
        }
        self.store.save_downloads();
        self.push_downloads(true);
        self.pages_send("downloads_changed", json!({}));
        json!({ "ok": true })
    }

    pub fn dl_bulk(&mut self, ids: &[u64], action: &str, label: &str) -> Value {
        let mut moved = 0;
        match action {
            "label_add" | "label_remove" | "label_set" => {
                for id in ids {
                    if let Some(i) = self.store.downloads.get_mut(*id) {
                        match action {
                            "label_add" => {
                                if !i.labels.iter().any(|l| l == label) {
                                    i.labels.push(label.to_string());
                                }
                            }
                            "label_remove" => i.labels.retain(|l| l != label),
                            _ => i.labels = label.split(',').filter(|s| !s.is_empty()).map(String::from).collect(),
                        }
                    }
                }
            }
            "remove" => self.store.downloads.items.retain(|i| !ids.contains(&i.id)),
            "delete" => {
                for i in self.store.downloads.items.iter().filter(|i| ids.contains(&i.id)) {
                    let p = Path::new(&i.path);
                    if p.is_file() {
                        util::recycle(p);
                    }
                }
                self.store.downloads.items.retain(|i| !ids.contains(&i.id));
            }
            "organize" => {
                let base = self.store.settings.download_dir();
                let lang = self.store.settings.language.clone();
                for i in self.store.downloads.items.iter_mut().filter(|i| ids.contains(&i.id)) {
                    let src = PathBuf::from(&i.path);
                    if !src.is_file() {
                        continue;
                    }
                    let folder = match (label, i.labels.first()) {
                        ("label", Some(l)) => util::sanitize_filename(l),
                        _ => util::category_folder(&i.category, &lang).to_string(),
                    };
                    let dest_dir = base.join(folder);
                    if src.parent() == Some(dest_dir.as_path()) {
                        continue;
                    }
                    let _ = std::fs::create_dir_all(&dest_dir);
                    let dest = util::unique_path(dest_dir.join(src.file_name().unwrap_or_default()));
                    let ok = std::fs::rename(&src, &dest).is_ok()
                        || (std::fs::copy(&src, &dest).is_ok() && std::fs::remove_file(&src).is_ok());
                    if ok {
                        i.path = dest.to_string_lossy().to_string();
                        i.filename = dest.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                        moved += 1;
                    }
                }
            }
            _ => {}
        }
        self.store.save_downloads();
        self.pages_send("downloads_changed", json!({}));
        self.push_downloads(true);
        json!({ "ok": true, "moved": moved })
    }

    pub fn dl_cleanup(&mut self) -> Value {
        let before = self.store.downloads.items.len();
        self.store
            .downloads
            .items
            .retain(|i| i.state == "progress" || i.state == "paused" || (i.state == "done" && Path::new(&i.path).exists()));
        let n = before - self.store.downloads.items.len();
        self.store.save_downloads();
        self.pages_send("downloads_changed", json!({}));
        self.push_downloads(true);
        json!({ "ok": true, "removed": n })
    }

    /// Clear completed/failed/canceled download history records without deleting files on disk.
    pub fn dl_clear_history(&mut self) -> Value {
        let before = self.store.downloads.items.iter().filter(|i| i.state != "canceled").count();
        self.store.downloads.items.retain(|i| i.state == "progress" || i.state == "paused");
        let n = before - self.store.downloads.items.len();
        self.store.save_downloads();
        self.pages_send("downloads_changed", json!({}));
        self.push_downloads(true);
        json!({ "ok": true, "removed": n })
    }
}

#[cfg(test)]
mod tests {
    use super::{DlStat, effective_received};
    use std::time::{Duration, Instant};

    #[test]
    fn progress_follows_the_file_once_the_engine_stops_counting() {
        // A working engine is authoritative: parallel chunks can make the file look larger.
        assert_eq!(effective_received(Some(100), 50, false, Some(900), 1000), 100);
        // Stalled or unreadable: use the file, never drop back to zero, never pass the total.
        assert_eq!(effective_received(Some(100), 100, true, Some(600), 1000), 600);
        assert_eq!(effective_received(None, 100, true, Some(600), 1000), 600);
        assert_eq!(effective_received(None, 100, true, None, 1000), 100);
        assert_eq!(effective_received(None, 100, true, Some(5000), 1000), 1000);
        assert_eq!(effective_received(None, 100, true, Some(5000), -1), 5000);
    }

    #[test]
    fn engine_counts_as_stalled_only_after_three_quiet_seconds() {
        let t0 = Instant::now();
        let at = |s| t0 + Duration::from_secs(s);
        let mut st = DlStat::new();
        assert!(!st.engine_stalled(Some(10), t0));
        assert!(!st.engine_stalled(Some(10), at(2)));
        assert!(st.engine_stalled(Some(10), at(3)));
        assert!(!st.engine_stalled(Some(20), at(4)));
        assert!(st.engine_stalled(None, at(4)));
    }

    #[test]
    fn download_speed_stat_computes_and_decays_smoothly() {
        let t0 = Instant::now();
        let mut st = DlStat { started_at: t0, last_at: t0, last_bytes: 0, speed_bps: 0.0, engine: None };
        st.update(512 * 1024, t0 + Duration::from_millis(500));
        assert!((st.speed_bps - 1024.0 * 1024.0).abs() < 2048.0, "expected ~1MB/s, got {}", st.speed_bps);
        st.update(1024 * 1024, t0 + Duration::from_millis(1000));
        assert!((st.speed_bps - 1024.0 * 1024.0).abs() < 2048.0);
        st.update(1024 * 1024, t0 + Duration::from_millis(2500));
        assert!(st.speed_bps < 600_000.0, "stalled speed should decay, got {}", st.speed_bps);
    }
}
