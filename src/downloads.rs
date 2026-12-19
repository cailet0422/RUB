//! Rust streaming downloads and the download organizer. Files become visible
//! under their final name only after the stream has completed successfully.

mod generated;
pub(crate) use generated::register_generated_downloads;
mod navigation;
pub(crate) use navigation::RemotePdf;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use crate::hooks::run;
use std::io::{Read, Write};
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};

use crate::app::App;
use crate::store::DlItem;
use crate::{docview, util};

pub(crate) fn mark_internet_file(_path: &Path) {
    #[cfg(windows)]
    {
        // Preserve the Internet security zone on files downloaded to NTFS.
        let mut stream = _path.as_os_str().to_owned();
        stream.push(":Zone.Identifier");
        let _ = std::fs::write(stream, "[ZoneTransfer]\r\nZoneId=3\r\n");
    }
}

/// Where downloads go (kept in sync with the settings; read from engine callbacks
/// that can't reach the app).
#[derive(Clone)]
pub struct DlPrefs {
    pub dir: PathBuf,
    pub sort: bool,
    pub lang: String,
    pub ask: bool,
}

pub static DL_PREFS: std::sync::Mutex<Option<DlPrefs>> = std::sync::Mutex::new(None);

/// File path for a new download (`None` = the user cancelled the save dialog).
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
}

impl DlStat {
    pub fn new() -> Self {
        let now = Instant::now();
        Self { started_at: now, last_at: now, last_bytes: 0, speed_bps: 0.0 }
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

fn fetch_to_disk(req: &crate::media::Req, uri: &str, path: &Path, paused: &AtomicBool,
                 progress: impl FnMut(i64, i64, Option<String>)) -> Result<(), String> {
    let (mut reply, _) = req.get(&util::agent(), uri, None)?;
    let total = reply.headers().get(http::header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok()?.parse::<i64>().ok()).unwrap_or(-1);
    let mime = reply.headers().get(http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok()).map(String::from);
    copy_body(reply.body_mut().as_reader(), path, total, mime, &req.cancel, paused, progress)
}

fn copy_body(mut body: impl Read, path: &Path, total: i64, mime: Option<String>,
             cancel: &AtomicBool, paused: &AtomicBool,
             mut progress: impl FnMut(i64, i64, Option<String>)) -> Result<(), String> {
    progress(0, total, mime);
    let dir = path.parent().ok_or("Invalid download directory")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut file = tempfile::Builder::new().prefix(".rub-").suffix(".part").tempfile_in(dir)
        .map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; 64 * 1024];
    let mut got = 0i64;
    let mut last = Instant::now();
    loop {
        if cancel.load(Ordering::Relaxed) { return Err("canceled".into()); }
        if paused.load(Ordering::Relaxed) {
            std::thread::park_timeout(Duration::from_millis(150));
            continue;
        }
        let n = body.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 { break }
        file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        got += n as i64;
        if last.elapsed() >= Duration::from_millis(250) {
            progress(got, total, None);
            last = Instant::now();
        }
    }
    if total >= 0 && got != total { return Err("Incomplete download".into()) }
    if cancel.load(Ordering::Relaxed) { return Err("canceled".into()); }
    file.flush().map_err(|e| e.to_string())?;
    mark_internet_file(file.path());
    file.persist_noclobber(path).map_err(|e| e.error.to_string())?;
    Ok(())
}

enum Transfer {
    Request,
    Navigation(net::navigation_body::NavigationBody),
    Blob(net::filemanager_thread::MemoryDownload),
    Data(script::link_download::Data),
}

impl App {
    pub fn record_dl_sample(&mut self, id: u64, got: i64) {
        let now = Instant::now();
        self.dl_stats.entry(id).or_insert_with(DlStat::new).update(got, now);
    }

    pub fn poll_downloads(&mut self) {
        if self.dl_cancel.is_empty() { return }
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
        if !self.dl_cancel.is_empty() {
            self.push_downloads(true);
        }
    }

    pub fn sync_dl_prefs(&self) {
        let s = &self.store.settings;
        if let Ok(mut p) = DL_PREFS.lock() {
            *p = Some(DlPrefs { dir: s.download_dir(), sort: s.auto_sort_downloads, lang: s.language.clone(), ask: s.ask_download });
        }
    }

    pub fn download_url(&mut self, uri: &str, name: &str) {
        self.start_download(uri, name, Transfer::Request);
    }

