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

impl App {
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
        if let Some(it) = self.store.downloads.get_mut(id) {
            it.received = got;
            if total > 0 {
                it.total = total;
            }
        }
        self.push_downloads(false);
    }

    #[cfg(not(windows))]
    pub fn on_gtk_download_done(&mut self, gid: u64, ok: bool, canceled: bool, error: String) {
        let Some(id) = self.dl_id_of(gid) else { return };
        self.dl_ops.remove(&id);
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
            } else if canceled {
                it.state = "canceled".into();
            } else {
                it.state = "failed".into();
                it.error = error;
                toast = Some(("dl_failed", json!({ "name": it.filename })));
            }
        }
        self.store.save_downloads();
        self.push_downloads(true);
        self.pages_send("downloads_changed", json!({}));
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
        finish(&deferral);
        let page = self.tab(tab).map(|t| t.url.clone()).unwrap_or_default();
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
        self.dl_ops.insert(id, op);
        self.store.downloads_dirty = true;
        self.toast("dl_start", json!({ "name": fname }));
        self.push_downloads(true);
        self.pages_send("downloads_changed", json!({}));
    }

    #[cfg(windows)]
    pub fn on_dl_progress(&mut self, id: u64) {
        let Some(op) = self.dl_ops.get(&id) else { return };
        let (mut got, mut total) = (0i64, -1i64);
        unsafe {
            let _ = op.BytesReceived(&mut got);
            let _ = op.TotalBytesToReceive(&mut total);
        }
        if let Some(it) = self.store.downloads.get_mut(id) {
            it.received = got;
            it.total = total;
        }
        self.push_downloads(false);
    }

    #[cfg(windows)]
    pub fn on_dl_state(&mut self, id: u64) {
        let Some(op) = self.dl_ops.get(&id).cloned() else { return };
        let mut state = COREWEBVIEW2_DOWNLOAD_STATE::default();
        let mut reason = COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON::default();
        unsafe {
            let _ = op.State(&mut state);
            let _ = op.InterruptReason(&mut reason);
        }
        let path = pwstr_get(|p| unsafe { op.ResultFilePath(p) });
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
                } else if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED {
                    it.state = "canceled".into();
                    it.finished = util::now_ms();
                } else {
                    it.state = "failed".into();
                    it.error = format!("{}", reason.0);
                    it.finished = util::now_ms();
                    toast = Some(("dl_failed", json!({ "name": it.filename })));
                }
            } else if it.state != "paused" {
                it.state = "progress".into();
            }
        }
        let st = self.store.downloads.get(id).map(|i| i.state.clone()).unwrap_or_default();
        if st == "done" || st == "canceled" || st == "failed" {
            self.dl_ops.remove(&id);
        }
        self.store.save_downloads();
        self.push_downloads(true);
        self.pages_send("downloads_changed", json!({}));
        if let Some((k, d)) = toast {
            self.toast(k, d);
        }
    }

    pub fn dl_summary(&self) -> Value {
        let active: Vec<&DlItem> = self.store.downloads.items.iter().filter(|i| i.state == "progress").collect();
        let (mut got, mut tot) = (0i64, 0i64);
        for i in &active {
            if i.total > 0 {
                got += i.received.min(i.total);
                tot += i.total;
            }
        }
        let recent: Vec<&DlItem> = self.store.downloads.items.iter().rev().take(6).collect();
        json!({
            "active": active.len(),
            "progress": if tot > 0 { got as f64 / tot as f64 } else { -1.0 },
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
        if self.popup.visible && self.popup.kind == "downloads" {
            self.update_popup("downloads", s);
        }
        let progress: Vec<&DlItem> = self.store.downloads.items.iter().filter(|i| i.state == "progress" || i.state == "paused").collect();
        if !progress.is_empty() {
            let v = json!(progress);
            self.pages_send("dl_progress", v);
        }
    }

    pub fn downloads_json(&self) -> Value {
        json!({ "items": self.store.downloads.items, "labels": self.store.downloads.labels })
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
                if let Some(op) = self.dl_ops.get(&id) {
                    #[cfg(windows)]
                    unsafe {
                        let _ = op.Cancel();
                    }
                    #[cfg(not(windows))]
                    crate::hooks::cancel_download(*op);
                }
                if let Some(c) = self.dl_cancel.get(&id) {
                    c.store(true, std::sync::atomic::Ordering::Relaxed);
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
                }
            }
            #[cfg(windows)]
            "resume" => {
                if let Some(op) = self.dl_ops.get(&id) {
                    unsafe {
                        let _ = op.Resume();
                    }
                    if let Some(i) = self.store.downloads.get_mut(id) {
                        i.state = "progress".into();
                    }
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
}
