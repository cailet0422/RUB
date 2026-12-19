//! IPC between the HTML UI (chrome, popup, internal pages) and the Rust core.
//! Privileged commands come from bundled pages with a host-assigned role.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use crate::engine::WebView;

use crate::app::{App, NEWTAB, is_web};
use crate::hooks::{Src, WinKind, run};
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
    pub(crate) fn src_wv(&self, src: Src) -> Option<&WebView> {
        match src {
            Src::Ui(w) => self.win(w).map(|w| &w.ui),
            Src::Popup => self.popup.wv.as_ref(),
            Src::Tab(id) => self.tab(id).and_then(|t| t.wv.as_ref()),
            Src::ExtPopup => self.ext_popup.wv.as_ref(),
        }
    }

    pub fn respond(&self, src: Src, rid: u64, v: Value) {
        if let Some(wv) = self.src_wv(src).filter(|wv| wv.privileged()) {
            let _ = wv.evaluate_script(&format!("window.BRRR&&BRRR._resolve({rid},{v})"));
        }
    }

    /// Converted files only receive appearance preferences, and can only
    /// operate on the file bound to their own viewer URL by the Rust host.
    pub fn on_viewer_message(&mut self, src: Src, url: &url::Url, body: &str) {
        let Src::Tab(tab) = src else { return };
        if self.active() != tab || body.len() > 32 * 1024 { return }
        let Ok(m) = serde_json::from_str::<Value>(body) else { return };
        let Some(path) = util::query_param(url.query().unwrap_or(""), "path") else { return };
        let command = s(&m, "cmd");
        if matches!(command.as_str(), "open_external" | "show_in_folder" | "print" | "save_original") &&
            (!crate::docview::is_convertible(&crate::util::ext_of(&path)) ||
             !Path::new(&path).is_file() ||
             self.src_wv(src).and_then(|v| v.take_activation()) != Some(winit::event::MouseButton::Left)) {
            return;
        }
        match command.as_str() {
            "get_state" => {
                let cfg = &self.store.settings;
                let state = json!({"settings": {"language": cfg.language, "theme": cfg.theme}});
                if let Some(wv) = self.src_wv(src) {
                    wv.evaluate_script(&format!("window.BRRR?._resolve({},{state})", u(&m, "rid")));
                }
            }
            "open_external" if s(&m, "path") == path &&
                !matches!(util::ext_of(&path).as_str(), "bat" | "ps1" | "sh" | "js" | "py") => util::open_path(Path::new(&path)),
            "save_original" if util::ext_of(&path) == "pdf" => self.save_page(),
            "show_in_folder" if s(&m, "path") == path => util::show_in_folder(Path::new(&path)),
            "print" => self.print_tab(),
            _ => {}
        }
    }

    /// Never pass web content on to dispatch(), even when the payload has a
    /// cmd or rid. Check the current origin and native input independently.
    pub fn on_content_message(&mut self, tab: u64, url: &url::Url, body: &str) {
        use winit::event::MouseButton;
        if !is_web(url.as_str()) || body.len() > 160 * 1024 { return }
        let Some(t) = self.tab(tab).filter(|t| t.url == url.as_str()) else { return };
        let Some(wv) = &t.wv else { return };
        let Ok(m) = serde_json::from_str::<Value>(body) else { return };
        let tab_active = tab == self.active();
        match s(&m, "type").as_str() {
            "tr_req" | "tr_state" if !t.tr_token.is_empty() && s(&m, "token") == t.tr_token => {
                if s(&m, "type") == "tr_state" {
                    self.on_translate_state(tab, &s(&m, "state"), &s(&m, "error"));
                    return;
                }
                let id = u(&m, "reqId");
                let texts: Vec<String> = m.get("texts").and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(|i| i.as_str().map(String::from)).collect())
                    .unwrap_or_default();
                if id > 0 && !texts.is_empty() && texts.len() <= 50 {
                    self.on_translate_request(tab, id, texts, Some(t.tr_engine.clone()), Some(t.tr_target.clone()));
                }
            }
            "cosmetic" if self.store.settings.ad_blocking && !self.is_site_adblock_allowed(url.as_str()) => {
                if let (Ok(classes), Ok(ids)) = (serde_json::from_value(m["classes"].clone()), serde_json::from_value(m["ids"].clone())) {
                    crate::adblock::apply_generic_css(wv, url.as_str(), classes, ids);
                }
            }
            "password" if tab_active && crate::passwords::SUPPORTED && !self.env.private && url.scheme() == "https" => {
                if let Some(payload) = m.get("payload").and_then(Value::as_str) {
                    self.on_pw_msg(tab, wv.document_epoch(), payload);
                }
            }
            "gesture" if tab_active && self.store.settings.mouse_gestures && wv.take_activation() == Some(MouseButton::Right) => {
                let action = s(&m, "action");
                if matches!(action.as_str(), "back" | "forward" | "reload" | "close_tab" | "new_tab" | "reopen_tab" | "prev_tab" | "next_tab") {
                    self.on_action(&action, Src::Tab(tab));
                }
            }
            "adblock_add_rule" if tab_active && self.store.settings.ad_blocking && wv.take_activation() == Some(MouseButton::Left) => {
                let selector = s(&m, "selector");
                if !selector.contains(['{', '}', ';', '@']) { self.add_custom_adblock_rule(tab, &selector); }
            }
            "store_install" if tab_active && !self.env.private && url.scheme() == "https"
                && wv.take_activation() == Some(MouseButton::Left) => {
                let store = extensions::store_kind(url.as_str());
                if !store.is_empty() { self.ext_install(store, url.as_str(), None); }
            }
            "background" | "download" if tab_active => {
                let Ok(target) = url::Url::parse(&s(&m, "url")) else { return };
                if !is_web(target.as_str()) || protocol::is_reserved(&target) || target.as_str().len() > 16384 { return }
                if s(&m, "type") == "download" && wv.take_activation() == Some(MouseButton::Left) {
                    let name = if target.origin() == url.origin() { s(&m, "name") } else { String::new() };
                    self.download_url(target.as_str(), &name);
                } else if s(&m, "type") == "background" && matches!(wv.take_activation(), Some(MouseButton::Middle | MouseButton::Left)) {
                    self.new_tab(Some(target.as_str()), false, Some(tab));
                }
            }
            _ => {}
        }
    }

    pub fn on_ipc(&mut self, src: Src, url: &str, body: &str) {
        if !protocol::is_internal(url) || !self.src_wv(src).is_some_and(WebView::privileged) { return }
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
    pub(crate) fn private_request(&self, src: Src) -> bool {
        let win = match src {
            Src::Tab(id) => self.win_of_tab(id),
            Src::Ui(id) => Some(id),
            Src::Popup => Some(self.popup_win),
            Src::ExtPopup => None,
        };
        win.and_then(|id| self.win(id)).is_none_or(|w| w.kind == crate::hooks::WinKind::Incognito)
    }

    fn dispatch(&mut self, src: Src, cmd: &str, m: &Value, reply: Option<(Src, u64)>) -> Option<Value> {
        if matches!(cmd, "update_check" | "update_download" | "update_restart") && self.private_request(src) {
            return Some(self.update_json());
        }
        let ok = Some(json!({ "ok": true }));
        if cmd.starts_with("pw_") || cmd == "get_passwords" {
            return self.pw_dispatch(src, cmd, m, reply);
        }
        match cmd {
            #[cfg(windows)]
            "profile_backup" => self.profile_backup(src, &s(m, "mode"), reply),
            #[cfg(windows)]
            "profile_backup_status" => Some(crate::backup_win::status(&self.store.dir)),
            "theme_import" => {
                self.theme_import(&s(m, "value"), reply);
                None
            }
            "accent_color" => Some(json!({ "color": crate::util::system_accent() })),
            "update_status" => Some(self.update_json()),
            "task_info" => {
                self.task_info(reply);
                None
            }
            "task_tab" => Some(self.task_tab(u(m, "id"), &s(m, "action"))),
            "task_sleep_all" => { self.task_sleep_all(reply); None }
            "engine_control" if matches!(src, Src::Popup) && self.popup.kind == "engine_control" => {
                self.engine_control(m);
                ok
            }
            "inspect_read" => { self.inspect_read(reply); None }
            "engine_info" => Some(json!({
                "servo": crate::engine::VERSION,
                "renderer": self.cw().compositor.backend(),
                "accelerated": self.env.accelerated,
                "media": crate::engine::media::diagnostics(),
            })),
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
                    if self.win(w).and_then(|win| self.tab(win.active)).is_some_and(|tab| tab.url == NEWTAB) {
                        self.focus_address(w);
                    }
                }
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
                "private": self.private_request(src),
                "settings": self.store.settings,
                "tools": { "ytdlp": self.tools.ytdlp.as_ref().map(|p| p.to_string_lossy().to_string()), "ffmpeg": self.tools.ffmpeg.as_ref().map(|p| p.to_string_lossy().to_string()) },
                "version": env!("CARGO_PKG_VERSION"),
                "dataDir": self.store.dir.to_string_lossy(),
                "downloadDir": self.store.settings.download_dir().to_string_lossy(),
                "captureDir": self.store.settings.capture_dir().to_string_lossy(),
                "webview": crate::engine::VERSION,
                "engine": "Servo",
                "renderer": self.cw().compositor.backend(),
                "os": std::env::consts::OS,
                "portable": crate::util::is_portable(),
                "passwords": crate::passwords::SUPPORTED,
                "extensions": !self.env.private,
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
            "search_tab_pick" => {
                if src == Src::Popup && self.popup.kind == "search_tabs" {
                    self.choose_search_tab(u(m, "id"));
                }
                ok
            }
            "tab_drag_start" => {
                if let Src::Ui(win) = src {
                    self.begin_tab_drag(win, u(m, "id"), u(m, "sequence"), f(m, "x"), f(m, "y"));
                }
                ok
            }
            "tab_drag_end" => {
                if let Src::Ui(win) = src {
                    self.finish_tab_drag(win, u(m, "sequence"), f(m, "x"), f(m, "y"), u(m, "index") as usize);
                }
                ok
            }
            "mute_tab" => {
                self.toggle_mute(u(m, "id"));
                ok
            }
            "tab_menu" => {
                let id = u(m, "id");
                let (x, y) = (f(m, "x"), f(m, "y"));
                let win_id = self.win_of_tab(id).unwrap_or(self.cur_id());
                let (count, kind, idx, has_left, has_right, has_others, active_id) = self
                    .win(win_id)
                    .map(|w| {
                        let i = w.tabs.iter().position(|t| t.id == id).unwrap_or(0);
                        let left = w.tabs[..i].iter().any(|t| !t.pinned);
                        let right = w.tabs.get(i + 1..).is_some_and(|s| s.iter().any(|t| !t.pinned));
                        let others = w.tabs.iter().any(|t| t.id != id && !t.pinned);
                        (w.tabs.len(), w.kind, i, left, right, others, w.active)
                    })
                    .unwrap_or((1, crate::hooks::WinKind::Normal, 0, false, false, false, 0));
                let _ = idx;
                let other_wins: Vec<Value> = self
                    .wins
                    .iter()
                    .filter(|w| w.id != win_id && w.kind == kind)
                    .map(|w| {
                        let active_title = w
                            .tabs
                            .iter()
                            .find(|t| t.id == w.active)
                            .map(|t| if t.title.is_empty() { protocol::to_display(&t.url) } else { t.title.clone() })
                            .unwrap_or_default();
                        json!({ "id": w.id, "title": active_title, "count": w.tabs.len() })
                    })
                    .collect();
                let t = self.tab(id).map(|t| {
                    json!({
                        "id": t.id,
                        "muted": t.muted,
                        "audio": t.audio,
                        "pinned": t.pinned,
                        "canSleep": id != active_id && t.wv.is_some() && kind != crate::hooks::WinKind::Incognito,
                        "count": count,
                        "hasLeft": has_left,
                        "hasRight": has_right,
                        "hasOthers": has_others,
                        "wins": self.wins.len(),
                        "otherWins": other_wins,
                        "closed": kind != crate::hooks::WinKind::Incognito && !self.closed.is_empty()
                    })
                });
                if let Some(d) = t {
                    self.open_popup("tab_menu", d, [x, y, x, y], "left", false);
                }
                ok
            }
            "tabbar_menu" => {
                let (x, y) = (f(m, "x"), f(m, "y"));
                let closed = self.cw().kind != crate::hooks::WinKind::Incognito && !self.closed.is_empty();
                self.open_popup("tabbar_menu", json!({ "closed": closed }), [x, y, x, y], "left", false);
                ok
            }
            "addr_menu" => {
                let (x, y) = (f(m, "x"), f(m, "y"));
                let value = s(m, "value");
                let sel = s(m, "sel");
                let clip_raw = arboard::Clipboard::new().and_then(|mut c| c.get_text()).unwrap_or_default();
                let clip_trim = clip_raw.replace(['\r', '\n'], " ").trim().to_string();
                let has_clip = !clip_trim.is_empty();
                let clip_is_url = has_clip && self.resolve_input(&clip_trim) != self.store.settings.search_url(&clip_trim);
                self.open_popup(
                    "addr_menu",
                    json!({
                        "value": value,
                        "sel": sel,
                        "hasSel": !sel.is_empty(),
                        "hasValue": !value.is_empty(),
                        "hasClip": has_clip,
                        "clipIsUrl": clip_is_url,
                    }),
                    [x, y, x, y],
                    "left",
                    false,
                );
                ok
            }
            "addr_action" => {
                let action = s(m, "action");
                let sel = s(m, "sel");
                let value = s(m, "value");
                self.hide_popup();
                match action.as_str() {
                    "cut" => {
                        if !sel.is_empty() {
                            if let Ok(mut c) = arboard::Clipboard::new() {
                                let _ = c.set_text(sel);
                            }
                            let _ = self.cw().ui.focus();
                            self.ui_send("addr_edit", json!({ "action": "cut" }));
                        }
                    }
                    "copy" => {
                        let txt = if !sel.is_empty() { sel } else { value };
                        if !txt.is_empty() {
                            if let Ok(mut c) = arboard::Clipboard::new() {
                                let _ = c.set_text(txt);
                            }
                        }
                        let _ = self.cw().ui.focus();
                        self.ui_send("addr_edit", json!({ "action": "focus" }));
                    }
                    "paste" => {
                        let clip = arboard::Clipboard::new().and_then(|mut c| c.get_text()).unwrap_or_default();
                        let txt = clip.replace(['\r', '\n'], "");
                        let _ = self.cw().ui.focus();
                        self.ui_send("addr_edit", json!({ "action": "paste", "text": txt }));
                    }
                    "paste_go" => {
                        let clip = arboard::Clipboard::new().and_then(|mut c| c.get_text()).unwrap_or_default();
                        let txt = clip.replace(['\r', '\n'], " ").trim().to_string();
                        if !txt.is_empty() {
                            let a = self.active();
                            let r = self.resolve_input(&txt);
                            self.navigate(a, &r);
                            self.ui_send("omni_done", json!({}));
                            if let Some(wv) = self.active_wv() {
                                let _ = wv.focus();
                            }
                        }
                    }
                    "delete" => {
                        let _ = self.cw().ui.focus();
                        self.ui_send("addr_edit", json!({ "action": "delete" }));
                    }
                    "select_all" => {
                        let _ = self.cw().ui.focus();
                        self.ui_send("addr_edit", json!({ "action": "select_all" }));
                    }
                    _ => {}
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
                    "pin" => self.toggle_pin_tab(id),
                    "mute" => self.toggle_mute(id),
                    "sleep" => {
                        self.discard_tab(id);
                    }
                    "copy_url" => {
                        if let Some(url) = self.tab(id).map(|t| protocol::to_display(&t.url)) {
                            if !url.is_empty() {
                                if let Ok(mut c) = arboard::Clipboard::new() {
                                    let _ = c.set_text(url);
                                }
                                self.toast("info", json!({ "text": "copied" }));
                            }
                        }
                    }
                    "close" => self.close_tab(id),
                    "move_new_window" if self.kind_of_tab(id) != WinKind::WebApp => self.detach_tab(id, None),
                    "move_to_window" => {
                        let target = u(m, "target");
                        if self.move_tab_to_window(id, target, usize::MAX) {
                            self.cw().window.focus_window();
                        }
                    }
                    "close_others" => {
                        let w = self.win_of_tab(id).unwrap_or(self.cur_id());
                        let ids: Vec<u64> = self.win(w).map(|w| w.tabs.iter().filter(|t| t.id != id && !t.pinned).map(|t| t.id).collect()).unwrap_or_default();
                        self.activate(id);
                        for x in ids {
                            self.close_tab(x);
                        }
                    }
                    "close_left" => {
                        let w = self.win_of_tab(id).unwrap_or(self.cur_id());
                        let ids: Vec<u64> = self
                            .win(w)
                            .and_then(|w| {
                                let i = w.tabs.iter().position(|t| t.id == id)?;
                                Some(w.tabs[..i].iter().filter(|t| !t.pinned).map(|t| t.id).collect())
                            })
                            .unwrap_or_default();
                        for x in ids {
                            self.close_tab(x);
                        }
                    }
                    "close_right" => {
                        let w = self.win_of_tab(id).unwrap_or(self.cur_id());
                        let ids: Vec<u64> = self
                            .win(w)
                            .and_then(|w| {
                                let i = w.tabs.iter().position(|t| t.id == id)?;
                                Some(w.tabs[i + 1..].iter().filter(|t| !t.pinned).map(|t| t.id).collect())
                            })
                            .unwrap_or_default();
                        for x in ids {
                            self.close_tab(x);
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
                if cmd == "home" && b(m, "newtab") {
                    let h = self.store.settings.home_url.clone();
                    self.new_tab(Some(&h), !b(m, "background"), Some(self.active()));
                    return ok;
                }
                if cmd == "reload" && b(m, "duplicate") {
                    let a = self.active();
                    self.duplicate_tab(a);
                    return ok;
                }
                let a: &'static str = match cmd {
                    "back" => "back",
                    "forward" => "forward",
                    "reload" if b(m, "hard") => "hard_reload",
                    "reload" => "reload",
                    "stop" => "stop",
                    _ => "home",
                };
                self.on_action(a, src);
                ok
            }
            "nav_history" => {
                let dir = s(m, "dir");
                let rect = rect4(m);
                let Some(wv) = self.active_wv() else { return ok };
                let proxy = self.proxy.clone();
                crate::hooks::get_nav_history(wv, &proxy, move |app, res| {
                    let Ok(text) = res else { return };
                    let Ok(v) = serde_json::from_str::<Value>(&text) else { return };
                    let cur = v.get("currentIndex").and_then(Value::as_i64).unwrap_or(0);
                    let Some(entries) = v.get("entries").and_then(Value::as_array) else { return };
                    let mut items = vec![];
                    if dir == "fwd" {
                        for (i, e) in entries.iter().enumerate() {
                            if (i as i64) > cur {
                                items.push(json!({
                                    "id": e.get("id").and_then(Value::as_i64).unwrap_or(0),
                                    "title": e.get("title").and_then(Value::as_str).unwrap_or(""),
                                    "url": protocol::to_display(e.get("url").and_then(Value::as_str).unwrap_or("")),
                                }));
                            }
                        }
                    } else {
                        for (i, e) in entries.iter().enumerate().rev() {
                            if (i as i64) < cur {
                                items.push(json!({
                                    "id": e.get("id").and_then(Value::as_i64).unwrap_or(0),
                                    "title": e.get("title").and_then(Value::as_str).unwrap_or(""),
                                    "url": protocol::to_display(e.get("url").and_then(Value::as_str).unwrap_or("")),
                                }));
                            }
                        }
                    }
                    items.truncate(18);
                    if !items.is_empty() {
                        app.open_popup("nav_history", json!({ "items": items }), rect, "left", false);
                    }
                });
                ok
            }
            "nav_history_go" => {
                self.hide_popup();
                let entry_id = m.get("id").and_then(Value::as_i64).unwrap_or(0);
                if entry_id != 0 {
                    if let Some(wv) = self.active_wv() {
                        crate::hooks::nav_to_history_entry(wv, entry_id, &self.proxy);
                    }
                }
                ok
            }
            "find_query" => {
                self.find_query_update(s(m, "query"), b(m, "caseSensitive"));
                ok
            }
            "find_next" => {
                self.find_step(true);
                ok
            }
            "find_prev" => {
                self.find_step(false);
                ok
            }
            "find_close" => {
                self.hide_popup();
                ok
            }
            "adblock_lists_update" | "adblock_lists_rollback" if matches!(src, Src::Popup) && self.popup.kind == "site_info" => {
                if cmd == "adblock_lists_update" {
                    self.filter_updates.update();
                } else {
                    self.filter_updates.rollback();
                }
                self.push_filter_status();
                ok
            }
            "site_adblock_toggle" => {
                self.hide_popup();
                self.toggle_site_adblock(&s(m, "host"));
                ok
            }
            "site_adblock_pick" => {
                self.hide_popup();
                self.start_adblock_picker();
                ok
            }
            "site_adblock_clear_rules" => {
                let host = s(m, "host");
                self.hide_popup();
                self.clear_site_adblock_rules(&host);
                ok
            }
            "translate_run" => {
                let tab = {
                    let t = u(m, "tab");
                    if t == 0 { self.active() } else { t }
                };
                let eng = s(m, "engine");
                let tgt = s(m, "target");
                self.start_tab_translate(
                    tab,
                    if eng.is_empty() { None } else { Some(eng) },
                    if tgt.is_empty() { None } else { Some(tgt) },
                );
                ok
            }
            "translate_restore" => {
                let tab = {
                    let t = u(m, "tab");
                    if t == 0 { self.active() } else { t }
                };
                self.restore_tab_translate(tab);
                ok
            }
            "translate_always_toggle" => {
                let host = s(m, "host");
                self.toggle_site_always_translate(&host);
                ok
            }
            "clear_browsing_data" => {
                self.hide_popup();
                if b(m, "history") {
                    self.store.history.entries.clear();
                    self.store.save_history();
                    self.jump_dirty = true;
                }
                if b(m, "closed") {
                    self.closed.clear();
                    self.store.save_closed(&self.closed);
                    self.jump_dirty = true;
                }
                if b(m, "cookies") {
                    crate::hooks::clear_browsing_data();
                }
                if b(m, "zoom") {
                    self.store.site_zoom.clear();
                    self.store.save_site_zoom();
                }
                self.toast("info", json!({ "text": "cleared" }));
                ok
            }
            "action" => {
                let name = s(m, "name");
                let keep = name.starts_with("zoom_") || name == "find";
                if !keep {
                    self.hide_popup();
                }
                let leaked: &'static str = match name.as_str() {
                    "new_tab" => "new_tab",
                    "reopen_tab" => "reopen_tab",
                    "search_tabs" => "search_tabs",
                    "bookmarks" => "bookmarks",
                    "bookmark_page" => "bookmark_page",
                    "bookmark_all_tabs" => "bookmark_all_tabs",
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
                    "find" => "find",
                    "find_next" => "find_next",
                    "find_prev" => "find_prev",
                    "translate_page" if matches!(src, Src::Ui(_) | Src::Popup) => "translate_page",
                    "view_source" => "view_source",
                    "save_page" => "save_page",
                    "open_clear_data" => "open_clear_data",
                    "hard_reload" => "hard_reload",
                    "mute" => "mute",
                    "duplicate" => "duplicate",
                    "zoom_in" => "zoom_in",
                    "zoom_out" => "zoom_out",
                    "zoom_reset" => "zoom_reset",
                    "toggle_dark" => "toggle_dark",
                    "toggle_bm_bar" => "toggle_bm_bar",
                    "toggle_site_adblock" => "toggle_site_adblock",
                    #[cfg(windows)]
                    "install_web_app" => "install_web_app",
                    #[cfg(windows)]
                    "open_web_app" => "open_web_app",
                    "web_app_open_in_browser" => "web_app_open_in_browser",
                    #[cfg(windows)]
                    "remove_web_app" => "remove_web_app",
                    "clear_data" => "clear_data",
                    "quit" => "quit",
                    "focus_address" => "focus_address",
                    "open_menu" => "open_menu",
                    "home" => "home",
                    "new_window" => "new_window",
                    "new_incognito" => "new_incognito",
                    "new_mobile" => "new_mobile",
                    "close_window" => "close_window",
                    "move_tab_left" => "move_tab_left",
                    "move_tab_right" => "move_tab_right",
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
                self.ui_send("omni_sel", json!({ "value": s(m, "value"), "tabId": u(m, "tabId") }));
                ok
            }
            "omni_pick" => {
                self.hide_popup();
                let tab_id = u(m, "tabId");
                if tab_id > 0 {
                    self.ui_send("omni_done", json!(""));
                    self.choose_search_tab(tab_id);
                    return ok;
                }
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
                        // Refresh the memory total shown at the top of the menu.
                        self.task_info(None);
                        self.menu_data()
                    }
                    "site_info" => self.site_info_data(),
                    "translate" => self.translate_popup_data(),
                    "media" => self.media_popup_data(),
                    "downloads" => self.dl_summary(),
                    "extensions" => self.ext_popup_data(),
                    "star" => self.star_data(u(m, "id")),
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
            "popup_owner_click" => {
                if let Src::Ui(win) = src {
                    self.popup_owner_click(win);
                }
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
                let q = s(m, "quality");
                self.ytdlp_download(if t == 0 { self.active() } else { t }, if q.is_empty() { None } else { Some(q) });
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
                let win_mode = s(m, "window");
                self.hide_popup();
                if !url.is_empty() {
                    if win_mode == "new" {
                        self.request_window(crate::hooks::WinKind::Normal, vec![url]);
                    } else if win_mode == "incognito" {
                        self.request_window(crate::hooks::WinKind::Incognito, vec![url]);
                    } else if b(m, "newtab") {
                        self.new_tab(Some(&url), !b(m, "background"), Some(self.active()));
                    } else {
                        let a = self.active();
                        let r = self.resolve_input(&url);
                        self.navigate(a, &r);
                    }
                }
                ok
            }
            "bm_bar_menu" => {
                let id = u(m, "id");
                let (x, y) = (f(m, "x"), f(m, "y"));
                let node = if id > 0 { self.store.bookmarks.get(id).cloned() } else { None };
                let has_page = self.tab(self.active()).is_some_and(|t| !t.url.starts_with(NEWTAB) && !t.url.is_empty());
                self.open_popup("bm_menu", json!({ "node": node, "hasPage": has_page }), [x, y, x, y], "left", false);
                ok
            }
            "bm_export" => {
                let picked = rfd::FileDialog::new()
                    .set_file_name("RUB-bookmarks.html")
                    .add_filter("HTML", &["html", "htm"])
                    .save_file();
                match picked {
                    Some(path) => {
                        let html = crate::bookmark_html::export(&self.store.bookmarks.bar, &self.store.bookmarks.other);
                        let saved = std::fs::write(&path, html.as_bytes()).is_ok();
                        Some(json!({ "ok": saved, "path": path.to_string_lossy() }))
                    }
                    None => Some(json!({ "ok": false, "error": "cancel" })),
                }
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
                let mut url = s(m, "url").trim().to_string();
                if kind == "url" {
                    if url.is_empty() {
                        return Some(json!({ "ok": false }));
                    }
                    if url.starts_with("rub://") || url.starts_with("brrr://") {
                        url = protocol::to_internal(&url);
                    }
                }
                let title_raw = s(m, "title");
                let title = if title_raw.trim().is_empty() && kind == "url" {
                    protocol::to_display(&url)
                } else {
                    title_raw
                };
                let id = self.store.bookmarks.add(parent, idx, kind, &title, &url);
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
            "bm_import" => Some(self.bm_import(&s(m, "browser"), &s(m, "mode"))),
            "bm_import_apply" => Some(self.bm_import_apply(&s(m, "mode"))),
            "bm_drag_start" => {
                self.ui_send_all("bm_drag", json!({ "id": u(m, "id") }));
                ok
            }
            "bm_drag_end" => {
                self.ui_send_all("bm_drag", json!({ "id": 0 }));
                ok
            }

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
            "dl_clear_history" => Some(self.dl_clear_history()),

            // ---------------------------------------------------- history
            "get_history" => Some(self.history_json(&s(m, "q"))),
            "get_recent_closed" => {
                let items: Vec<Value> = self
                    .closed
                    .iter()
                    .rev()
                    .enumerate()
                    .take(12)
                    .map(|(idx, item)| match item {
                        crate::store::ClosedItem::Tab { tab, .. } => json!({
                            "idx": idx,
                            "kind": "tab",
                            "title": if tab.title.is_empty() { protocol::to_display(&tab.url) } else { tab.title.clone() },
                            "url": protocol::to_display(&tab.url),
                            "count": 1
                        }),
                        crate::store::ClosedItem::Window { window, .. } => {
                            let active = window.tabs.get(window.active).or_else(|| window.tabs.first());
                            let title = active.map(|t| if t.title.is_empty() { protocol::to_display(&t.url) } else { t.title.clone() }).unwrap_or_default();
                            let url = active.map(|t| protocol::to_display(&t.url)).unwrap_or_default();
                            json!({
                                "idx": idx,
                                "kind": "window",
                                "title": title,
                                "url": url,
                                "count": window.tabs.len()
                            })
                        }
                    })
                    .collect();
                Some(json!(items))
            }
            "reopen_closed_item" => {
                self.reopen_closed_at(u(m, "idx") as usize);
                ok
            }
            "history_remove" => {
                let url = s(m, "url");
                self.store.history.entries.retain(|e| e.url != url);
                self.store.history_dirty = true;
                ok
            }
            "history_clear" => {
                self.clear_history();
                ok
            }
            "clear_data" => {
                self.on_action("clear_data", src);
                ok
            }

            // ---------------------------------------------------- extensions
            "get_extensions" if self.env.private => Some(json!([])),
            cmd if self.env.private && cmd.starts_with("ext_") => Some(json!({"ok": false, "error": "private"})),
            "get_extensions" => {
                self.refresh_extensions(reply);
                None
            }
            "ext_review" if matches!(src, Src::Popup) => {
                self.answer_extension_review(m);
                ok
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
                self.hide_popup();
                self.open_extension_options(&s(m, "id"));
                ok
            }

            // ---------------------------------------------------- files & settings
            "set_settings" => {
                let mut patch = m.get("patch").cloned().unwrap_or(json!({}));
                if self.private_request(src) && let Some(obj) = patch.as_object_mut() {
                    obj.remove("update_channel");
                    obj.remove("auto_update");
                }
                self.apply_settings(patch);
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
            "open_system_proxy" => {
                #[cfg(windows)]
                util::open_path(Path::new("ms-settings:network-proxy"));
                ok
            }
            "proxy_test" => {
                let mode = s(m, "mode");
                let host = s(m, "host");
                let port = s(m, "port");
                let pac = s(m, "pac");
                let p = self.proxy.clone();
                std::thread::spawn(move || {
                    let started = std::time::Instant::now();
                    let res = if mode == "pac" {
                        if !cfg!(windows) {
                            Err("이 플랫폼은 PAC를 지원하지 않습니다.".to_string())
                        } else if let Some(u) = crate::network_policy::validated_pac(&pac) {
                            let agent = ureq::Agent::new_with_config(
                                ureq::config::Config::builder()
                                    .max_redirects(0)
                                    .timeout_global(Some(std::time::Duration::from_secs(4)))
                                    .build(),
                            );
                            match agent.get(&u).call() {
                                Ok(r) if r.status().is_success() => Ok(format!("HTTP {}", r.status().as_u16())),
                                Ok(r) => Err(format!("HTTP {}", r.status().as_u16())),
                                Err(e) => Err(e.to_string()),
                            }
                        } else {
                            Err("인증 정보가 없는 HTTP 또는 HTTPS PAC 주소를 입력하세요.".to_string())
                        }
                    } else {
                        let h = host.trim();
                        let port_num: Result<u16, _> = port.trim().parse();
                        match (h.is_empty(), port_num) {
                            (true, _) => Err("서버 주소를 입력하세요".to_string()),
                            (_, Ok(0)) | (_, Err(_)) => Err("유효한 포트(1~65535)를 입력하세요".to_string()),
                            (false, Ok(pn)) => {
                                use std::net::{TcpStream, ToSocketAddrs};
                                match (h, pn).to_socket_addrs().and_then(|mut it| {
                                    let addr = it.next().ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "주소를 해석할 수 없습니다"))?;
                                    TcpStream::connect_timeout(&addr, std::time::Duration::from_secs(3))
                                }) {
                                    Ok(_) => Ok(format!("{h}:{pn}")),
                                    Err(e) => Err(e.to_string()),
                                }
                            }
                        }
                    };
                    let ms = started.elapsed().as_millis() as u64;
                    let payload = match res {
                        Ok(detail) => json!({ "ok": true, "ms": ms, "detail": detail }),
                        Err(error) => json!({ "ok": false, "ms": ms, "error": error }),
                    };
                    if let Some((rsrc, rid)) = reply {
                        run(&p, move |app| app.respond(rsrc, rid, payload));
                    }
                });
                None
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

    fn site_info_data(&self) -> Value {
        let lists = self.filter_updates.status();
        let Some(t) = self.tab(self.active()) else { return json!({}) };
        let web = is_web(&t.url);
        let host = crate::app::zoom_site(&t.url).unwrap_or_default();
        json!({
            "url": protocol::to_display(&t.url),
            "raw": t.url,
            "host": host,
            "web": web,
            "secure": t.url.starts_with("https://"),
            "internal": protocol::is_internal(&t.url),
            "file": t.url.starts_with("file:"),
            "zoom": t.zoom,
            "muted": t.muted,
            "audio": t.audio,
            "adBlocking": self.store.settings.ad_blocking,
            "siteAllowed": self.is_site_adblock_allowed(&t.url),
            "adsBlocked": t.ads_blocked,
            "filterLists": lists,
            "customRules": self.custom_adblock_rule_count(&t.url),
            "os": std::env::consts::OS,
        })
    }

    fn star_data(&mut self, edit_id: u64) -> Value {
        if edit_id > 0 {
            let Some(n) = self.store.bookmarks.get(edit_id).cloned() else { return json!({ "none": true }) };
            return json!({
                "id": n.id,
                "title": n.title,
                "url": n.url,
                "isFolder": n.kind == "folder",
                "parent": self.store.bookmarks.parent_of(n.id),
                "folders": self.folder_list(),
                "created": false,
            });
        }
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
            "isFolder": false,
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

    fn commit_imported_bookmarks(&mut self, imported: crate::store::ImportedBookmarks, replace: bool) -> Value {
        let count = imported.count;
        if count == 0 {
            return json!({ "ok": false, "count": 0 });
        }
        let mut bookmarks = self.store.bookmarks.clone();
        bookmarks.apply_import(imported, replace);
        if self.store.commit_bookmark_import(bookmarks).is_err() {
            return json!({ "ok": false, "error": "save" });
        }
        if !self.store.settings.show_bookmark_bar {
            self.apply_settings(json!({ "show_bookmark_bar": true }));
        }
        self.push_bookmarks();
        json!({ "ok": true, "count": count, "mode": if replace { "replace" } else { "append" } })
    }

    fn bm_import(&mut self, browser: &str, mode: &str) -> Value {
        let local = dirs::data_local_dir().unwrap_or_default();
        let path = match browser {
            "whale" => local.join("Naver\\Naver Whale\\User Data\\Default\\Bookmarks"),
            "chrome" => local.join("Google\\Chrome\\User Data\\Default\\Bookmarks"),
            "edge" => local.join("Microsoft\\Edge\\User Data\\Default\\Bookmarks"),
            _ => {
                if std::env::var_os("RUB_DATA_DIR").is_some() {
                    if let Some(test_file) = std::env::var_os("RUB_TEST_IMPORT_FILE") {
                        std::path::PathBuf::from(test_file)
                    } else {
                        match rfd::FileDialog::new()
                            .add_filter("HTML / JSON", &["html", "htm", "json"])
                            .add_filter("All files", &["*"])
                            .pick_file()
                        {
                            Some(p) => p,
                            None => return json!({ "ok": false, "error": "cancel" }),
                        }
                    }
                } else {
                    match rfd::FileDialog::new()
                        .add_filter("HTML / JSON", &["html", "htm", "json"])
                        .add_filter("All files", &["*"])
                        .pick_file()
                    {
                        Some(p) => p,
                        None => return json!({ "ok": false, "error": "cancel" }),
                    }
                }
            }
        };
        let Ok(text) = std::fs::read_to_string(&path) else { return json!({ "ok": false, "error": "notfound" }) };
        let imported = if let Ok(v) = serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')) {
            crate::store::Bookmarks::parse_chromium(&v)
        } else if let Some(parsed) = crate::bookmark_html::parse_split(&text) {
            parsed
        } else {
            return json!({ "ok": false, "error": "format" });
        };
        if imported.count == 0 {
            return json!({ "ok": false, "count": 0 });
        }
        let m = if mode.is_empty() { "auto" } else { mode };
        if m == "auto" && self.store.bookmarks.has_any() {
            let count = imported.count;
            let existing_bar = self.store.bookmarks.bar.children.len();
            let existing_total = self.store.bookmarks.all_urls().len().max(existing_bar);
            self.pending_bm_import = Some(imported);
            return json!({
                "ok": false,
                "confirm": true,
                "count": count,
                "existingBar": existing_bar,
                "existingTotal": existing_total
            });
        }
        self.pending_bm_import = None;
        self.commit_imported_bookmarks(imported, m == "replace")
    }

    fn bm_import_apply(&mut self, mode: &str) -> Value {
        let Some(imported) = self.pending_bm_import.take() else {
            return json!({ "ok": false, "error": "cancel" });
        };
        match mode {
            "replace" => self.commit_imported_bookmarks(imported, true),
            "append" => self.commit_imported_bookmarks(imported, false),
            _ => json!({ "ok": false, "error": "cancel" }),
        }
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
        let mut cands: Vec<(i64, String, String, &'static str, u64)> = vec![];
        let private = self.cw().kind == crate::hooks::WinKind::Incognito;
        let active_id = self.active();
        for w in self.wins.iter().filter(|w| (w.kind == crate::hooks::WinKind::Incognito) == private) {
            for tab in &w.tabs {
                if tab.id == active_id || tab.url.starts_with(NEWTAB) || tab.url.is_empty() {
                    continue;
                }
                let su = strip(&tab.url);
                if su.contains(&lower) || tab.title.to_lowercase().contains(&lower) {
                    let score = 900 + if su.starts_with(&lower) { 1000 } else { 0 };
                    cands.push((score, protocol::to_display(&tab.url), tab.title.clone(), "tab", tab.id));
                }
            }
        }
        for bm in self.store.bookmarks.all_urls() {
            let su = strip(&bm.url);
            if su.contains(&lower) || bm.title.to_lowercase().contains(&lower) {
                let score = 500 + if su.starts_with(&lower) { 1000 } else { 0 };
                cands.push((score, bm.url.clone(), bm.title.clone(), "bookmark", 0));
            }
        }
        let now = util::now_ms();
        for h in self.store.history.entries.iter().rev().take(4000) {
            let su = strip(&h.url);
            if su.contains(&lower) || h.title.to_lowercase().contains(&lower) {
                let age_h = (now.saturating_sub(h.last) / 3_600_000) as i64;
                let score = (h.visits as i64 * 20).min(400) - age_h.min(300) + if su.starts_with(&lower) { 1000 } else { 0 };
                cands.push((score, h.url.clone(), h.title.clone(), "history", 0));
            }
        }
        cands.sort_by(|a, b| b.0.cmp(&a.0));
        let mut seen = std::collections::HashSet::new();
        seen.insert(url.clone());
        for (_, u, title, kind, tab_id) in cands {
            if kind == "tab" || seen.insert(u.clone()) {
                items.push(json!({ "type": kind, "text": title, "url": u, "tabId": tab_id }));
            }
            if items.len() >= 8 {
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
