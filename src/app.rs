//! Browser core: main window, tabs, layout, actions.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tao::dpi::{LogicalPosition, LogicalSize};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoop, EventLoopWindowTarget};
use tao::platform::windows::{WindowBuilderExtWindows, WindowExtWindows};
use tao::window::{Fullscreen, ResizeDirection, Window, WindowBuilder};
use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2DownloadOperation, ICoreWebView2Environment};
use wry::{MemoryUsageLevel, Rect, WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows, WebViewExtWindows};

use crate::hooks::{self, Ctx, Proxy, Src, UserEvent, build_tab, ctx, next_tab_id};
use crate::popup::PopupWin;
use crate::protocol::{self, ORIGIN, ProtoCtx};
use crate::store::{BmNode, SessionTab, Store};
use crate::{docview, extensions, media, util};

pub const TAB_H: f64 = 40.0;
pub const TOOL_H: f64 = 44.0;
pub const BM_H: f64 = 30.0;
pub const NEWTAB: &str = "http://brrr.app/newtab";

pub struct Tab {
    pub id: u64,
    pub wv: Option<WebView>,
    pub url: String,
    pub title: String,
    pub favicon: String,
    pub loading: bool,
    pub can_back: bool,
    pub can_fwd: bool,
    pub audio: bool,
    pub muted: bool,
    pub hidden_since: Option<Instant>,
    pub suspended: bool,
    pub media: Vec<media::MediaItem>,
    pub zoom: f64,
    pub opener: Option<u64>,
}

