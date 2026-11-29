//! IPC between the HTML UI (chrome, popup, internal pages) and the Rust core.
//! Only pages served from `http://rub.app/` may call these commands.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use wry::WebView;

use crate::app::{App, NEWTAB, is_web};
use crate::hooks::{Src, run};
use crate::{extensions, protocol, util};

fn s(m: &Value, k: &str) -> String {
    m.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}
fn u(m: &Value, k: &str) -> u64 {
    m.get(k).and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok()))).unwrap_or(0)
}
fn f(m: &Value, k: &str) -> f64 {
    m.get(k).and_then(Value::as_f64).unwrap_or(0.0)
}
fn b(m: &Value, k: &str) -> bool {
    m.get(k).and_then(Value::as_bool).unwrap_or(false)
}
fn rect4(m: &Value) -> [f64; 4] {
    let r = m.get("rect");
    let g = |k: &str| r.and_then(|r| r.get(k)).and_then(Value::as_f64).unwrap_or(0.0);
    [g("left"), g("top"), g("right"), g("bottom")]
}

impl App {
    fn src_wv(&self, src: Src) -> Option<&WebView> {
        match src {
            Src::Ui(w) => self.win(w).map(|w| &w.ui),
            Src::Popup => self.popup.wv.as_ref(),
            Src::Tab(id) => self.tab(id).and_then(|t| t.wv.as_ref()),
            Src::ExtPopup => None,
        }
    }

    pub fn respond(&self, src: Src, rid: u64, v: Value) {
        if let Some(wv) = self.src_wv(src) {
            let _ = wv.evaluate_script(&format!("window.BRRR&&BRRR._resolve({rid},{v})"));
        }
    }

    pub fn on_ipc(&mut self, src: Src, url: &str, body: &str) {
        if !protocol::is_internal(url) {
            return;
        }
        let Ok(m) = serde_json::from_str::<Value>(body) else { return };
        let cmd = s(&m, "cmd");
        if !matches!(cmd.as_str(), "popup_size" | "popup_ready" | "ui_ready") {
            self.focus_from(src);
        }
        let rid = m.get("rid").and_then(Value::as_u64);
        let reply = rid.map(|r| (src, r));
        if let Some(v) = self.dispatch(src, &cmd, &m, reply) {
            if let Some(r) = rid {
                self.respond(src, r, v);
            }
        }
    }