    fn start_download(&mut self, uri: &str, name: &str, body: Transfer) {
        if self.dl_pause.len() >= 12 { return }
        let generated = matches!(body, Transfer::Blob(_) | Transfer::Data(_));
        let uri = if generated {
            // Generated content is never a network address or a retry target.
            String::new()
        } else {
            let Ok(url) = url::Url::parse(uri) else { return };
            if !crate::app::is_web(uri) || crate::protocol::is_reserved(&url)
                || !url.username().is_empty() || url.password().is_some() { return }
            uri.to_owned()
        };
        let Some(path) = destination_for(name, &uri) else { return };
        let req = if matches!(body, Transfer::Request) { self.media_request(self.active(), &uri) }
            else { crate::media::Req::default() };
        let path = util::unique_path(path);
        let paused = Arc::new(AtomicBool::new(false));
        let fname = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let cat = util::category_for(&util::ext_of(&fname));
        let page = self.tab(self.active()).map(|t| t.url.clone()).unwrap_or_default();
        let page = if generated {
            url::Url::parse(&page).map(|url| url.origin().ascii_serialization()).unwrap_or_default()
        } else { page };
        let id = self.store.downloads.add(DlItem {
            url: uri.clone(),
            path: path.to_string_lossy().to_string(),
            filename: fname.clone(),
            total: -1,
            received: 0,
            state: "progress".into(),
            category: cat.into(),
            source: if generated { "generated" } else { "web" }.into(),
            page,
            ..Default::default()
        });
        self.dl_cancel.insert(id, req.cancel.clone());
        self.dl_pause.insert(id, paused.clone());
        self.dl_stats.insert(id, DlStat::new());
        self.store.downloads_dirty = true;
        self.toast("dl_start", json!({ "name": fname }));
        self.push_downloads(true);
        self.pages_send("downloads_changed", json!({}));
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let progress = |got, total, mime| {
                run(&proxy, move |app| {
                    if let Some(it) = app.store.downloads.get_mut(id)
                        && matches!(it.state.as_str(), "progress" | "paused") {
                        if let Some(mime) = mime { it.mime = mime; }
                        it.received = got;
                        it.total = total;
                        app.record_dl_sample(id, got);
                        app.push_downloads(false);
                    }
                });
            };
            let result = match body {
                Transfer::Request => fetch_to_disk(&req, &uri, &path, &paused, progress),
                Transfer::Navigation(stream) => {
                    let length = stream.content_length.and_then(|n| i64::try_from(n).ok()).unwrap_or(-1);
                    let mime = stream.content_type.clone();
                    copy_body(stream, &path, length, Some(mime), &req.cancel, &paused, progress)
                }
                Transfer::Blob(stream) => {
                    let length = stream.remaining() as i64;
                    copy_body(stream, &path, length, None, &req.cancel, &paused, progress)
                }
                Transfer::Data(data) => match data.decode() {
                    Some(bytes) => copy_body(bytes.as_slice(), &path, bytes.len() as i64, None, &req.cancel, &paused, progress),
                    None => Err("Invalid data URL".into()),
                },
            };
            let canceled = req.cancel.load(Ordering::Relaxed);
            run(&proxy, move |app| app.finish_web_download(id, result.is_ok(), canceled, result.err().unwrap_or_default()));
        });
    }

    fn finish_web_download(&mut self, id: u64, ok: bool, canceled: bool, error: String) {
        self.dl_pause.remove(&id);
        self.dl_cancel.remove(&id);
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
                if let Some(c) = self.dl_cancel.get(&id) {
                    c.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                self.dl_stats.remove(&id);
                if let Some(i) = self.store.downloads.get_mut(id) {
                    i.state = "canceled".into();
                    i.finished = util::now_ms();
                }
            }
            "pause" => {
                if let Some(paused) = self.dl_pause.get(&id).filter(|_| it.state == "progress") {
                    paused.store(true, Ordering::Relaxed);
                    if let Some(i) = self.store.downloads.get_mut(id) {
                        i.state = "paused".into();
                    }
                    if let Some(st) = self.dl_stats.get_mut(&id) {
                        st.speed_bps = 0.0;
                    }
                }
            }
            "resume" => {
                if let Some(paused) = self.dl_pause.get(&id).filter(|_| it.state == "paused") {
                    paused.store(false, Ordering::Relaxed);
                    let got = self.store.downloads.get(id).map(|i| i.received).unwrap_or(0);
                    if let Some(i) = self.store.downloads.get_mut(id) {
                        i.state = "progress".into();
                    }
                    let now = Instant::now();
                    self.dl_stats.insert(id, DlStat { started_at: now, last_at: now, last_bytes: got, speed_bps: 0.0 });
                }
            }
            "retry" => {
                if it.source == "web" && !it.url.is_empty() {
                    self.download_url(&it.url, &it.filename);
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
    use super::DlStat;
    use std::time::{Duration, Instant};

    #[test]
    fn download_speed_stat_computes_and_decays_smoothly() {
        let t0 = Instant::now();
        let mut st = DlStat { started_at: t0, last_at: t0, last_bytes: 0, speed_bps: 0.0 };
        st.update(512 * 1024, t0 + Duration::from_millis(500));
        assert!((st.speed_bps - 1024.0 * 1024.0).abs() < 2048.0, "expected ~1MB/s, got {}", st.speed_bps);
        st.update(1024 * 1024, t0 + Duration::from_millis(1000));
        assert!((st.speed_bps - 1024.0 * 1024.0).abs() < 2048.0);
        st.update(1024 * 1024, t0 + Duration::from_millis(2500));
        assert!(st.speed_bps < 600_000.0, "stalled speed should decay, got {}", st.speed_bps);
    }
}