impl Tab {
    fn new(id: u64, url: String, title: String, wv: Option<WebView>) -> Tab {
        Tab {
            id,
            wv,
            url,
            title,
            favicon: String::new(),
            loading: true,
            can_back: false,
            can_fwd: false,
            audio: false,
            muted: false,
            hidden_since: None,
            suspended: false,
            media: vec![],
            zoom: 1.0,
            opener: None,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum FsMode {
    Element(u64),
    Browser,
}

#[derive(Default, Clone)]
pub struct Tools {
    pub ytdlp: Option<PathBuf>,
    pub ffmpeg: Option<PathBuf>,
}

pub struct App {
    pub window: Window,
    pub hwnd: isize,
    pub ui: WebView,
    pub ui_ready: bool,
    pub _web_context: WebContext,
    pub popup: PopupWin,
    pub ext_popup: PopupWin,
    pub tabs: Vec<Tab>,
    pub active: u64,
    pub closed: Vec<SessionTab>,
    pub store: Store,
    pub proxy: Proxy,
    pub proto: Arc<ProtoCtx>,
    pub env: ICoreWebView2Environment,
    pub fs_mode: Option<FsMode>,
    pub dl_ops: HashMap<u64, ICoreWebView2DownloadOperation>,
    pub dl_cancel: HashMap<u64, Arc<AtomicBool>>,
    pub dl_last_push: Instant,
    pub omni_seq: u64,
    pub tick: u64,
    pub exiting: bool,
    pub ext_cache: Vec<extensions::ExtState>,
    pub tools: Tools,
    pub session_dirty: bool,
    pub maximized: bool,
    pub was_fullscreen_max: bool,
}

pub fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect {
        position: LogicalPosition::new(x, y).into(),
        size: LogicalSize::new(w.max(0.0), h.max(0.0)).into(),
    }
}

pub fn theme_code(theme: &str, window: &Window) -> u8 {
    match theme {
        "light" => 1,
        "dark" => 2,
        _ => {
            if window.theme() == tao::window::Theme::Dark { 2 } else { 1 }
        }
    }
}

impl App {
    pub fn new(event_loop: &EventLoop<UserEvent>) -> App {
        let store = Store::open();
        let data_dir = store.dir.clone();
        let proxy = event_loop.create_proxy();
        let dev_dir = std::env::var_os("BRRR_UI_DIR").map(PathBuf::from);
        let proto = Arc::new(ProtoCtx {
            data_dir: data_dir.clone(),
            dev_dir,
            capture: Mutex::new(None),
            lang: Mutex::new(store.settings.language.clone()),
        });
        let session = store.load_session();

        let (w, h) = if session.width > 400.0 && session.height > 300.0 { (session.width, session.height) } else { (1280.0, 820.0) };
        let window = WindowBuilder::new()
            .with_title("BRRR")
            .with_decorations(false)
            .with_undecorated_shadow(true)
            .with_inner_size(LogicalSize::new(w, h))
            .with_min_inner_size(LogicalSize::new(480.0, 360.0))
            .with_window_icon(Some(crate::icon::window_icon()))
            .with_visible(false)
            .build(event_loop)
            .expect("window");
        if let Some(m) = window.current_monitor() {
            let s = m.scale_factor();
            let ms = m.size().to_logical::<f64>(s);
            let mp = m.position().to_logical::<f64>(s);
            window.set_outer_position(LogicalPosition::new(mp.x + (ms.width - w).max(0.0) / 2.0, mp.y + (ms.height - h).max(0.0) / 2.0));
        }
        if session.maximized {
            window.set_maximized(true);
        }
        let hwnd = window.hwnd();
        let tcode = theme_code(&store.settings.theme, &window);

        let mut web_context = WebContext::new(Some(data_dir.join("webview")));
        let mut args = String::from("--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection");
        if store.settings.force_dark_web {
            args.push_str(" --enable-features=WebContentsForceDark");
        }
        if let Ok(port) = std::env::var("BRRR_DEBUG_PORT") {
            args.push_str(&format!(" --remote-debugging-port={port}"));
        }
        let scale = window.scale_factor();
        let size = window.inner_size().to_logical::<f64>(scale);
        let top = TAB_H + TOOL_H + if store.settings.show_bookmark_bar { BM_H } else { 0.0 };
        let p_ipc = proxy.clone();
        let proto_ui = proto.clone();
        let bg = if tcode == 2 { (31, 33, 37, 255) } else { (232, 236, 241, 255) };
        let ui = WebViewBuilder::new_with_web_context(&mut web_context)
            .with_url(format!("{ORIGIN}/chrome"))
            .with_bounds(rect(0.0, 0.0, size.width, top))
            .with_background_color(bg)
            .with_devtools(cfg!(debug_assertions))
            .with_hotkeys_zoom(false)
            .with_default_context_menus(false)
            .with_browser_accelerator_keys(false)
            .with_browser_extensions_enabled(true)
            .with_additional_browser_args(args)
            .with_profile_name("brrrui")
            .with_theme(hooks::theme_of(tcode))
            .with_asynchronous_custom_protocol("brrr".into(), move |_id, req, resp| protocol::handle(proto_ui.clone(), req, resp))
            .with_ipc_handler(move |req| {
                let url = req.uri().to_string();
                let _ = p_ipc.send_event(UserEvent::Ipc { src: Src::Ui, url, body: req.into_body() });
            })
            .build_as_child(&window)
            .expect("ui webview");
        hooks::attach_accel(&ui, Src::Ui, &proxy);
        let env = ui.environment();
        if let Some(ua) = hooks::user_agent_of(&ui) {
            let _ = util::USER_AGENT.set(ua);
        }
        let c = std::rc::Rc::new(Ctx {
            parent: hwnd,
            env: env.clone(),
            proxy: proxy.clone(),
            proto: proto.clone(),
            dark: std::cell::Cell::new(tcode),
        });
        hooks::CTX.with(|x| *x.borrow_mut() = Some(c));

        let popup = PopupWin::new(event_loop, hwnd, "popup");
        let ext_popup = PopupWin::new(event_loop, hwnd, "ext");

        let tools = Tools {
            ytdlp: if store.settings.ytdlp_path.trim().is_empty() {
                util::which("yt-dlp")
            } else {
                Some(PathBuf::from(store.settings.ytdlp_path.trim())).filter(|p| p.is_file())
            },
            ffmpeg: util::which("ffmpeg"),
        };

        let mut app = App {
            window,
            hwnd,
            ui,
            ui_ready: false,
            _web_context: web_context,
            popup,
            ext_popup,
            tabs: vec![],
            active: 0,
            closed: vec![],
            store,
            proxy: proxy.clone(),
            proto,
            env,
            fs_mode: None,
            dl_ops: HashMap::new(),
            dl_cancel: HashMap::new(),
            dl_last_push: Instant::now(),
            omni_seq: 0,
            tick: 0,
            exiting: false,
            ext_cache: vec![],
            tools,
            session_dirty: false,
            maximized: session.maximized,
            was_fullscreen_max: false,
        };

        // Initial tabs
        let args: Vec<String> = std::env::args().skip(1).filter(|a| !a.starts_with("--")).collect();
        let restore = app.store.settings.startup == "restore" && !session.tabs.is_empty();
        if restore {
            let active_idx = session.active.min(session.tabs.len() - 1);
            for (i, st) in session.tabs.iter().enumerate() {
                let id = next_tab_id();
                let mut t = Tab::new(id, st.url.clone(), st.title.clone(), None);
                t.loading = false;
                t.hidden_since = Some(Instant::now());
                app.tabs.push(t);
                if i == active_idx {
                    app.active = id;
                }
            }
            let a = app.active;
            app.active = 0;
            app.activate(a);
        }
        for a in &args {
            let p = Path::new(a);
            if p.is_file() {
                app.open_file(p);
            } else {
                app.new_tab(Some(a), true, None);
            }
        }
        if app.tabs.is_empty() {
            app.new_tab(None, true, None);
        }
        app.window.set_visible(true);
        crate::popup::install_foreground_hook(&proxy);

        let p = proxy.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_secs(1));
            if p.send_event(UserEvent::Tick).is_err() {
                break;
            }
        });
        app
    }

    // ------------------------------------------------------------ event loop

    pub fn on_event(&mut self, event: Event<UserEvent>, _target: &EventLoopWindowTarget<UserEvent>, cf: &mut ControlFlow) {
        *cf = ControlFlow::Wait;
        match event {
            Event::UserEvent(ev) => match ev {
                UserEvent::Ipc { src, url, body } => self.on_ipc(src, &url, &body),
                UserEvent::Run(f) => f(self),
                UserEvent::Accel { src, action } => self.on_action(action, src),
                UserEvent::Tick => self.on_tick(),
            },
            Event::WindowEvent { window_id, event, .. } => {
                if window_id == self.window.id() {
                    match event {
                        WindowEvent::CloseRequested => self.exiting = true,
                        WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                            self.layout();
                            self.hide_popups();
                            let m = self.window.is_maximized();
                            if m != self.maximized {
                                self.maximized = m;
                                self.ui_send("win", json!({ "maximized": m }));
                            }
                            self.session_dirty = true;
                        }
                        WindowEvent::Moved(_) => {
                            self.hide_popups();
                            self.session_dirty = true;
                        }
                        _ => {}
                    }
                } else if window_id == self.popup.win.id() || window_id == self.ext_popup.win.id() {
                    if let WindowEvent::CloseRequested = event {
                        self.hide_popups();
                    }
                }
            }
            _ => {}
        }
        if self.exiting {
            self.shutdown();
            *cf = ControlFlow::Exit;
        }
    }

    fn shutdown(&mut self) {
        self.save_session();
        self.store.save_history();
        self.store.save_downloads();
        self.popup.win.set_visible(false);
        self.ext_popup.win.set_visible(false);
        self.window.set_visible(false);
    }

    pub fn save_session(&mut self) {
        let tabs: Vec<SessionTab> = self
            .tabs
            .iter()
            .filter(|t| !t.url.is_empty() && !t.url.starts_with("about:"))
            .map(|t| SessionTab { url: t.url.clone(), title: t.title.clone() })
            .collect();
        let active = self.tabs.iter().position(|t| t.id == self.active).unwrap_or(0);
        let scale = self.window.scale_factor();
        let mut s = crate::store::Session { tabs, active, ..Default::default() };
        s.maximized = self.window.is_maximized();
        if !s.maximized && self.fs_mode.is_none() {
            let sz = self.window.inner_size().to_logical::<f64>(scale);
            s.width = sz.width;
            s.height = sz.height;
        } else {
            let old = self.store.load_session();
            s.width = old.width;
            s.height = old.height;
        }
        self.store.save_session(&s);
        self.session_dirty = false;
    }

    fn on_tick(&mut self) {
        self.tick += 1;
        if self.tick % 30 == 0 {
            self.sleep_tabs();
            self.store.flush();
            if self.session_dirty {
                self.save_session();
            }
        }
    }

    fn sleep_tabs(&mut self) {
        let sleep = self.store.settings.tab_sleep_minutes as u64 * 60;
        let discard = self.store.settings.tab_discard_minutes as u64 * 60;
        let mut changed = vec![];
        for t in self.tabs.iter_mut() {
            if t.id == self.active || t.audio {
                continue;
            }
            let Some(since) = t.hidden_since else { continue };
            let el = since.elapsed().as_secs();
            if discard > 0 && el > discard && t.wv.is_some() {
                t.wv = None;
                t.suspended = true;
                changed.push(t.id);
            } else if sleep > 0 && el > sleep && !t.suspended {
                if let Some(wv) = &t.wv {
                    hooks::try_suspend(wv);
                    t.suspended = true;
                    changed.push(t.id);
                }
            }
        }
        for id in changed {
            self.push_tab(id);
        }
    }

    // ------------------------------------------------------------ layout

    pub fn top_h(&self) -> f64 {
        if self.fs_mode.is_some() {
            return 0.0;
        }
        TAB_H + TOOL_H + if self.store.settings.show_bookmark_bar { BM_H } else { 0.0 }
    }

    pub fn size(&self) -> (f64, f64) {
        let s = self.window.inner_size().to_logical::<f64>(self.window.scale_factor());
        (s.width, s.height)
    }

    pub fn content_rect(&self) -> Rect {
        let (w, h) = self.size();
        let top = self.top_h();
        rect(0.0, top, w, h - top)
    }

    pub fn content_box(&self) -> [f64; 4] {
        let (w, h) = self.size();
        [0.0, self.top_h(), w, h]
    }

    pub fn layout(&mut self) {
        let (w, _) = self.size();
        let top = self.top_h();
        let _ = self.ui.set_bounds(rect(0.0, 0.0, w, top));
        let r = self.content_rect();
        if let Some(wv) = self.tab(self.active).and_then(|t| t.wv.as_ref()) {
            let _ = wv.set_bounds(r);
        }
    }

    // ------------------------------------------------------------ UI messaging

    pub fn ui_send(&self, ty: &str, data: Value) {
        if !self.ui_ready {
            return;
        }
        let msg = json!({ "type": ty, "data": data });
        let _ = self.ui.evaluate_script(&format!("window.BRRR&&BRRR._recv({msg})"));
    }

    /// Broadcast to all internal pages (settings, downloads, ...).
    pub fn pages_send(&self, ty: &str, data: Value) {
        let msg = json!({ "type": ty, "data": data });
        let js = format!("window.BRRR&&BRRR._recv({msg})");
        for t in &self.tabs {
            if protocol::is_internal(&t.url) {
                if let Some(wv) = &t.wv {
                    let _ = wv.evaluate_script(&js);
                }
            }
        }
    }

    pub fn tab(&self, id: u64) -> Option<&Tab> {
        self.tabs.iter().find(|t| t.id == id)
    }
    pub fn tab_mut(&mut self, id: u64) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }
    pub fn active_wv(&self) -> Option<&WebView> {
        self.tab(self.active).and_then(|t| t.wv.as_ref())
    }

    pub fn tab_json(&self, t: &Tab) -> Value {
        let internal = protocol::is_internal(&t.url);
        let title = if !t.title.is_empty() {
            t.title.clone()
        } else if t.url.starts_with(NEWTAB) || t.url == format!("{ORIGIN}/") {
            String::new()
        } else {
            protocol::to_display(&t.url)
        };
        json!({
            "id": t.id,
            "title": title,
            "url": protocol::to_display(&t.url),
            "raw": t.url,
            "favicon": t.favicon,
            "loading": t.loading,
            "audio": t.audio,
            "muted": t.muted,
            "sleeping": t.suspended || t.wv.is_none(),
            "internal": internal,
            "newtab": t.url.starts_with(NEWTAB) || t.url == format!("{ORIGIN}/"),
            "media": media::visible_count(&t.media),
            "back": t.can_back,
            "fwd": t.can_fwd,
            "zoom": t.zoom,
            "bookmarked": self.store.bookmarks.find_url(&t.url).is_some(),
            "secure": t.url.starts_with("https://"),
            "store": extensions::store_kind(&t.url),
        })
    }

    pub fn push_tabs(&mut self) {
        let tabs: Vec<Value> = self.tabs.iter().map(|t| self.tab_json(t)).collect();
        self.ui_send("tabs", json!({ "tabs": tabs, "active": self.active }));
        self.session_dirty = true;
    }

    pub fn push_tab(&mut self, id: u64) {
        if let Some(t) = self.tab(id) {
            let j = self.tab_json(t);
            self.ui_send("tab", j);
        }
    }

    pub fn ui_state(&self) -> Value {
        let s = &self.store.settings;
        json!({
            "lang": s.language,
            "theme": s.theme,
            "showBookmarkBar": s.show_bookmark_bar,
            "searchEngine": s.search_engine,
            "maximized": self.window.is_maximized(),
            "bar": self.store.bookmarks.bar.children,
            "pinnedExt": self.pinned_ext_json(),
            "downloads": self.dl_summary(),
            "tools": { "ytdlp": self.tools.ytdlp.is_some(), "ffmpeg": self.tools.ffmpeg.is_some() },
        })
    }

    pub fn push_state(&mut self) {
        let st = self.ui_state();
        self.ui_send("state", st);
        self.push_tabs();
    }

    pub fn push_bookmarks(&mut self) {
        self.ui_send("bar", json!(self.store.bookmarks.bar.children));
        let tree = json!({ "bar": self.store.bookmarks.bar, "other": self.store.bookmarks.other });
        self.pages_send("bookmarks", tree);
        let ids: Vec<u64> = self.tabs.iter().map(|t| t.id).collect();
        for id in ids {
            self.push_tab(id);
        }
    }

    pub fn toast(&mut self, kind: &str, data: Value) {
        let mut d = data;
        d["kind"] = json!(kind);
        self.show_toast(d);
    }

    // ------------------------------------------------------------ tabs

    pub fn resolve_input(&self, text: &str) -> String {
        let t = text.trim();
        if t.is_empty() {
            return NEWTAB.into();
        }
        if t.starts_with("brrr://") {
            return protocol::to_internal(t);
        }
        let lower = t.to_ascii_lowercase();
        for s in ["http://", "https://", "file:", "about:", "chrome-extension://", "edge://", "view-source:", "data:", "mailto:", "javascript:"] {
            if lower.starts_with(s) {
                if s == "javascript:" {
                    return self.store.settings.search_url(t);
                }
                return t.into();
            }
        }
        let b = t.as_bytes();
        if b.len() > 2 && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/') {
            return util::file_url(Path::new(t));
        }
        if !t.contains(char::is_whitespace) {
            let host = t.split(['/', '?', '#']).next().unwrap_or("");
            let host_only = host.rsplit_once('@').map(|(_, h)| h).unwrap_or(host);
            let (h, port) = match host_only.rsplit_once(':') {
                Some((h, p)) if p.chars().all(|c| c.is_ascii_digit()) => (h, Some(p)),
                _ => (host_only, None),
            };
            let is_ip = h.split('.').count() == 4 && h.split('.').all(|p| p.parse::<u8>().is_ok());
            if h == "localhost" || is_ip {
                return format!("http://{t}");
            }
            if let Some((_, tld)) = h.rsplit_once('.') {
                let ok = tld.len() >= 2 && tld.len() <= 24 && tld.chars().all(|c| c.is_alphabetic()) && !h.starts_with('.');
                if ok || port.is_some() {
                    return format!("https://{t}");
                }
            }
        }
        self.store.settings.search_url(t)
    }

    pub fn new_tab(&mut self, url: Option<&str>, activate: bool, opener: Option<u64>) -> u64 {
        let id = next_tab_id();
        let url = url.map(|u| self.resolve_input(u)).unwrap_or_else(|| NEWTAB.to_string());
        if let Some(p) = util::path_from_file_url(&url) {
            if docview::is_convertible(&util::ext_of(&p.to_string_lossy())) {
                let vurl = viewer_url(&p);
                return self.insert_tab(id, vurl, activate, opener);
            }
        }
        self.insert_tab(id, url, activate, opener)
    }

    fn insert_tab(&mut self, id: u64, url: String, activate: bool, opener: Option<u64>) -> u64 {
        let r = self.content_rect();
        let wv = ctx().and_then(|c| build_tab(&c, id, Some(&url), r, false).ok());
        let mut t = Tab::new(id, url, String::new(), wv);
        if !activate {
            t.hidden_since = Some(Instant::now());
            if let Some(wv) = &t.wv {
                let _ = wv.set_memory_usage_level(MemoryUsageLevel::Low);
            }
        }
        let idx = self.insert_index(opener);
        t.opener = opener;
        self.tabs.insert(idx, t);
        if activate {
            self.activate(id);
        } else {
            self.push_tabs();
        }
        id
    }

    fn insert_index(&self, opener: Option<u64>) -> usize {
        let Some(o) = opener else { return self.tabs.len() };
        let Some(i) = self.tabs.iter().position(|t| t.id == o) else { return self.tabs.len() };
        // Keep tabs opened from the same tab in the order they were opened.
        let mut j = i + 1;
        while j < self.tabs.len() && self.tabs[j].opener == Some(o) {
            j += 1;
        }
        j
    }

    pub fn adopt_tab(&mut self, id: u64, opener: u64, url: String) {
        let wv = hooks::ADOPT.with(|a| a.borrow_mut().remove(&id));
        let Some(wv) = wv else { return };
        let mut t = Tab::new(id, url, String::new(), Some(wv));
        t.loading = true;
        let idx = self.insert_index(Some(opener));
        t.opener = Some(opener);
        self.tabs.insert(idx, t);
        self.activate(id);
    }

    pub fn activate(&mut self, id: u64) {
        if self.tab(id).is_none() {
            return;
        }
        let prev = self.active;
        if prev != id {
            if let Some(t) = self.tab_mut(prev) {
                t.hidden_since = Some(Instant::now());
                if let Some(wv) = &t.wv {
                    let _ = wv.set_visible(false);
                    let _ = wv.set_memory_usage_level(MemoryUsageLevel::Low);
                }
            }
        }
        self.active = id;
        let r = self.content_rect();
        let needs_build = self.tab(id).map(|t| t.wv.is_none()).unwrap_or(false);
        if needs_build {
            let url = self.tab(id).map(|t| t.url.clone()).unwrap_or_default();
            let wv = ctx().and_then(|c| build_tab(&c, id, Some(&url), r, true).ok());
            if let Some(t) = self.tab_mut(id) {
                t.wv = wv;
                t.loading = true;
            }
        }
        if let Some(t) = self.tab_mut(id) {
            t.hidden_since = None;
            t.suspended = false;
            if let Some(wv) = &t.wv {
                let _ = wv.set_bounds(r);
                hooks::resume(wv);
                let _ = wv.set_memory_usage_level(MemoryUsageLevel::Normal);
                let _ = wv.set_visible(true);
                let _ = wv.focus();
            }
        }
        self.push_tabs();
        if self.tab(id).map(|t| t.url.starts_with(NEWTAB)).unwrap_or(false) {
            // New tab page focuses its own search box.
        }
    }

    pub fn close_tab(&mut self, id: u64) {
        let Some(i) = self.tabs.iter().position(|t| t.id == id) else { return };
        let t = self.tabs.remove(i);
        if !t.url.starts_with(NEWTAB) {
            self.closed.push(SessionTab { url: t.url.clone(), title: t.title.clone() });
            if self.closed.len() > 25 {
                self.closed.remove(0);
            }
        }
        if let Some(wv) = &t.wv {
            let _ = wv.set_visible(false);
        }
        drop(t);
        if self.tabs.is_empty() {
            self.exiting = true;
            return;
        }
        if self.active == id {
            self.active = 0;
            let next = self.tabs[i.min(self.tabs.len() - 1)].id;
            self.activate(next);
        } else {
            self.push_tabs();
        }
    }

    pub fn navigate(&mut self, id: u64, url: &str) {
        let url = if let Some(p) = util::path_from_file_url(url) {
            if docview::is_convertible(&util::ext_of(&p.to_string_lossy())) { viewer_url(&p) } else { url.to_string() }
        } else {
            url.to_string()
        };
        let r = self.content_rect();
        let active = self.active == id;
        let Some(t) = self.tab_mut(id) else { return };
        t.url = url.clone();
        t.loading = true;
        match &t.wv {
            Some(wv) => {
                let _ = wv.load_url(&url);
            }
            None => {
                t.wv = ctx().and_then(|c| build_tab(&c, id, Some(&url), r, active).ok());
            }
        }
        if active {
            if let Some(wv) = self.active_wv() {
                let _ = wv.focus();
            }
        }
        self.push_tab(id);
    }

    pub fn navigate_active(&mut self, text: &str) {
        let url = self.resolve_input(text);
        let id = self.active;
        self.navigate(id, &url);
    }

    pub fn open_page(&mut self, name: &str) {
        let url = format!("{ORIGIN}/{name}");
        if let Some(id) = self.tabs.iter().find(|t| t.url == url || t.url.starts_with(&format!("{url}?")) || t.url.starts_with(&format!("{url}#"))).map(|t| t.id) {
            self.activate(id);
            return;
        }
        let cur_new = self.tab(self.active).map(|t| t.url.starts_with(NEWTAB)).unwrap_or(false);
        if cur_new {
            let id = self.active;
            self.navigate(id, &url);
        } else {
            self.new_tab(Some(&url), true, Some(self.active));
        }
    }

    pub fn open_viewer(&mut self, tab: Option<u64>, path: &Path) {
        let url = viewer_url(path);
        match tab {
            Some(id) if self.tab(id).is_some() => self.navigate(id, &url),
            _ => {
                self.new_tab(Some(&url), true, Some(self.active));
            }
        }
    }

    /// Open a local file: built-in viewer, WebView2 native, or the system app.
    pub fn open_file(&mut self, path: &Path) {
        let ext = util::ext_of(&path.to_string_lossy());
        if docview::is_convertible(&ext) {
            self.open_viewer(None, path);
        } else if docview::is_native(&ext) {
            let u = util::file_url(path);
            self.new_tab(Some(&u), true, Some(self.active));
        } else {
            util::open_path(path);
        }
    }

    pub fn reopen_tab(&mut self) {
        if let Some(t) = self.closed.pop() {
            self.new_tab(Some(&t.url), true, Some(self.active));
        }
    }

    pub fn move_tab(&mut self, id: u64, index: usize) {
        let Some(i) = self.tabs.iter().position(|t| t.id == id) else { return };
        let t = self.tabs.remove(i);
        let idx = index.min(self.tabs.len());
        self.tabs.insert(idx, t);
        self.push_tabs();
    }

    pub fn cycle_tab(&mut self, delta: i64) {
        let n = self.tabs.len() as i64;
        if n == 0 {
            return;
        }
        let i = self.tabs.iter().position(|t| t.id == self.active).unwrap_or(0) as i64;
        let j = ((i + delta) % n + n) % n;
        let id = self.tabs[j as usize].id;
        self.activate(id);
    }

    pub fn duplicate_tab(&mut self, id: u64) {
        if let Some(u) = self.tab(id).map(|t| t.url.clone()) {
            self.new_tab(Some(&u), true, Some(id));
        }
    }

    pub fn toggle_mute(&mut self, id: u64) {
        if let Some(t) = self.tab_mut(id) {
            t.muted = !t.muted;
            if let Some(wv) = &t.wv {
                hooks::set_muted(wv, t.muted);
            }
        }
        self.push_tab(id);
    }

    // ------------------------------------------------------------ webview events

    pub fn on_tab_title(&mut self, id: u64, title: String) {
        let url = match self.tab_mut(id) {
            Some(t) => {
                t.title = title.clone();
                t.url.clone()
            }
            None => return,
        };
        if is_web(&url) {
            self.store.history.set_title(&url, &title);
            self.store.history_dirty = true;
        }
        self.push_tab(id);
    }

    pub fn on_tab_load(&mut self, id: u64, finished: bool, url: String) {
        let Some(t) = self.tab_mut(id) else { return };
        if !url.is_empty() {
            t.url = url.clone();
        }
        t.loading = !finished;
        if let Some(wv) = &t.wv {
            let (b, f) = hooks::can_nav(wv);
            t.can_back = b;
            t.can_fwd = f;
            if finished {
                t.zoom = hooks::zoom_of(wv);
            }
        }
        let title = t.title.clone();
        if finished && is_web(&url) {
            self.store.history.visit(&url, &title);
            self.store.history_dirty = true;
        }
        self.push_tab(id);
    }

    pub fn on_tab_history(&mut self, id: u64) {
        let Some(t) = self.tab_mut(id) else { return };
        if let Some(wv) = &t.wv {
            let src = hooks::source_of(wv);
            if !src.is_empty() {
                t.url = src;
            }
            let (b, f) = hooks::can_nav(wv);
            t.can_back = b;
            t.can_fwd = f;
        }
        self.push_tab(id);
    }

    pub fn on_tab_nav_start(&mut self, id: u64, url: String) {
        let Some(t) = self.tab_mut(id) else { return };
        t.loading = true;
        if !url.starts_with("about:") {
            let same_page = strip_hash(&t.url) == strip_hash(&url);
            if !same_page {
                t.media.clear();
                t.favicon.clear();
            }
            t.url = url;
        }
        self.push_tab(id);
    }

    pub fn on_tab_favicon(&mut self, id: u64, data: String) {
        if let Some(t) = self.tab_mut(id) {
            t.favicon = data;
        }
        self.push_tab(id);
    }

    pub fn on_tab_audio(&mut self, id: u64, on: bool) {
        if let Some(t) = self.tab_mut(id) {
            t.audio = on;
        }
        self.push_tab(id);
    }

    pub fn on_tab_fullscreen(&mut self, id: u64, on: bool) {
        if on {
            if self.fs_mode.is_none() {
                self.was_fullscreen_max = self.window.is_maximized();
            }
            self.fs_mode = Some(FsMode::Element(id));
            self.window.set_fullscreen(Some(Fullscreen::Borderless(None)));
        } else if matches!(self.fs_mode, Some(FsMode::Element(_))) {
            self.fs_mode = None;
            self.window.set_fullscreen(None);
        }
        self.hide_popups();
        self.layout();
    }

    pub fn toggle_browser_fullscreen(&mut self) {
        if self.fs_mode.is_some() {
            self.fs_mode = None;
            self.window.set_fullscreen(None);
        } else {
            self.fs_mode = Some(FsMode::Browser);
            self.window.set_fullscreen(Some(Fullscreen::Borderless(None)));
        }
        self.layout();
    }

    // ------------------------------------------------------------ actions

    pub fn on_action(&mut self, action: &str, src: Src) {
        let a = self.active;
        match action {
            "new_tab" => {
                self.new_tab(None, true, None);
            }
            "close_tab" => {
                let id = match src {
                    Src::Tab(id) => id,
                    _ => a,
                };
                self.close_tab(id)
            }
            "reopen_tab" => self.reopen_tab(),
            "next_tab" => self.cycle_tab(1),
            "prev_tab" => self.cycle_tab(-1),
            "tab_last" => {
                if let Some(t) = self.tabs.last() {
                    let id = t.id;
                    self.activate(id)
                }
            }
            s if s.starts_with("tab_") => {
                if let Ok(n) = s[4..].parse::<usize>() {
                    if let Some(t) = self.tabs.get(n - 1) {
                        let id = t.id;
                        self.activate(id);
                    }
                }
            }
            "focus_address" => {
                let _ = self.ui.focus();
                self.ui_send("focus_address", json!({}));
            }
            "bookmark_page" => self.ui_send("open_star", json!({})),
            "toggle_bm_bar" => {
                self.store.settings.show_bookmark_bar = !self.store.settings.show_bookmark_bar;
                self.store.save_settings();
                self.layout();
                self.push_state();
            }
            "bookmarks" => self.open_page("bookmarks"),
            "downloads" => self.open_page("downloads"),
            "history" => self.open_page("history"),
            "extensions" => self.open_page("extensions"),
            "settings" => self.open_page("settings"),
            "about" => self.open_page("about"),
            "open_file" => {
                let f = rfd::FileDialog::new()
                    .add_filter("문서", &["pdf", "docx", "pptx", "xlsx", "hwp", "hwpx", "txt", "md", "csv", "json"])
                    .add_filter("모든 파일", &["*"])
                    .pick_file();
                if let Some(p) = f {
                    self.open_file(&p);
                }
            }
            "fullscreen" => self.toggle_browser_fullscreen(),
            "capture_region" => self.capture("region"),
            "capture_visible" => self.capture("visible"),
            "capture_full" => self.capture("full"),
            "capture_folder" => {
                let d = self.store.settings.capture_dir();
                let _ = std::fs::create_dir_all(&d);
                util::show_in_folder(&d);
            }
            "home" => {
                let h = self.store.settings.home_url.clone();
                self.navigate_active(&h);
            }
            "reload" => {
                if let Some(wv) = self.active_wv() {
                    let _ = wv.reload();
                }
            }
            "stop" => {
                if let Some(wv) = self.active_wv() {
                    hooks::stop(wv);
                }
            }
            "back" => {
                if let Some(wv) = self.active_wv() {
                    let _ = wv.evaluate_script("history.back()");
                }
            }
            "forward" => {
                if let Some(wv) = self.active_wv() {
                    let _ = wv.evaluate_script("history.forward()");
                }
            }
            "devtools" => {
                if let Some(wv) = self.active_wv() {
                    wv.open_devtools();
                }
            }
            "task_manager" => {
                if let Some(wv) = self.active_wv() {
                    hooks::open_task_manager(wv);
                }
            }
            "print" => {
                if let Some(wv) = self.active_wv() {
                    let _ = wv.print();
                }
            }
            "zoom_in" | "zoom_out" | "zoom_reset" => {
                let steps = [0.25, 0.33, 0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0, 5.0];
                if let Some(t) = self.tab_mut(a) {
                    if let Some(wv) = &t.wv {
                        let z = hooks::zoom_of(wv);
                        let nz = match action {
                            "zoom_in" => steps.iter().copied().find(|s| *s > z + 0.001).unwrap_or(5.0),
                            "zoom_out" => steps.iter().rev().copied().find(|s| *s < z - 0.001).unwrap_or(0.25),
                            _ => 1.0,
                        };
                        hooks::set_zoom(wv, nz);
                        t.zoom = nz;
                    }
                }
                self.push_tab(a);
                if self.popup.visible && self.popup.kind == "menu" {
                    let z = self.tab(a).map(|t| t.zoom).unwrap_or(1.0);
                    self.popup_eval(&format!("P.zoom({z})"));
                }
            }
            "toggle_dark" => {
                let cur = theme_code(&self.store.settings.theme, &self.window);
                let next = if cur == 2 { "light" } else { "dark" };
                self.apply_settings(json!({ "theme": next }));
            }
            "close_popup" => self.hide_popups(),
            "mute" => self.toggle_mute(a),
            "duplicate" => self.duplicate_tab(a),
            "clear_data" => {
                if let Some(wv) = self.active_wv() {
                    hooks::clear_browsing_data(wv);
                }
                self.store.history.entries.clear();
                self.store.save_history();
                self.toast("info", json!({ "text": "cleared" }));
            }
            "quit" => self.exiting = true,
            _ => {}
        }
    }

    pub fn win_action(&mut self, action: &str, dir: &str) {
        match action {
            "min" => self.window.set_minimized(true),
            "max" => {
                let m = self.window.is_maximized();
                self.window.set_maximized(!m);
            }
            "close" => self.exiting = true,
            "drag" => {
                let _ = self.window.drag_window();
            }
            "resize" => {
                if self.window.is_maximized() {
                    return;
                }
                let d = match dir {
                    "n" => ResizeDirection::North,
                    "ne" => ResizeDirection::NorthEast,
                    "nw" => ResizeDirection::NorthWest,
                    "e" => ResizeDirection::East,
                    "w" => ResizeDirection::West,
                    _ => return,
                };
                let _ = self.window.drag_resize_window(d);
            }
            _ => {}
        }
    }

    /// Merge a settings patch, persist, and apply side effects.
    pub fn apply_settings(&mut self, patch: Value) {
        let mut cur = serde_json::to_value(&self.store.settings).unwrap_or(json!({}));
        if let (Some(c), Some(p)) = (cur.as_object_mut(), patch.as_object()) {
            for (k, v) in p {
                c.insert(k.clone(), v.clone());
            }
        }
        let old_theme = self.store.settings.theme.clone();
        let old_bar = self.store.settings.show_bookmark_bar;
        let old_lang = self.store.settings.language.clone();
        let old_ytdlp = self.store.settings.ytdlp_path.clone();
        if let Ok(s) = serde_json::from_value(cur) {
            self.store.settings = s;
        }
        self.store.save_settings();
        let s = self.store.settings.clone();
        if s.theme != old_theme {
            let code = theme_code(&s.theme, &self.window);
            if let Some(c) = ctx() {
                c.dark.set(code);
            }
            let th = hooks::theme_of(code);
            let _ = self.ui.set_theme(th);
            if let Some(wv) = &self.popup.wv {
                let _ = wv.set_theme(hooks::theme_of(code));
            }
            for t in &self.tabs {
                if let Some(wv) = &t.wv {
                    let _ = wv.set_theme(hooks::theme_of(code));
                }
            }
        }
        if s.language != old_lang {
            if let Ok(mut l) = self.proto.lang.lock() {
                *l = s.language.clone();
            }
        }
        if s.ytdlp_path != old_ytdlp {
            self.tools.ytdlp = if s.ytdlp_path.trim().is_empty() {
                util::which("yt-dlp")
            } else {
                Some(PathBuf::from(s.ytdlp_path.trim())).filter(|p| p.is_file())
            };
        }
        if s.show_bookmark_bar != old_bar {
            self.layout();
        }
        self.push_state();
        let sj = serde_json::to_value(&self.store.settings).unwrap_or_default();
        self.pages_send("settings", sj.clone());
        self.popup_eval(&format!("P.settings({sj})"));
    }

    pub fn folder_list(&self) -> Vec<Value> {
        fn walk(n: &BmNode, depth: usize, out: &mut Vec<Value>) {
            if n.kind == "folder" {
                out.push(json!({ "id": n.id, "title": n.title, "depth": depth }));
                for c in &n.children {
                    walk(c, depth + 1, out);
                }
            }
        }
        let mut v = vec![];
        walk(&self.store.bookmarks.bar, 0, &mut v);
        walk(&self.store.bookmarks.other, 0, &mut v);
        v
    }
}

pub fn viewer_url(p: &Path) -> String {
    format!("{ORIGIN}/viewer?path={}", util::url_encode(&p.to_string_lossy()))
}

pub fn is_web(url: &str) -> bool {
    (url.starts_with("http://") || url.starts_with("https://")) && !protocol::is_internal(url)
}

fn strip_hash(u: &str) -> &str {
    u.split('#').next().unwrap_or(u)
}