    /// Returns `Some(value)` to answer right away, `None` when the answer comes later.
    fn dispatch(&mut self, src: Src, cmd: &str, m: &Value, reply: Option<(Src, u64)>) -> Option<Value> {
        let ok = Some(json!({ "ok": true }));
        if cmd.starts_with("pw_") || cmd == "get_passwords" {
            return self.pw_dispatch(src, cmd, m, reply);
        }
        match cmd {
            "theme_import" => {
                self.theme_import(&s(m, "value"), reply);
                None
            }
            "accent_color" => Some(json!({ "color": crate::util::system_accent() })),
            "update_status" => Some(self.update_json()),
            "update_check" => {
                self.update_check(true);
                Some(self.update_json())
            }
            "update_download" => {
                self.update_download();
                ok
            }
            "update_restart" => {
                self.update_restart();
                ok
            }
            "update_page" => {
                let page = self.update_json().get("page").and_then(Value::as_str).unwrap_or("").to_string();
                self.hide_popup();
                self.new_tab(Some(&page), true, None);
                ok
            }
            "default_status" => Some(json!({ "isDefault": crate::defaultbrowser::is_default(), "registered": crate::defaultbrowser::is_registered() })),
            "default_set" => {
                self.hide_popup();
                Some(self.set_default_browser())
            }
            "default_dismiss" => {
                self.hide_popup();
                self.store.settings.default_asked = true;
                self.store.save_settings();
                ok
            }
            "copy_text" => {
                if let Ok(mut c) = arboard::Clipboard::new() {
                    let _ = c.set_text(s(m, "text"));
                }
                ok
            }
            "pick_theme_image" => {
                let p = rfd::FileDialog::new().add_filter("Image", &["png", "jpg", "jpeg", "webp", "gif"]).pick_file();
                match p {
                    Some(p) => {
                        let ext = util::ext_of(&p.to_string_lossy());
                        let dir = self.store.dir.join("themes").join("custom");
                        let _ = std::fs::create_dir_all(&dir);
                        let name = format!("frame_{}.{}", util::now_ms(), ext);
                        let okc = std::fs::copy(&p, dir.join(&name)).is_ok();
                        Some(json!({ "ok": okc, "url": format!("/api/theme?id=custom&file={}", util::url_encode(&name)) }))
                    }
                    None => Some(json!({ "ok": false })),
                }
            }
            // ---------------------------------------------------- lifecycle
            "ui_ready" => {
                if let Src::Ui(w) = src {
                    if let Some(win) = self.win_mut(w) {
                        win.ui_ready = true;
                    }
                    self.push_state_win(w);
                }
                self.ensure_popup_wv();
                let p = self.proxy.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(1500));
                    run(&p, |app| app.refresh_extensions(None));
                });
                ok
            }
            "popup_ready" => {
                self.popup_ready();
                ok
            }
            "get_state" => Some(json!({
                "settings": self.store.settings,
                "tools": { "ytdlp": self.tools.ytdlp.as_ref().map(|p| p.to_string_lossy().to_string()), "ffmpeg": self.tools.ffmpeg.as_ref().map(|p| p.to_string_lossy().to_string()) },
                "version": env!("CARGO_PKG_VERSION"),
                "dataDir": self.store.dir.to_string_lossy(),
                "downloadDir": self.store.settings.download_dir().to_string_lossy(),
                "captureDir": self.store.settings.capture_dir().to_string_lossy(),
                "webview": wry::webview_version().unwrap_or_default(),
                "engine": if cfg!(windows) { "WebView2" } else { "WebKitGTK" },
                "os": std::env::consts::OS,
                "portable": crate::util::is_portable(),
                "passwords": crate::passwords::SUPPORTED,
                "extensions": cfg!(windows),
            })),

            // ---------------------------------------------------- tabs & navigation
            "new_tab" => {
                let url = s(m, "url");
                self.new_tab(if url.is_empty() { None } else { Some(&url) }, !b(m, "background"), Some(self.active()));
                ok
            }
            "close_tab" => {
                self.close_tab(u(m, "id"));
                ok
            }
            "activate_tab" => {
                self.activate(u(m, "id"));
                ok
            }
            "move_tab" => {
                self.move_tab(u(m, "id"), u(m, "index") as usize);
                ok
            }
            "mute_tab" => {
                self.toggle_mute(u(m, "id"));
                ok
            }
            "tab_menu" => {
                let id = u(m, "id");
                let (x, y) = (f(m, "x"), f(m, "y"));
                let count = self.win_of_tab(id).and_then(|w| self.win(w)).map(|w| w.tabs.len()).unwrap_or(1);
                let t = self.tab(id).map(|t| json!({ "id": t.id, "muted": t.muted, "audio": t.audio, "count": count, "wins": self.wins.len(), "closed": !self.closed.is_empty() }));
                if let Some(d) = t {
                    self.open_popup("tab_menu", d, [x, y, x, y], "left", false);
                }
                ok
            }
            "tab_action" => {
                let id = u(m, "id");
                self.hide_popup();
                match s(m, "action").as_str() {
                    "reload" => {
                        if let Some(wv) = self.tab(id).and_then(|t| t.wv.as_ref()) {
                            let _ = wv.reload();
                        }
                    }
                    "duplicate" => self.duplicate_tab(id),
                    "mute" => self.toggle_mute(id),
                    "close" => self.close_tab(id),
                    "move_new_window" => {
                        self.pending_wins.push(crate::app::PendingWin { kind: self.kind_of_tab(id), urls: vec![], session: None, adopt_tab: Some(id) });
                    }
                    "close_others" => {
                        let w = self.win_of_tab(id).unwrap_or(self.cur_id());
                        let ids: Vec<u64> = self.win(w).map(|w| w.tabs.iter().map(|t| t.id).filter(|x| *x != id).collect()).unwrap_or_default();
                        self.activate(id);
                        for x in ids {
                            self.close_tab(x);
                        }
                    }
                    "close_right" => {
                        let w = self.win_of_tab(id).unwrap_or(self.cur_id());
                        let tabs: Vec<u64> = self.win(w).map(|w| w.tabs.iter().map(|t| t.id).collect()).unwrap_or_default();
                        if let Some(i) = tabs.iter().position(|t| *t == id) {
                            let ids: Vec<u64> = tabs[i + 1..].to_vec();
                            for x in ids {
                                self.close_tab(x);
                            }
                        }
                    }
                    "reopen" => self.reopen_tab(),
                    "new" => {
                        self.new_tab(None, true, Some(id));
                    }
                    "bookmark" => {
                        if let Some(t) = self.tab(id) {
                            let (url, title) = (t.url.clone(), t.title.clone());
                            if self.store.bookmarks.find_url(&url).is_none() {
                                self.store.bookmarks.add(1, None, "url", &title, &url);
                                self.store.save_bookmarks();
                                self.push_bookmarks();
                            }
                        }
                    }
                    _ => {}
                }
                ok
            }
            "navigate" => {
                let text = s(m, "text");
                match src {
                    Src::Tab(id) if !b(m, "newtab") => {
                        let url = self.resolve_input(&text);
                        self.navigate(id, &url);
                    }
                    _ if b(m, "newtab") => {
                        self.new_tab(Some(&text), !b(m, "background"), Some(self.active()));
                    }
                    _ => {
                        self.hide_popup();
                        self.navigate_active(&text);
                    }
                }
                ok
            }
            "open_url" => {
                let url = s(m, "url");
                if b(m, "newtab") {
                    self.new_tab(Some(&url), !b(m, "background"), Some(self.active()));
                } else {
                    let id = match src {
                        Src::Tab(id) => id,
                        _ => self.active(),
                    };
                    let r = self.resolve_input(&url);
                    self.navigate(id, &r);
                }
                self.hide_popup();
                ok
            }
            "open_page" => {
                self.hide_popup();
                self.open_page(&s(m, "name"));
                ok
            }
            "back" | "forward" | "reload" | "stop" | "home" => {
                let a: &'static str = match cmd {
                    "back" => "back",
                    "forward" => "forward",
                    "reload" => "reload",
                    "stop" => "stop",
                    _ => "home",
                };
                self.on_action(a, src);
                ok
            }
            "action" => {
                let name = s(m, "name");
                let keep = name.starts_with("zoom_");
                if !keep {
                    self.hide_popup();
                }
                let leaked: &'static str = match name.as_str() {
                    "new_tab" => "new_tab",
                    "reopen_tab" => "reopen_tab",
                    "bookmarks" => "bookmarks",
                    "downloads" => "downloads",
                    "history" => "history",
                    "extensions" => "extensions",
                    "settings" => "settings",
                    "about" => "about",
                    "open_file" => "open_file",
                    "fullscreen" => "fullscreen",
                    "capture_region" => "capture_region",
                    "capture_visible" => "capture_visible",
                    "capture_full" => "capture_full",
                    "capture_folder" => "capture_folder",
                    "devtools" => "devtools",
                    "task_manager" => "task_manager",
                    "print" => "print",
                    "zoom_in" => "zoom_in",
                    "zoom_out" => "zoom_out",
                    "zoom_reset" => "zoom_reset",
                    "toggle_dark" => "toggle_dark",
                    "toggle_bm_bar" => "toggle_bm_bar",
                    "clear_data" => "clear_data",
                    "quit" => "quit",
                    "focus_address" => "focus_address",
                    "home" => "home",
                    "new_window" => "new_window",
                    "new_incognito" => "new_incognito",
                    "new_mobile" => "new_mobile",
                    "close_window" => "close_window",
                    "passwords" => "passwords",
                    "themes" => "themes",
                    "update_restart" => "update_restart",
                    "set_default" => "set_default",
                    "restart_browser" => "restart_browser",
                    _ => "",
                };
                if !leaked.is_empty() {
                    self.on_action(leaked, src);
                }
                ok
            }
            "focus_content" => {
                if let Some(wv) = self.active_wv() {
                    let _ = wv.focus();
                }
                ok
            }
            "win" => {
                if let Src::Ui(w) = src {
                    self.win_action(w, &s(m, "action"), &s(m, "dir"));
                }
                ok
            }

            // ---------------------------------------------------- omnibox
            "omni_input" => {
                self.omni(&s(m, "text"), rect4(m));
                ok
            }
            "omni_key" => {
                if self.popup.visible && self.popup.kind == "omni" {
                    let d = s(m, "dir");
                    self.popup_eval(&format!("P.omniMove({})", json!(d)));
                }
                ok
            }
            "omni_close" => {
                if self.popup.kind == "omni" {
                    self.hide_popup();
                }
                ok
            }
            "omni_sel" => {
                self.ui_send("omni_sel", json!(s(m, "value")));
                ok
            }
            "omni_pick" => {
                self.hide_popup();
                let v = s(m, "value");
                self.ui_send("omni_done", json!(v));
                self.navigate_active(&v);
                ok
            }

            // ---------------------------------------------------- popups
            "popup" => {
                let kind = s(m, "kind");
                let rect = rect4(m);
                let align = if m.get("align").is_some() { s(m, "align") } else { "left".into() };
                let data = match kind.as_str() {
                    "menu" => {
                        let z = self.tab(self.active()).map(|t| t.zoom).unwrap_or(1.0);
                        json!({ "update": if self.update.state == "ready" { self.update.release.as_ref().map(|r| r.version.clone()) } else { None }, "zoom": z, "theme": self.store.settings.theme, "dark": crate::app::theme_code(&self.store.settings.theme, &self.cw().window) == 2, "kind": self.cw().kind.as_str(), "bmBar": self.store.settings.show_bookmark_bar })
                    }
                    "media" => self.media_popup_data(),
                    "downloads" => self.dl_summary(),
                    "extensions" => self.ext_popup_data(),
                    "star" => self.star_data(),
                    "pw_save" | "pw_site" => self.pw_popup_data(&kind),
                    "bm_folder" => {
                        let id = u(m, "id");
                        let node = self.store.bookmarks.get(id).cloned();
                        json!({ "node": node })
                    }
                    "bm_overflow" => {
                        let ids: Vec<u64> = m.get("ids").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_u64).collect()).unwrap_or_default();
                        let nodes: Vec<Value> = ids.iter().filter_map(|i| self.store.bookmarks.get(*i)).map(|n| json!(n)).collect();
                        json!({ "node": { "id": 0, "type": "folder", "title": "", "children": nodes } })
                    }
                    _ => m.get("data").cloned().unwrap_or(json!({})),
                };
                self.open_popup(&kind, data, rect, &align, false);
                ok
            }
            "popup_size" => {
                self.on_popup_size(u(m, "seq"), f(m, "w"), f(m, "h"));
                ok
            }
            "popup_close" => {
                self.hide_popup();
                ok
            }
            "toast_action" => {
                self.hide_popup();
                let path = PathBuf::from(s(m, "path"));
                match s(m, "action").as_str() {
                    "open" => {
                        let id = u(m, "id");
                        if id > 0 {
                            self.dl_action(id, "open");
                        } else if path.is_file() {
                            self.open_file(&path);
                        }
                    }
                    "folder" => util::show_in_folder(&path),
                    "downloads" => self.open_page("downloads"),
                    _ => {}
                }
                ok
            }

            // ---------------------------------------------------- media
            "media_download" => {
                let v = s(m, "variant");
                self.media_download(u(m, "tab"), u(m, "id"), if v.is_empty() { None } else { Some(v) });
                ok
            }
            "media_ytdlp" => {
                let t = u(m, "tab");
                self.ytdlp_download(if t == 0 { self.active() } else { t });
                ok
            }

            // ---------------------------------------------------- capture
            "capture" => {
                let mode = s(m, "mode");
                self.capture(&mode);
                ok
            }
            "capture_region_done" => {
                self.capture_region_done(f(m, "x"), f(m, "y"), f(m, "w"), f(m, "h"), b(m, "copy"));
                ok
            }
            "capture_cancel" => {
                self.hide_popup();
                ok
            }

            // ---------------------------------------------------- bookmarks
            "get_bookmarks" => Some(json!({ "bar": self.store.bookmarks.bar, "other": self.store.bookmarks.other })),
            "bm_open" => {
                let id = u(m, "id");
                let url = self.store.bookmarks.get(id).map(|n| n.url.clone()).unwrap_or_default();
                self.hide_popup();
                if !url.is_empty() {
                    if b(m, "newtab") {
                        self.new_tab(Some(&url), !b(m, "background"), Some(self.active()));
                    } else {
                        let a = self.active();
                        let r = self.resolve_input(&url);
                        self.navigate(a, &r);
                    }
                }
                ok
            }
            "bm_open_all" => {
                let id = u(m, "id");
                let urls: Vec<String> = self
                    .store
                    .bookmarks
                    .get(id)
                    .map(|n| n.children.iter().filter(|c| c.kind == "url").map(|c| c.url.clone()).collect())
                    .unwrap_or_default();
                self.hide_popup();
                for u in urls.iter().take(30) {
                    self.new_tab(Some(u), false, None);
                }
                ok
            }
            "bm_add" => {
                let kind = if s(m, "kind") == "folder" { "folder" } else { "url" };
                let parent = if u(m, "parent") == 0 { 1 } else { u(m, "parent") };
                let idx = m.get("index").and_then(Value::as_u64).map(|i| i as usize);
                let id = self.store.bookmarks.add(parent, idx, kind, &s(m, "title"), &s(m, "url"));
                self.store.save_bookmarks();
                self.push_bookmarks();
                Some(json!({ "ok": id.is_some(), "id": id }))
            }
            "bm_update" | "bm_save" => {
                let id = u(m, "id");
                let title = m.get("title").and_then(Value::as_str);
                let url = m.get("url").and_then(Value::as_str);
                self.store.bookmarks.update(id, title, url);
                if let Some(p) = m.get("parent").and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok()))) {
                    if self.store.bookmarks.parent_of(id) != Some(p) {
                        let n = self.store.bookmarks.get(p).map(|n| n.children.len()).unwrap_or(0);
                        self.store.bookmarks.move_to(id, p, n);
                    }
                }
                self.store.save_bookmarks();
                self.push_bookmarks();
                if cmd == "bm_save" {
                    self.hide_popup();
                }
                ok
            }
            "bm_remove" => {
                let ok2 = self.store.bookmarks.remove(u(m, "id"));
                self.store.save_bookmarks();
                self.push_bookmarks();
                if src == Src::Popup {
                    self.hide_popup();
                }
                Some(json!({ "ok": ok2 }))
            }
            "bm_move" => {
                let r = self.store.bookmarks.move_to(u(m, "id"), u(m, "parent"), u(m, "index") as usize);
                self.store.save_bookmarks();
                self.push_bookmarks();
                Some(json!({ "ok": r }))
            }
            "bm_import" => Some(self.bm_import(&s(m, "browser"))),

            // ---------------------------------------------------- downloads
            "get_downloads" => Some(self.downloads_json()),
            "dl_action" => Some(self.dl_action(u(m, "id"), &s(m, "action"))),
            "dl_bulk" => {
                let ids: Vec<u64> = m.get("ids").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_u64).collect()).unwrap_or_default();
                Some(self.dl_bulk(&ids, &s(m, "action"), &s(m, "label")))
            }
            "dl_set_labels" => {
                let id = u(m, "id");
                let labels: Vec<String> = m.get("labels").and_then(Value::as_array).map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default();
                if let Some(i) = self.store.downloads.get_mut(id) {
                    i.labels = labels;
                }
                self.store.save_downloads();
                self.pages_send("downloads_changed", json!({}));
                ok
            }
            "dl_labels" => {
                if let Ok(l) = serde_json::from_value(m.get("labels").cloned().unwrap_or(json!([]))) {
                    self.store.downloads.labels = l;
                }
                self.store.save_downloads();
                self.pages_send("downloads_changed", json!({}));
                ok
            }
            "dl_label_rename" => {
                let (old, new) = (s(m, "old"), s(m, "new"));
                for l in self.store.downloads.labels.iter_mut() {
                    if l.name == old {
                        l.name = new.clone();
                    }
                }
                for i in self.store.downloads.items.iter_mut() {
                    for l in i.labels.iter_mut() {
                        if *l == old {
                            *l = new.clone();
                        }
                    }
                }
                self.store.save_downloads();
                self.pages_send("downloads_changed", json!({}));
                ok
            }
            "dl_label_delete" => {
                let name = s(m, "name");
                self.store.downloads.labels.retain(|l| l.name != name);
                for i in self.store.downloads.items.iter_mut() {
                    i.labels.retain(|l| *l != name);
                }
                self.store.save_downloads();
                self.pages_send("downloads_changed", json!({}));
                ok
            }
            "dl_cleanup" => Some(self.dl_cleanup()),

            // ---------------------------------------------------- history
            "get_history" => Some(self.history_json(&s(m, "q"))),
            "history_remove" => {
                let url = s(m, "url");
                self.store.history.entries.retain(|e| e.url != url);
                self.store.history_dirty = true;
                ok
            }
            "history_clear" => {
                self.store.history.entries.clear();
                self.store.save_history();
                ok
            }
            "clear_data" => {
                self.on_action("clear_data", src);
                ok
            }

            // ---------------------------------------------------- extensions
            "get_extensions" => {
                self.refresh_extensions(reply);
                None
            }
            "ext_install" => {
                self.ext_install(&s(m, "source"), &s(m, "value"), reply);
                None
            }
            "ext_install_current" => {
                self.hide_popup();
                let url = self.tab(self.active()).map(|t| t.url.clone()).unwrap_or_default();
                match extensions::store_kind(&url) {
                    "chrome" => self.ext_install("chrome", &url, None),
                    "firefox" => self.ext_install("firefox", &url, None),
                    _ => {}
                }
                ok
            }
            "ext_pick" => {
                let folder = b(m, "folder");
                let picked = if folder {
                    rfd::FileDialog::new().pick_folder()
                } else {
                    rfd::FileDialog::new().add_filter("Extension", &["crx", "xpi", "zip"]).pick_file()
                };
                match picked {
                    Some(p) => {
                        self.ext_install(if folder { "folder" } else { "file" }, &p.to_string_lossy(), reply);
                        None
                    }
                    None => Some(json!({ "ok": false, "error": "cancel" })),
                }
            }
            "ext_toggle" => {
                self.ext_toggle(&s(m, "id"), b(m, "on"), reply);
                None
            }
            "ext_remove" => {
                self.ext_remove(&s(m, "id"), reply);
                None
            }
            "ext_pin" => {
                self.ext_pin(&s(m, "id"));
                if self.popup.visible && self.popup.kind == "extensions" {
                    let d = self.ext_popup_data();
                    self.update_popup("extensions", d);
                }
                ok
            }
            "ext_open" => {
                let id = s(m, "id");
                let r = if m.get("rect").is_some() { rect4(m) } else { self.popup.anchor };
                self.hide_popup();
                self.open_ext_popup(&id, r);
                ok
            }
            "ext_options" => {
                let id = s(m, "id");
                if let Some(e) = self.store.exts.items.iter().find(|e| e.id == id).cloned() {
                    self.hide_popup();
                    if !e.options.is_empty() {
                        let u = format!("chrome-extension://{}/{}", e.id, e.options.trim_start_matches('/'));
                        self.new_tab(Some(&u), true, Some(self.active()));
                    }
                }
                ok
            }

            // ---------------------------------------------------- files & settings
            "set_settings" => {
                self.apply_settings(m.get("patch").cloned().unwrap_or(json!({})));
                ok
            }
            "pick_folder" => {
                let p = rfd::FileDialog::new().pick_folder();
                Some(json!({ "path": p.map(|p| p.to_string_lossy().to_string()) }))
            }
            "pick_file" => {
                let p = rfd::FileDialog::new().pick_file();
                Some(json!({ "path": p.map(|p| p.to_string_lossy().to_string()) }))
            }
            "pick_bg" => {
                let p = rfd::FileDialog::new().add_filter("Image", &["png", "jpg", "jpeg", "webp", "gif", "avif"]).pick_file();
                match p {
                    Some(p) => {
                        let ext = util::ext_of(&p.to_string_lossy());
                        let dir = self.store.dir.join("backgrounds");
                        let _ = std::fs::create_dir_all(&dir);
                        let name = format!("bg_{}.{}", util::now_ms(), ext);
                        let ok2 = std::fs::copy(&p, dir.join(&name)).is_ok();
                        Some(json!({ "ok": ok2, "name": name }))
                    }
                    None => Some(json!({ "ok": false })),
                }
            }
            "open_path" => {
                let p = PathBuf::from(s(m, "path"));
                self.open_file(&p);
                ok
            }
            "open_external" => {
                util::open_path(Path::new(&s(m, "path")));
                ok
            }
            "show_in_folder" => {
                util::show_in_folder(Path::new(&s(m, "path")));
                ok
            }
            "detect_tools" => {
                // `auto`: ignore the saved paths and search the usual places.
                let auto = m.get("auto").and_then(Value::as_bool).unwrap_or(false);
                let (yp, fp) = if auto { (String::new(), String::new()) } else { (self.store.settings.ytdlp_path.clone(), self.store.settings.ffmpeg_path.clone()) };
                self.tools.ytdlp = util::resolve_tool(&yp, "yt-dlp");
                self.tools.ffmpeg = util::resolve_tool(&fp, "ffmpeg");
                Some(json!({
                    "ytdlp": self.tools.ytdlp.as_ref().map(|p| p.to_string_lossy().to_string()),
                    "ffmpeg": self.tools.ffmpeg.as_ref().map(|p| p.to_string_lossy().to_string()),
                }))
            }
            _ => Some(json!({ "ok": false, "error": format!("unknown command {cmd}") })),
        }
    }

    fn star_data(&mut self) -> Value {
        let Some(t) = self.tab(self.active()) else { return json!({}) };
        let (url, title) = (t.url.clone(), t.title.clone());
        if url.starts_with(NEWTAB) || url.is_empty() {
            return json!({ "none": true });
        }
        let (id, created) = match self.store.bookmarks.find_url(&url) {
            Some(n) => (n.id, false),
            None => {
                let t = if title.is_empty() { protocol::to_display(&url) } else { title.clone() };
                let id = self.store.bookmarks.add(1, None, "url", &t, &url).unwrap_or(0);
                self.store.save_bookmarks();
                self.push_bookmarks();
                (id, true)
            }
        };
        let n = self.store.bookmarks.get(id).cloned();
        json!({
            "id": id,
            "title": n.as_ref().map(|n| n.title.clone()).unwrap_or(title),
            "url": url,
            "parent": self.store.bookmarks.parent_of(id),
            "folders": self.folder_list(),
            "created": created,
        })
    }

    fn history_json(&self, q: &str) -> Value {
        let ql = q.to_lowercase();
        let mut v: Vec<&crate::store::HistEntry> = self
            .store
            .history
            .entries
            .iter()
            .filter(|e| ql.is_empty() || e.url.to_lowercase().contains(&ql) || e.title.to_lowercase().contains(&ql))
            .collect();
        v.sort_by(|a, b| b.last.cmp(&a.last));
        v.truncate(1000);
        json!(v)
    }

    fn bm_import(&mut self, browser: &str) -> Value {
        let local = dirs::data_local_dir().unwrap_or_default();
        let (path, label) = match browser {
            "whale" => (local.join("Naver\\Naver Whale\\User Data\\Default\\Bookmarks"), "웨일에서 가져옴"),
            "chrome" => (local.join("Google\\Chrome\\User Data\\Default\\Bookmarks"), "Chrome에서 가져옴"),
            "edge" => (local.join("Microsoft\\Edge\\User Data\\Default\\Bookmarks"), "Edge에서 가져옴"),
            _ => match rfd::FileDialog::new().pick_file() {
                Some(p) => (p, "가져온 북마크"),
                None => return json!({ "ok": false, "error": "cancel" }),
            },
        };
        let Ok(text) = std::fs::read_to_string(&path) else { return json!({ "ok": false, "error": "notfound" }) };
        let Ok(v) = serde_json::from_str::<Value>(&text) else { return json!({ "ok": false, "error": "format" }) };
        let n = self.store.bookmarks.import_chromium(&v, label);
        self.store.save_bookmarks();
        self.push_bookmarks();
        json!({ "ok": n > 0, "count": n })
    }

    fn omni(&mut self, text: &str, rect: [f64; 4]) {
        self.omni_seq += 1;
        let seq = self.omni_seq;
        let t = text.trim().to_string();
        if t.is_empty() {
            if self.popup.kind == "omni" {
                self.hide_popup();
            }
            return;
        }
        let lower = t.to_lowercase();
        let url = self.resolve_input(&t);
        let is_search = url == self.store.settings.search_url(&t);
        let mut items = vec![json!({ "type": if is_search { "search" } else { "url" }, "text": t, "url": protocol::to_display(&url) })];
        let strip = |u: &str| -> String {
            u.trim_start_matches("https://").trim_start_matches("http://").trim_start_matches("www.").to_lowercase()
        };
        let mut cands: Vec<(i64, String, String, &'static str)> = vec![];
        for bm in self.store.bookmarks.all_urls() {
            let su = strip(&bm.url);
            if su.contains(&lower) || bm.title.to_lowercase().contains(&lower) {
                let score = 500 + if su.starts_with(&lower) { 1000 } else { 0 };
                cands.push((score, bm.url.clone(), bm.title.clone(), "bookmark"));
            }
        }
        let now = util::now_ms();
        for h in self.store.history.entries.iter().rev().take(4000) {
            let su = strip(&h.url);
            if su.contains(&lower) || h.title.to_lowercase().contains(&lower) {
                let age_h = (now.saturating_sub(h.last) / 3_600_000) as i64;
                let score = (h.visits as i64 * 20).min(400) - age_h.min(300) + if su.starts_with(&lower) { 1000 } else { 0 };
                cands.push((score, h.url.clone(), h.title.clone(), "history"));
            }
        }
        cands.sort_by(|a, b| b.0.cmp(&a.0));
        let mut seen = std::collections::HashSet::new();
        seen.insert(url.clone());
        for (_, u, title, kind) in cands {
            if seen.insert(u.clone()) {
                items.push(json!({ "type": kind, "text": title, "url": u }));
            }
            if items.len() >= 7 {
                break;
            }
        }
        let data = json!({
            "seq": seq,
            "text": t,
            "items": items,
            "suggest": [],
            "engine": self.store.settings.search_engine,
            "width": (rect[2] - rect[0]).max(320.0),
        });
        if self.popup.visible && self.popup.kind == "omni" {
            self.popup.anchor = rect;
            self.update_popup("omni", data.clone());
        } else {
            self.open_popup("omni", data.clone(), rect, "left", true);
        }
        if self.store.settings.search_suggest && is_search && t.chars().count() < 80 {
            let engine = self.store.settings.search_engine.clone();
            let lang = self.store.settings.language.clone();
            let p = self.proxy.clone();
            let q = t.clone();
            SUGGEST_SEQ.store(seq, std::sync::atomic::Ordering::Relaxed);
            std::thread::spawn(move || {
                // Typing fast: only the last keystroke in a short burst asks the server.
                std::thread::sleep(std::time::Duration::from_millis(70));
                if SUGGEST_SEQ.load(std::sync::atomic::Ordering::Relaxed) != seq {
                    return;
                }
                let list = fetch_suggest(&engine, &q, &lang);
                if list.is_empty() {
                    return;
                }
                run(&p, move |app| {
                    if app.omni_seq != seq || app.popup.kind != "omni" || !app.popup.visible {
                        return;
                    }
                    let mut d = data;
                    d["suggest"] = json!(list);
                    app.update_popup("omni", d);
                });
            });
        }
        let _ = is_web;
    }
}

/// Latest omnibox request that wants server suggestions.
static SUGGEST_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn fetch_suggest(engine: &str, q: &str, lang: &str) -> Vec<String> {
    let e = util::url_encode(q);
    let agent = util::agent();
    let (url, naver) = match engine {
        "naver" => (format!("https://ac.search.naver.com/nx/ac?q={e}&con=0&frm=nv&ans=2&r_format=json&r_enc=UTF-8&r_unicode=0&t_koreng=1&run=2&rev=4&q_enc=UTF-8&st=100"), true),
        "duckduckgo" => (format!("https://duckduckgo.com/ac/?q={e}&type=list"), false),
        "bing" => (format!("https://api.bing.com/osjson.aspx?query={e}"), false),
        _ => (format!("https://suggestqueries.google.com/complete/search?client=firefox&hl={lang}&q={e}"), false),
    };
    let Ok(mut r) = agent.get(&url).call() else { return vec![] };
    let Ok(bytes) = r.body_mut().with_config().limit(512 * 1024).read_to_vec() else { return vec![] };
    let text = crate::docview::decode_text(&bytes);
    let Ok(v) = serde_json::from_str::<Value>(&text) else { return vec![] };
    let mut out = vec![];
    if naver {
        if let Some(arr) = v.pointer("/items/0").and_then(Value::as_array) {
            for it in arr {
                if let Some(s) = it.get(0).and_then(Value::as_str) {
                    out.push(s.to_string());
                }
            }
        }
    } else if let Some(arr) = v.get(1).and_then(Value::as_array) {
        for it in arr {
            if let Some(s) = it.as_str() {
                out.push(s.to_string());
            }
        }
    }
    out.retain(|s| s != q);
    out.truncate(6);
    out
}
