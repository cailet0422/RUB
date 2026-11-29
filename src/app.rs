//! Browser core: windows, tabs, layout, actions.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tao::dpi::{LogicalPosition, LogicalSize};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoop, EventLoopWindowTarget};
#[cfg(windows)]
use tao::platform::windows::WindowBuilderExtWindows;
use tao::window::{Fullscreen, ResizeDirection, Window, WindowBuilder};
use wry::{Rect, WebContext, WebView};

use crate::hooks::{self, Ctx, Proxy, Src, UserEvent, WinKind, build_tab, ctx, next_tab_id};
use crate::popup::PopupWin;
use crate::protocol::{self, ORIGIN, ProtoCtx};
use crate::store::{BmNode, SessionTab, SessionWin, Store};
use crate::{defaultbrowser, docview, extensions, media, passwords, updater, util};

pub const NEWTAB: &str = if cfg!(windows) { "http://rub.app/newtab" } else { "rub://app/newtab" };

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
    /// Saved logins offered on this page: (isolated world context id, origin, count)
    pub pw: Option<(u64, String, usize)>,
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
            pw: None,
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

/// One browser window with its own tab strip.
pub struct Win {
    pub id: u64,
    pub kind: WinKind,
    pub window: Window,
    pub hwnd: isize,
    pub ui: WebView,
    pub ui_ready: bool,
    pub tabs: Vec<Tab>,
    pub active: u64,
    pub fs_mode: Option<FsMode>,
    pub maximized: bool,
}

/// A window waiting to be created on the event loop (needs the window target).
pub struct PendingWin {
    pub kind: WinKind,
    pub urls: Vec<String>,
    pub session: Option<SessionWin>,
    pub adopt_tab: Option<u64>,
}

pub struct App {
    pub wins: Vec<Win>,
    pub cur: u64,
    pub next_win: u64,
    pub pending_wins: Vec<PendingWin>,
    #[cfg(windows)]
    pub _web_context: WebContext,
    pub popup: PopupWin,
    pub ext_popup: PopupWin,
    pub popup_win: u64,
    pub closed: Vec<SessionTab>,
    pub store: Store,
    pub proxy: Proxy,
    pub proto: Arc<ProtoCtx>,
    pub env: hooks::Env,
    pub dl_ops: HashMap<u64, hooks::DlOp>,
    pub dl_cancel: HashMap<u64, Arc<AtomicBool>>,
    pub dl_last_push: Instant,
    pub omni_seq: u64,
    pub tick: u64,
    pub exiting: bool,
    pub ext_cache: Vec<extensions::ExtState>,
    pub tools: Tools,
    pub session_dirty: bool,
    pub jump_dirty: bool,
    /// Restart RUB after shutting down (settings that need a new engine).
    pub relaunch: bool,
    shut_down: bool,
    pub pw: passwords::PwState,
    pub update: updater::UpdateState,
    pub task: crate::taskman::TaskState,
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

fn parse_hex(c: &str) -> Option<(u8, u8, u8)> {
    let c = c.trim().trim_start_matches('#');
    if c.len() != 6 {
        return None;
    }
    Some((u8::from_str_radix(&c[0..2], 16).ok()?, u8::from_str_radix(&c[2..4], 16).ok()?, u8::from_str_radix(&c[4..6], 16).ok()?))
}

/// Parsed command line: `[--new-window|--incognito|--mobile] [url|file ...]`
#[derive(Default, Debug, Clone)]
pub struct Launch {
    pub kind: Option<WinKind>,
    pub targets: Vec<String>,
    pub restore: bool,
}

pub fn parse_launch(args: &[String]) -> Launch {
    let mut l = Launch::default();
    let mut it = args.iter().enumerate();
    while let Some((i, a)) = it.next() {
        match a.as_str() {
            "--new-window" => l.kind = Some(WinKind::Normal),
            "--incognito" => l.kind = Some(WinKind::Incognito),
            "--mobile" => l.kind = Some(WinKind::Mobile),
            "--restore" => l.restore = true,
            "--after-update" => {
                it.next();
            }
            // Shell / default-browser launches: everything after is one URL or file.
            "--single-argument" => {
                let rest = args[i + 1..].join(" ");
                if !rest.trim().is_empty() {
                    l.targets.push(rest.trim().to_string());
                }
                break;
            }
            s if s.starts_with("--") => {}
            s => l.targets.push(s.to_string()),
        }
    }
    l
}

struct WinParams<'a> {
    id: u64,
    kind: WinKind,
    session: Option<&'a SessionWin>,
    near: Option<(f64, f64)>,
    proxy: &'a Proxy,
    proto: &'a Arc<ProtoCtx>,
    tcode: u8,
    top: f64,
    bg: (u8, u8, u8, u8),
}

/// Create the native window and its tab-strip/toolbar webview.
fn build_win(
    target: &EventLoopWindowTarget<UserEvent>,
    p: WinParams,
    first: Option<(&mut WebContext, String)>,
    env: Option<&hooks::Env>,
    hw_accel: bool,
) -> Win {
    let (dw, dh) = match p.kind {
        WinKind::Mobile => (420.0, 860.0),
        _ => (1280.0, 820.0),
    };
    let (w, h) = match p.session {
        Some(s) if s.width > 300.0 && s.height > 300.0 => (s.width, s.height),
        _ => (dw, dh),
    };
    let title = match p.kind {
        WinKind::Incognito => "RUB (시크릿)",
        WinKind::Mobile => "RUB (모바일)",
        WinKind::Normal => "RUB",
    };
    let icon = crate::icon::window_icon_for(p.kind);
    let wb = WindowBuilder::new()
        .with_title(title)
        // Windows: RUB draws its own title bar. Linux: the desktop's title bar
        // (undecorated GTK windows can't be resized from under a webview).
        .with_decorations(!cfg!(windows))
        .with_inner_size(LogicalSize::new(w, h))
        .with_min_inner_size(if p.kind == WinKind::Mobile { LogicalSize::new(320.0, 420.0) } else { LogicalSize::new(480.0, 360.0) })
        .with_window_icon(Some(icon.clone()))
        .with_visible(false);
    #[cfg(windows)]
    let wb = wb.with_undecorated_shadow(true).with_taskbar_icon(Some(icon));
    #[cfg(not(windows))]
    let _ = icon;
    let window = wb.build(target).expect("window");
    // Position: saved, cascaded from the current window, or centered.
    let pos = match (p.session, p.near) {
        (Some(s), _) if s.has_pos => Some((s.x, s.y)),
        (_, Some((x, y))) => Some((x + 32.0, y + 32.0)),
        _ => None,
    };
    match pos {
        Some((x, y)) => window.set_outer_position(LogicalPosition::new(x, y)),
        None => {
            if let Some(m) = window.current_monitor() {
                let s = m.scale_factor();
                let ms = m.size().to_logical::<f64>(s);
                let mp = m.position().to_logical::<f64>(s);
                window.set_outer_position(LogicalPosition::new(mp.x + (ms.width - w).max(0.0) / 2.0, mp.y + (ms.height - h).max(0.0) / 2.0));
            }
        }
    }
    if p.session.map(|s| s.maximized).unwrap_or(false) {
        window.set_maximized(true);
    }
    let wid = p.id;
    let hwnd = hooks::native_handle(&window, wid);
    let scale = window.scale_factor();
    let size = window.inner_size().to_logical::<f64>(scale);
    let ui = hooks::build_ui(
        &window,
        hooks::UiSpec {
            url: format!("{ORIGIN}/chrome?kind={}&win={wid}&os={}", p.kind.as_str(), std::env::consts::OS),
            bounds: rect(0.0, 0.0, size.width, p.top),
            bg: p.bg,
            theme: p.tcode,
            proto: p.proto.clone(),
            proxy: p.proxy.clone(),
            wid,
            first,
            env,
            hw_accel,
        },
    );
    Win {
        id: wid,
        kind: p.kind,
        window,
        hwnd,
        ui,
        ui_ready: false,
        tabs: vec![],
        active: 0,
        fs_mode: None,
        maximized: p.session.map(|s| s.maximized).unwrap_or(false),
    }
}

impl App {
    pub fn new(event_loop: &EventLoop<UserEvent>, launch: Launch) -> App {
        let store = Store::open();
        let data_dir = store.dir.clone();
        let proxy = event_loop.create_proxy();
        let dev_dir = std::env::var_os("RUB_UI_DIR").map(PathBuf::from);
        let proto = Arc::new(ProtoCtx {
            data_dir: data_dir.clone(),
            dev_dir,
            capture: Mutex::new(None),
            lang: Mutex::new(store.settings.language.clone()),
        });
        let session = store.load_session();
        let restore = store.settings.startup == "restore" || launch.restore;
        let mut session_wins: Vec<SessionWin> = session.windows().into_iter().filter(|w| !w.tabs.is_empty()).collect();
        if !restore {
            // Still reuse the size/position of the last window.
            session_wins = session.windows().into_iter().take(1).map(|mut w| { w.tabs.clear(); w }).collect();
        }

        #[cfg(windows)]
        let mut web_context = WebContext::new(Some(data_dir.join("webview")));
        let mut args = String::from("--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection");
        if !store.settings.hw_accel {
            args.push_str(" --disable-gpu --disable-gpu-compositing");
        }
        if store.settings.force_dark_web {
            args.push_str(" --enable-features=WebContentsForceDark");
        }
        if let Ok(port) = std::env::var("RUB_DEBUG_PORT") {
            args.push_str(&format!(" --remote-debugging-port={port}"));
        }

        // A throwaway window is not needed: the first browser window creates the environment.
        let tmp_theme = {
            let probe = WindowBuilder::new().with_visible(false).build(event_loop).expect("probe");
            let c = theme_code(&store.settings.theme, &probe);
            drop(probe);
            c
        };
        let (th, tt, tb) = store.settings.heights();
        let top = th + tt + if store.settings.show_bookmark_bar { tb } else { 0.0 };
        let bg = Self::ui_bg(&store, tmp_theme, WinKind::Normal);
        let first_kind = launch.kind.unwrap_or(WinKind::Normal);
        let first_session = if first_kind == WinKind::Normal { session_wins.first().cloned() } else { None };
        #[cfg(windows)]
        let first = Some((&mut web_context, args));
        #[cfg(not(windows))]
        let first = {
            let _ = args;
            None
        };
        let win = build_win(
            event_loop,
            WinParams { id: 1, kind: first_kind, session: first_session.as_ref(), near: None, proxy: &proxy, proto: &proto, tcode: tmp_theme, top, bg },
            first,
            None,
            store.settings.hw_accel,
        );
        let env = hooks::env_of(&win.ui);
        if let Some(ua) = hooks::user_agent_of(&win.ui) {
            let _ = util::USER_AGENT.set(ua);
        }
        let c = std::rc::Rc::new(Ctx { env: env.clone(), proxy: proxy.clone(), proto: proto.clone(), dark: std::cell::Cell::new(tmp_theme) });
        hooks::CTX.with(|x| *x.borrow_mut() = Some(c));

        let popup = PopupWin::new(event_loop, win.hwnd, "popup");
        let ext_popup = PopupWin::new(event_loop, win.hwnd, "ext");
        let tools = Tools {
            ytdlp: util::resolve_tool(&store.settings.ytdlp_path, "yt-dlp"),
            ffmpeg: util::resolve_tool(&store.settings.ffmpeg_path, "ffmpeg"),
        };

        let mut app = App {
            wins: vec![win],
            cur: 1,
            next_win: 2,
            pending_wins: vec![],
            #[cfg(windows)]
            _web_context: web_context,
            popup,
            ext_popup,
            popup_win: 1,
            closed: vec![],
            store,
            proxy: proxy.clone(),
            proto,
            env,
            dl_ops: HashMap::new(),
            dl_cancel: HashMap::new(),
            dl_last_push: Instant::now(),
            omni_seq: 0,
            tick: 0,
            exiting: false,
            ext_cache: vec![],
            tools,
            session_dirty: false,
            jump_dirty: true,
            relaunch: false,
            shut_down: false,
            pw: passwords::PwState::default(),
            update: updater::UpdateState::default(),
            task: crate::taskman::TaskState::default(),
        };
        app.apply_window_chrome(1);

        // Tabs for the first window.
        if let Some(sw) = first_session.as_ref().filter(|s| !s.tabs.is_empty()) {
            app.restore_tabs(1, sw);
        }
        for t in &launch.targets {
            app.open_target(t);
        }
        if app.wins[0].tabs.is_empty() {
            app.new_tab_in(1, None, true, None);
        }
        app.wins[0].window.set_visible(true);
        // Extra restored windows.
        if first_kind == WinKind::Normal && restore {
            for sw in session_wins.iter().skip(1) {
                app.pending_wins.push(PendingWin { kind: WinKind::Normal, urls: vec![], session: Some(sw.clone()), adopt_tab: None });
            }
        }
        crate::popup::install_foreground_hook(&proxy);
        app.sync_dl_prefs();
        // Keep the browser registration pointing at this exe.
        if defaultbrowser::is_registered() {
            let _ = defaultbrowser::register();
        }
        #[cfg(windows)]
        if !util::is_portable() {
            crate::setup::refresh_installed_version();
        }
        let p = proxy.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_secs(1));
            if p.send_event(UserEvent::Tick).is_err() {
                break;
            }
        });
        app
    }

    fn ui_bg(store: &Store, tcode: u8, kind: WinKind) -> (u8, u8, u8, u8) {
        if kind == WinKind::Incognito {
            return (37, 33, 52, 255);
        }
        if let Some((r, g, b)) = store.settings.ui_str("frame").and_then(|c| parse_hex(&c)) {
            return (r, g, b, 255);
        }
        if tcode == 2 { (31, 33, 37, 255) } else { (232, 236, 241, 255) }
    }

    /// Native touches that follow the theme (Windows 11 border color).
    pub fn apply_window_chrome(&self, win: u64) {
        let Some(w) = self.win(win) else { return };
        let color = if w.kind == WinKind::Incognito {
            Some((90, 76, 130))
        } else {
            self.store.settings.ui_str("frame").and_then(|c| parse_hex(&c))
        };
        #[cfg(not(windows))]
        let _ = color;
        #[cfg(windows)]
        unsafe {
            use windows::Win32::Graphics::Dwm::{DWMWA_BORDER_COLOR, DwmSetWindowAttribute};
            // 0xFFFFFFFF = DWMWA_COLOR_DEFAULT
            let v: u32 = match color {
                Some((r, g, b)) => r as u32 | (g as u32) << 8 | (b as u32) << 16,
                None => 0xFFFF_FFFF,
            };
            let _ = DwmSetWindowAttribute(windows::Win32::Foundation::HWND(w.hwnd as _), DWMWA_BORDER_COLOR, &v as *const _ as _, 4);
        }
    }

    fn restore_tabs(&mut self, win: u64, sw: &SessionWin) {
        let active_idx = sw.active.min(sw.tabs.len().saturating_sub(1));
        let mut active_id = 0;
        for (i, st) in sw.tabs.iter().enumerate() {
            let id = next_tab_id();
            let mut t = Tab::new(id, st.url.clone(), st.title.clone(), None);
            t.loading = false;
            t.hidden_since = Some(Instant::now());
            if let Some(w) = self.win_mut(win) {
                w.tabs.push(t);
            }
            if i == active_idx {
                active_id = id;
            }
        }
        if active_id != 0 {
            self.activate(active_id);
        }
    }

    /// Queue a new browser window (created on the next event-loop turn).
    pub fn request_window(&mut self, kind: WinKind, urls: Vec<String>) {
        self.pending_wins.push(PendingWin { kind, urls, session: None, adopt_tab: None });
    }

    fn create_pending(&mut self, target: &EventLoopWindowTarget<UserEvent>) {
        while !self.pending_wins.is_empty() {
            let req = self.pending_wins.remove(0);
            let id = self.next_win;
            self.next_win += 1;
            let tcode = ctx().map(|c| c.dark.get()).unwrap_or(1);
            let (th, tt, tb) = self.store.settings.heights();
            let top = th + tt + if self.store.settings.show_bookmark_bar { tb } else { 0.0 };
            let near = self.win(self.cur).filter(|w| !w.window.is_maximized()).and_then(|w| {
                let s = w.window.scale_factor();
                w.window.outer_position().ok().map(|p| {
                    let l = p.to_logical::<f64>(s);
                    (l.x, l.y)
                })
            });
            let bg = Self::ui_bg(&self.store, tcode, req.kind);
            let win = build_win(
                target,
                WinParams { id, kind: req.kind, session: req.session.as_ref(), near: if req.session.is_some() { None } else { near }, proxy: &self.proxy, proto: &self.proto, tcode, top, bg },
                None,
                Some(&self.env),
                self.store.settings.hw_accel,
            );
            self.wins.push(win);
            self.cur = id;
            self.apply_window_chrome(id);
            if let Some(tab) = req.adopt_tab {
                self.move_tab_to_window(tab, id);
            }
            if let Some(sw) = req.session.as_ref() {
                self.restore_tabs(id, sw);
            }
            for u in &req.urls {
                self.new_tab_in(id, Some(u), true, None);
            }
            if self.win(id).map(|w| w.tabs.is_empty()).unwrap_or(false) {
                self.new_tab_in(id, None, true, None);
            }
            if let Some(w) = self.win(id) {
                w.window.set_visible(true);
                w.window.set_focus();
            }
            self.session_dirty = true;
        }
    }

    // ------------------------------------------------------------ event loop

    pub fn on_event(&mut self, event: Event<UserEvent>, target: &EventLoopWindowTarget<UserEvent>, cf: &mut ControlFlow) {
        *cf = ControlFlow::Wait;
        match event {
            Event::UserEvent(ev) => match ev {
                UserEvent::Ipc { src, url, body } => self.on_ipc(src, &url, &body),
                UserEvent::Run(f) => f(self),
                UserEvent::Accel { src, action } => {
                    self.focus_from(src);
                    self.on_action(action, src)
                }
                UserEvent::Tick => self.on_tick(),
            },
            Event::WindowEvent { window_id, event, .. } => {
                if let Some(wid) = self.wins.iter().find(|w| w.window.id() == window_id).map(|w| w.id) {
                    match event {
                        WindowEvent::CloseRequested => self.close_window(wid),
                        WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                            self.layout_win(wid);
                            if self.popup_win == wid {
                                self.hide_popups();
                            }
                            if let Some(w) = self.win_mut(wid) {
                                let m = w.window.is_maximized();
                                if m != w.maximized {
                                    w.maximized = m;
                                    self.ui_send_to(wid, "win", json!({ "maximized": m }));
                                }
                            }
                            self.session_dirty = true;
                        }
                        WindowEvent::Focused(true) => {
                            if self.cur != wid && self.popup_win == self.cur {
                                // Another browser window came forward: its popups go away.
                                self.on_foreground_window(wid);
                            }
                            self.cur = wid;
                        }
                        WindowEvent::Moved(_) => {
                            if self.popup_win == wid {
                                self.hide_popups();
                            }
                            self.session_dirty = true;
                        }
                        _ => {}
                    }
                } else if self.popup.owns(window_id) || self.ext_popup.owns(window_id) {
                    if let WindowEvent::CloseRequested = event {
                        self.hide_popups();
                    }
                }
            }
            _ => {}
        }
        if !self.pending_wins.is_empty() && !self.exiting {
            self.create_pending(target);
        }
        if self.exiting {
            self.shutdown();
            *cf = ControlFlow::Exit;
        }
    }

    /// Remember which window the user is interacting with.
    pub fn focus_from(&mut self, src: Src) {
        let w = match src {
            Src::Ui(w) => Some(w),
            Src::Tab(t) => self.win_of_tab(t),
            Src::Popup | Src::ExtPopup => Some(self.popup_win),
        };
        if let Some(w) = w {
            if self.win(w).is_some() {
                self.cur = w;
            }
        }
    }

    fn shutdown(&mut self) {
        // Events can still arrive after ControlFlow::Exit; save and relaunch only once.
        if self.shut_down {
            return;
        }
        self.shut_down = true;
        self.save_session();
        self.store.save_history();
        self.store.save_downloads();
        self.popup.hide();
        self.ext_popup.hide();
        for w in &self.wins {
            w.window.set_visible(false);
        }
        crate::jumplist::update_now(self);
        crate::instance::cleanup();
        if self.update.restart {
            let _ = updater::apply_and_restart();
        } else if self.relaunch {
            updater::relaunch();
        }
    }

    pub fn save_session(&mut self) {
        let mut windows = vec![];
        for w in self.wins.iter().filter(|w| w.kind == WinKind::Normal) {
            let tabs: Vec<SessionTab> = w
                .tabs
                .iter()
                .filter(|t| !t.url.is_empty() && !t.url.starts_with("about:"))
                .map(|t| SessionTab { url: t.url.clone(), title: t.title.clone() })
                .collect();
            let active = w.tabs.iter().position(|t| t.id == w.active).unwrap_or(0);
            let scale = w.window.scale_factor();
            let mut sw = SessionWin { tabs, active, maximized: w.window.is_maximized(), ..Default::default() };
            if !sw.maximized && w.fs_mode.is_none() {
                let sz = w.window.inner_size().to_logical::<f64>(scale);
                sw.width = sz.width;
                sw.height = sz.height;
                if let Ok(p) = w.window.outer_position() {
                    let l = p.to_logical::<f64>(scale);
                    sw.x = l.x;
                    sw.y = l.y;
                    sw.has_pos = true;
                }
            }
            windows.push(sw);
        }
        if windows.is_empty() {
            // Only incognito/mobile windows are open: keep the old session.
            self.session_dirty = false;
            return;
        }
        let s = crate::store::Session { windows, ..Default::default() };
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
        if self.tick % 10 == 3 && self.jump_dirty {
            self.jump_dirty = false;
            crate::jumplist::update(self);
        }
        self.pw.tick();
        self.update_tick();
        if self.tick == 8 {
            self.maybe_ask_default();
        }
    }

    /// One-time offer to make RUB the default browser.
    fn maybe_ask_default(&mut self) {
        if self.store.settings.default_asked || std::env::var_os("RUB_DATA_DIR").is_some() || util::is_portable() || defaultbrowser::is_default() {
            return;
        }
        self.toast("default_browser", json!({}));
    }

    pub fn set_default_browser(&mut self) -> Value {
        self.store.settings.default_asked = true;
        self.store.save_settings();
        match defaultbrowser::register() {
            Ok(()) => {
                if std::env::var_os("RUB_NO_SETTINGS").is_none() {
                    defaultbrowser::open_settings();
                }
                json!({ "ok": true })
            }
            Err(e) => json!({ "ok": false, "error": e }),
        }
    }

    fn sleep_tabs(&mut self) {
        let sleep = self.store.settings.tab_sleep_minutes as u64 * 60;
        let discard = self.store.settings.tab_discard_minutes as u64 * 60;
        let mut changed = vec![];
        for w in self.wins.iter_mut() {
            let active = w.active;
            for t in w.tabs.iter_mut() {
                if t.id == active || t.audio {
                    continue;
                }
                let Some(since) = t.hidden_since else { continue };
                let el = since.elapsed().as_secs();
                if discard > 0 && el > discard && t.wv.is_some() && w.kind != WinKind::Incognito {
                    t.wv = None;
                    t.suspended = true;
                    t.pw = None;
                    changed.push(t.id);
                } else if sleep > 0 && el > sleep && !t.suspended {
                    if let Some(wv) = &t.wv {
                        hooks::try_suspend(wv);
                        t.suspended = true;
                        changed.push(t.id);
                    }
                }
            }
        }
        for id in changed {
            self.push_tab(id);
        }
    }

    // ------------------------------------------------------------ window helpers

    pub fn win(&self, id: u64) -> Option<&Win> {
        self.wins.iter().find(|w| w.id == id)
    }
    pub fn win_mut(&mut self, id: u64) -> Option<&mut Win> {
        self.wins.iter_mut().find(|w| w.id == id)
    }
    /// The window the user is working in.
    pub fn cw(&self) -> &Win {
        self.win(self.cur).unwrap_or(&self.wins[0])
    }
    pub fn cur_id(&self) -> u64 {
        self.cw().id
    }
    pub fn win_of_tab(&self, tab: u64) -> Option<u64> {
        self.wins.iter().find(|w| w.tabs.iter().any(|t| t.id == tab)).map(|w| w.id)
    }
    pub fn kind_of_tab(&self, tab: u64) -> WinKind {
        self.win_of_tab(tab).and_then(|w| self.win(w)).map(|w| w.kind).unwrap_or(WinKind::Normal)
    }
    pub fn active(&self) -> u64 {
        self.cw().active
    }

    pub fn heights(&self) -> (f64, f64, f64) {
        self.store.settings.heights()
    }

    pub fn top_h_of(&self, win: u64) -> f64 {
        if self.win(win).map(|w| w.fs_mode.is_some()).unwrap_or(false) {
            return 0.0;
        }
        let (a, b, c) = self.heights();
        a + b + if self.store.settings.show_bookmark_bar { c } else { 0.0 }
    }

    pub fn size_of(&self, win: u64) -> (f64, f64) {
        let Some(w) = self.win(win) else { return (0.0, 0.0) };
        let s = w.window.inner_size().to_logical::<f64>(w.window.scale_factor());
        (s.width, s.height)
    }

    pub fn content_rect_of(&self, win: u64) -> Rect {
        let (w, h) = self.size_of(win);
        let top = self.top_h_of(win);
        rect(0.0, top, w, h - top)
    }

    pub fn top_h(&self) -> f64 {
        self.top_h_of(self.cur_id())
    }
    pub fn size(&self) -> (f64, f64) {
        self.size_of(self.cur_id())
    }
    pub fn content_box(&self) -> [f64; 4] {
        let (w, h) = self.size();
        [0.0, self.top_h(), w, h]
    }

    pub fn layout_win(&mut self, win: u64) {
        let (w, _) = self.size_of(win);
        let top = self.top_h_of(win);
        let r = self.content_rect_of(win);
        if let Some(wi) = self.win(win) {
            let _ = wi.ui.set_bounds(rect(0.0, 0.0, w, top));
            if let Some(wv) = wi.tabs.iter().find(|t| t.id == wi.active).and_then(|t| t.wv.as_ref()) {
                let _ = wv.set_bounds(r);
            }
        }
    }

    pub fn layout(&mut self) {
        let ids: Vec<u64> = self.wins.iter().map(|w| w.id).collect();
        for id in ids {
            self.layout_win(id);
        }
    }

    // ------------------------------------------------------------ UI messaging

    pub fn ui_send_to(&self, win: u64, ty: &str, data: Value) {
        let Some(w) = self.win(win) else { return };
        if !w.ui_ready {
            return;
        }
        let msg = json!({ "type": ty, "data": data });
        let _ = w.ui.evaluate_script(&format!("window.BRRR&&BRRR._recv({msg})"));
    }

    pub fn ui_send(&self, ty: &str, data: Value) {
        self.ui_send_to(self.cur_id(), ty, data);
    }

    pub fn ui_send_all(&self, ty: &str, data: Value) {
        for w in &self.wins {
            self.ui_send_to(w.id, ty, data.clone());
        }
    }

    /// Broadcast to all internal pages (settings, downloads, ...).
    pub fn pages_send(&self, ty: &str, data: Value) {
        let msg = json!({ "type": ty, "data": data });
        let js = format!("window.BRRR&&BRRR._recv({msg})");
        for w in &self.wins {
            for t in &w.tabs {
                if protocol::is_internal(&t.url) {
                    if let Some(wv) = &t.wv {
                        let _ = wv.evaluate_script(&js);
                    }
                }
            }
        }
    }

    pub fn tab(&self, id: u64) -> Option<&Tab> {
        self.wins.iter().find_map(|w| w.tabs.iter().find(|t| t.id == id))
    }
    pub fn tab_mut(&mut self, id: u64) -> Option<&mut Tab> {
        self.wins.iter_mut().find_map(|w| w.tabs.iter_mut().find(|t| t.id == id))
    }
    pub fn active_wv(&self) -> Option<&WebView> {
        self.tab(self.active()).and_then(|t| t.wv.as_ref())
    }
    pub fn all_tabs(&self) -> impl Iterator<Item = &Tab> {
        self.wins.iter().flat_map(|w| w.tabs.iter())
    }

    pub fn tab_json(&self, t: &Tab) -> Value {
        let internal = protocol::is_internal(&t.url);
        let newtab = t.url.starts_with(NEWTAB) || t.url == format!("{ORIGIN}/");
        let title = if !t.title.is_empty() {
            t.title.clone()
        } else if newtab {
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
            "newtab": newtab,
            "media": media::visible_count(&t.media),
            "back": t.can_back,
            "fwd": t.can_fwd,
            "zoom": t.zoom,
            "bookmarked": self.store.bookmarks.find_url(&t.url).is_some(),
            "secure": t.url.starts_with("https://"),
            "store": extensions::store_kind(&t.url),
            "pw": t.pw.as_ref().map(|p| p.2).unwrap_or(0),
            "pwPending": self.pw.pending.as_ref().map(|p| p.tab == t.id).unwrap_or(false),
        })
    }

    pub fn push_tabs_win(&mut self, win: u64) {
        let Some(w) = self.win(win) else { return };
        let tabs: Vec<Value> = w.tabs.iter().map(|t| self.tab_json(t)).collect();
        let active = w.active;
        self.ui_send_to(win, "tabs", json!({ "tabs": tabs, "active": active }));
        self.session_dirty = true;
    }

    pub fn push_tabs(&mut self) {
        let id = self.cur_id();
        self.push_tabs_win(id);
    }

    pub fn push_tab(&mut self, id: u64) {
        let Some(win) = self.win_of_tab(id) else { return };
        if let Some(t) = self.tab(id) {
            let j = self.tab_json(t);
            self.ui_send_to(win, "tab", j);
        }
    }

    pub fn ui_state(&self, win: u64) -> Value {
        let s = &self.store.settings;
        let w = self.win(win);
        json!({
            "lang": s.language,
            "theme": s.theme,
            "ui": s.ui,
            "showBookmarkBar": s.show_bookmark_bar,
            "searchEngine": s.search_engine,
            "maximized": w.map(|w| w.window.is_maximized()).unwrap_or(false),
            "kind": w.map(|w| w.kind.as_str()).unwrap_or("normal"),
            "winCount": self.wins.len(),
            "bar": self.store.bookmarks.bar.children,
            "pinnedExt": self.pinned_ext_json(),
            "downloads": self.dl_summary(),
            "tools": { "ytdlp": self.tools.ytdlp.is_some(), "ffmpeg": self.tools.ffmpeg.is_some() },
            "os": std::env::consts::OS,
        })
    }

    pub fn push_state_win(&mut self, win: u64) {
        let st = self.ui_state(win);
        self.ui_send_to(win, "state", st);
        self.push_tabs_win(win);
    }

    pub fn push_state(&mut self) {
        let ids: Vec<u64> = self.wins.iter().map(|w| w.id).collect();
        for id in ids {
            self.push_state_win(id);
        }
    }

    pub fn push_bookmarks(&mut self) {
        self.ui_send_all("bar", json!(self.store.bookmarks.bar.children));
        let tree = json!({ "bar": self.store.bookmarks.bar, "other": self.store.bookmarks.other });
        self.pages_send("bookmarks", tree);
        let ids: Vec<u64> = self.all_tabs().map(|t| t.id).collect();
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
        if t.starts_with("rub://") || t.starts_with("brrr://") {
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

    /// New tab next to `opener` (or in the current window).
    pub fn new_tab(&mut self, url: Option<&str>, activate: bool, opener: Option<u64>) -> u64 {
        let win = opener.and_then(|o| self.win_of_tab(o)).unwrap_or(self.cur_id());
        self.new_tab_in(win, url, activate, opener)
    }

    pub fn new_tab_in(&mut self, win: u64, url: Option<&str>, activate: bool, opener: Option<u64>) -> u64 {
        let id = next_tab_id();
        let url = url.map(|u| self.resolve_input(u)).unwrap_or_else(|| NEWTAB.to_string());
        if let Some(p) = util::path_from_file_url(&url) {
            if docview::is_convertible(&util::ext_of(&p.to_string_lossy())) {
                let vurl = viewer_url(&p);
                return self.insert_tab(win, id, vurl, activate, opener);
            }
        }
        self.insert_tab(win, id, url, activate, opener)
    }

    fn insert_tab(&mut self, win: u64, id: u64, url: String, activate: bool, opener: Option<u64>) -> u64 {
        let r = self.content_rect_of(win);
        let Some((hwnd, kind)) = self.win(win).map(|w| (w.hwnd, w.kind)) else { return 0 };
        let wv = ctx().and_then(|c| build_tab(&c, id, Some(&url), r, false, hwnd, kind).ok());
        let mut t = Tab::new(id, url, String::new(), wv);
        if !activate {
            t.hidden_since = Some(Instant::now());
            if let Some(wv) = &t.wv {
                hooks::set_memory_low(wv, true);
            }
        }
        let idx = self.insert_index(win, opener);
        t.opener = opener;
        if let Some(w) = self.win_mut(win) {
            w.tabs.insert(idx, t);
        }
        if activate {
            self.activate(id);
        } else {
            self.push_tabs_win(win);
        }
        id
    }

    fn insert_index(&self, win: u64, opener: Option<u64>) -> usize {
        let Some(w) = self.win(win) else { return 0 };
        let Some(o) = opener else { return w.tabs.len() };
        let Some(i) = w.tabs.iter().position(|t| t.id == o) else { return w.tabs.len() };
        // Keep tabs opened from the same tab in the order they were opened.
        let mut j = i + 1;
        while j < w.tabs.len() && w.tabs[j].opener == Some(o) {
            j += 1;
        }
        j
    }

    pub fn adopt_tab(&mut self, id: u64, opener: u64, url: String) {
        let wv = hooks::ADOPT.with(|a| a.borrow_mut().remove(&id));
        let Some(wv) = wv else { return };
        let win = self.win_of_tab(opener).unwrap_or(self.cur_id());
        let mut t = Tab::new(id, url, String::new(), Some(wv));
        t.loading = true;
        t.opener = Some(opener);
        let idx = self.insert_index(win, Some(opener));
        if let Some(w) = self.win_mut(win) {
            w.tabs.insert(idx, t);
        }
        self.activate(id);
    }

    pub fn activate(&mut self, id: u64) {
        let Some(win) = self.win_of_tab(id) else { return };
        let r = self.content_rect_of(win);
        let Some((hwnd, kind)) = self.win(win).map(|w| (w.hwnd, w.kind)) else { return };
        let w = self.win_mut(win).unwrap();
        let prev = w.active;
        if prev != id {
            if let Some(t) = w.tabs.iter_mut().find(|t| t.id == prev) {
                t.hidden_since = Some(Instant::now());
                if let Some(wv) = &t.wv {
                    let _ = wv.set_visible(false);
                    hooks::set_memory_low(wv, true);
                }
            }
        }
        w.active = id;
        let needs_build = w.tabs.iter().find(|t| t.id == id).map(|t| t.wv.is_none()).unwrap_or(false);
        if needs_build {
            let url = w.tabs.iter().find(|t| t.id == id).map(|t| t.url.clone()).unwrap_or_default();
            let wv = ctx().and_then(|c| build_tab(&c, id, Some(&url), r, true, hwnd, kind).ok());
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
                hooks::set_memory_low(wv, false);
                let _ = wv.set_visible(true);
                let _ = wv.focus();
            }
        }
        self.push_tabs_win(win);
    }

    pub fn close_tab(&mut self, id: u64) {
        let Some(win) = self.win_of_tab(id) else { return };
        let kind = self.win(win).map(|w| w.kind).unwrap_or(WinKind::Normal);
        let w = self.win_mut(win).unwrap();
        let Some(i) = w.tabs.iter().position(|t| t.id == id) else { return };
        let t = w.tabs.remove(i);
        let remaining = w.tabs.len();
        let was_active = w.active == id;
        let next = if remaining > 0 { Some(w.tabs[i.min(remaining - 1)].id) } else { None };
        if was_active {
            w.active = 0;
        }
        if kind != WinKind::Incognito && !t.url.starts_with(NEWTAB) && !t.url.is_empty() {
            self.closed.push(SessionTab { url: t.url.clone(), title: t.title.clone() });
            if self.closed.len() > 25 {
                self.closed.remove(0);
            }
            self.jump_dirty = true;
        }
        if let Some(wv) = &t.wv {
            let _ = wv.set_visible(false);
        }
        passwords::forget(id);
        hooks::forget_tab(id);
        if self.pw.pending.as_ref().map(|p| p.tab == id).unwrap_or(false) {
            self.pw.pending = None;
        }
        drop(t);
        if remaining == 0 {
            self.close_window(win);
            return;
        }
        if was_active {
            if let Some(n) = next {
                self.activate(n);
            }
        } else {
            self.push_tabs_win(win);
        }
    }

    pub fn close_window(&mut self, win: u64) {
        if self.wins.len() == 1 && self.wins[0].id == win {
            self.exiting = true;
            return;
        }
        if self.popup_win == win {
            self.hide_popups();
        }
        // Remember the tabs of a closed normal window as closed tabs.
        let urls: Vec<SessionTab> = self
            .win(win)
            .filter(|w| w.kind != WinKind::Incognito)
            .map(|w| {
                w.tabs
                    .iter()
                    .filter(|t| !t.url.starts_with(NEWTAB))
                    .map(|t| SessionTab { url: t.url.clone(), title: t.title.clone() })
                    .collect()
            })
            .unwrap_or_default();
        self.closed.extend(urls);
        let n = self.closed.len();
        if n > 25 {
            self.closed.drain(0..n - 25);
        }
        if let Some(w) = self.win(win) {
            w.window.set_visible(false);
        }
        // Popups are owned by a window; re-own them before it is destroyed.
        if let Some(i) = self.wins.iter().position(|w| w.id == win) {
            let w = self.wins.remove(i);
            let next = self.wins[0].hwnd;
            self.popup.set_owner(next);
            self.ext_popup.set_owner(next);
            self.popup_win = self.wins[0].id;
            drop(w);
            hooks::unregister_window(win);
        }
        if self.cur == win {
            self.cur = self.wins[0].id;
        }
        self.session_dirty = true;
        self.jump_dirty = true;
        self.push_state();
    }

    /// Move a tab into another window (creating the webview's new parent link).
    pub fn move_tab_to_window(&mut self, tab: u64, target: u64) {
        let Some(src) = self.win_of_tab(tab) else { return };
        if src == target {
            return;
        }
        let Some(thwnd) = self.win(target).map(|w| w.hwnd) else { return };
        let w = self.win_mut(src).unwrap();
        let Some(i) = w.tabs.iter().position(|t| t.id == tab) else { return };
        let mut t = w.tabs.remove(i);
        let src_empty = w.tabs.is_empty();
        let next = if !src_empty { Some(w.tabs[i.min(w.tabs.len() - 1)].id) } else { None };
        let was_active = w.active == tab;
        if was_active {
            w.active = 0;
        }
        if let Some(wv) = &t.wv {
            let _ = wv.set_visible(false);
            hooks::reparent_tab(wv, thwnd);
        }
        t.opener = None;
        if let Some(tw) = self.win_mut(target) {
            tw.tabs.push(t);
        }
        self.activate(tab);
        if src_empty {
            self.close_window(src);
        } else if was_active {
            if let Some(n) = next {
                self.activate(n);
            }
        } else {
            self.push_tabs_win(src);
        }
    }

    pub fn navigate(&mut self, id: u64, url: &str) {
        let url = if let Some(p) = util::path_from_file_url(url) {
            if docview::is_convertible(&util::ext_of(&p.to_string_lossy())) { viewer_url(&p) } else { url.to_string() }
        } else {
            url.to_string()
        };
        let Some(win) = self.win_of_tab(id) else { return };
        let r = self.content_rect_of(win);
        let (hwnd, kind, active) = self.win(win).map(|w| (w.hwnd, w.kind, w.active == id)).unwrap();
        let Some(t) = self.tab_mut(id) else { return };
        t.url = url.clone();
        t.loading = true;
        match &t.wv {
            Some(wv) => {
                let _ = wv.load_url(&url);
            }
            None => {
                t.wv = ctx().and_then(|c| build_tab(&c, id, Some(&url), r, active, hwnd, kind).ok());
            }
        }
        if active {
            if let Some(wv) = self.tab(id).and_then(|t| t.wv.as_ref()) {
                let _ = wv.focus();
            }
        }
        self.push_tab(id);
    }

    pub fn navigate_active(&mut self, text: &str) {
        let url = self.resolve_input(text);
        let id = self.active();
        self.navigate(id, &url);
    }

    pub fn open_page(&mut self, name: &str) {
        let url = format!("{ORIGIN}/{name}");
        let found = self
            .cw()
            .tabs
            .iter()
            .find(|t| t.url == url || t.url.starts_with(&format!("{url}?")) || t.url.starts_with(&format!("{url}#")))
            .map(|t| t.id);
        if let Some(id) = found {
            self.activate(id);
            return;
        }
        let a = self.active();
        let cur_new = self.tab(a).map(|t| t.url.starts_with(NEWTAB)).unwrap_or(false);
        if cur_new {
            self.navigate(a, &url);
        } else {
            self.new_tab(Some(&url), true, Some(a));
        }
    }

    pub fn open_viewer(&mut self, tab: Option<u64>, path: &Path) {
        let url = viewer_url(path);
        match tab {
            Some(id) if self.tab(id).is_some() => self.navigate(id, &url),
            _ => {
                let a = self.active();
                self.new_tab(Some(&url), true, Some(a));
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
            let a = self.active();
            self.new_tab(Some(&u), true, Some(a));
        } else {
            util::open_path(path);
        }
    }

    /// A URL or file given on the command line / jump list.
    pub fn open_target(&mut self, t: &str) {
        let p = Path::new(t);
        if p.is_file() {
            self.open_file(p);
        } else {
            let a = self.active();
            self.new_tab(Some(t), true, if a == 0 { None } else { Some(a) });
        }
    }

    /// Arguments forwarded from a second RUB process (taskbar, jump list, shell).
    pub fn on_remote_launch(&mut self, args: Vec<String>) {
        let l = parse_launch(&args);
        match l.kind {
            Some(kind) => self.request_window(kind, l.targets),
            None if l.targets.is_empty() => self.request_window(WinKind::Normal, vec![]),
            None => {
                // Prefer a normal window for links.
                if self.cw().kind == WinKind::Incognito {
                    if let Some(w) = self.wins.iter().find(|w| w.kind == WinKind::Normal) {
                        self.cur = w.id;
                    }
                }
                for t in &l.targets {
                    self.open_target(t);
                }
                let w = self.cw();
                if w.window.is_minimized() {
                    w.window.set_minimized(false);
                }
                #[cfg(windows)]
                unsafe {
                    let _ = windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow(windows::Win32::Foundation::HWND(w.hwnd as _));
                }
                #[cfg(not(windows))]
                w.window.set_focus();
            }
        }
    }

    pub fn reopen_tab(&mut self) {
        if let Some(t) = self.closed.pop() {
            let a = self.active();
            self.new_tab(Some(&t.url), true, Some(a));
            self.jump_dirty = true;
        }
    }

    pub fn move_tab(&mut self, id: u64, index: usize) {
        let Some(win) = self.win_of_tab(id) else { return };
        let w = self.win_mut(win).unwrap();
        let Some(i) = w.tabs.iter().position(|t| t.id == id) else { return };
        let t = w.tabs.remove(i);
        let idx = index.min(w.tabs.len());
        w.tabs.insert(idx, t);
        self.push_tabs_win(win);
    }

    pub fn cycle_tab(&mut self, delta: i64) {
        let w = self.cw();
        let n = w.tabs.len() as i64;
        if n == 0 {
            return;
        }
        let i = w.tabs.iter().position(|t| t.id == w.active).unwrap_or(0) as i64;
        let j = ((i + delta) % n + n) % n;
        let id = w.tabs[j as usize].id;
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
        let incognito = self.kind_of_tab(id) == WinKind::Incognito;
        let url = match self.tab_mut(id) {
            Some(t) => {
                t.title = title.clone();
                t.url.clone()
            }
            None => return,
        };
        if is_web(&url) && !incognito {
            self.store.history.set_title(&url, &title);
            self.store.history_dirty = true;
        }
        self.push_tab(id);
    }

    pub fn on_tab_load(&mut self, id: u64, finished: bool, url: String) {
        let incognito = self.kind_of_tab(id) == WinKind::Incognito;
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
        if finished && is_web(&url) && !incognito {
            self.store.history.visit(&url, &title);
            self.store.history_dirty = true;
            if self.tick % 5 == 0 {
                self.jump_dirty = true;
            }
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
        if url.starts_with("http") {
            if let Some(wv) = self.tab(id).and_then(|t| t.wv.as_ref()) {
                passwords::inject_tab(wv, id);
            }
        }
        let Some(t) = self.tab_mut(id) else { return };
        t.loading = true;
        if !url.starts_with("about:") {
            let same_page = strip_hash(&t.url) == strip_hash(&url);
            if !same_page {
                t.media.clear();
                t.favicon.clear();
                t.pw = None;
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
        let Some(win) = self.win_of_tab(id) else { return };
        let w = self.win_mut(win).unwrap();
        if on {
            w.fs_mode = Some(FsMode::Element(id));
            w.window.set_fullscreen(Some(Fullscreen::Borderless(None)));
        } else if matches!(w.fs_mode, Some(FsMode::Element(_))) {
            w.fs_mode = None;
            w.window.set_fullscreen(None);
        }
        self.hide_popups();
        self.layout_win(win);
    }

    pub fn toggle_browser_fullscreen(&mut self) {
        let win = self.cur_id();
        let w = self.win_mut(win).unwrap();
        if w.fs_mode.is_some() {
            w.fs_mode = None;
            w.window.set_fullscreen(None);
        } else {
            w.fs_mode = Some(FsMode::Browser);
            w.window.set_fullscreen(Some(Fullscreen::Borderless(None)));
        }
        self.layout_win(win);
    }

    // ------------------------------------------------------------ actions

    pub fn on_action(&mut self, action: &str, src: Src) {
        let a = self.active();
        match action {
            "new_tab" => {
                let w = self.cur_id();
                self.new_tab_in(w, None, true, None);
            }
            "new_window" => self.request_window(WinKind::Normal, vec![]),
            "new_incognito" => self.request_window(WinKind::Incognito, vec![]),
            "new_mobile" => self.request_window(WinKind::Mobile, vec![]),
            "close_window" => {
                let w = self.cur_id();
                self.close_window(w)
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
                if let Some(t) = self.cw().tabs.last() {
                    let id = t.id;
                    self.activate(id)
                }
            }
            s if s.starts_with("tab_") => {
                if let Ok(n) = s[4..].parse::<usize>() {
                    if let Some(t) = self.cw().tabs.get(n - 1) {
                        let id = t.id;
                        self.activate(id);
                    }
                }
            }
            "focus_address" => {
                let _ = self.cw().ui.focus();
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
            "passwords" => self.open_page("passwords"),
            "settings" => self.open_page("settings"),
            "themes" => {
                let url = format!("{ORIGIN}/settings");
                let existing = self.cw().tabs.iter().find(|t| t.url.starts_with(&url)).map(|t| t.id);
                match existing {
                    Some(id) => {
                        self.activate(id);
                        self.pages_send("goto_section", json!("theme"));
                    }
                    None => self.open_page("settings#theme"),
                }
            }
            "about" => self.open_page("about"),
            "update_restart" => self.update_restart(),
            "restart_browser" => {
                self.relaunch = true;
                self.exiting = true;
            }
            "set_default" => {
                self.set_default_browser();
            }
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
            // RUB's own task manager: RUB + engine memory in one place, per tab.
            "task_manager" => self.open_page("task"),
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
                let cur = theme_code(&self.store.settings.theme, &self.cw().window);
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
                self.jump_dirty = true;
                self.toast("info", json!({ "text": "cleared" }));
            }
            "quit" => self.exiting = true,
            _ => {}
        }
    }

    pub fn win_action(&mut self, win: u64, action: &str, dir: &str) {
        let Some(w) = self.win(win) else { return };
        match action {
            "min" => w.window.set_minimized(true),
            "max" => {
                let m = w.window.is_maximized();
                w.window.set_maximized(!m);
            }
            "close" => self.close_window(win),
            "drag" => {
                let _ = w.window.drag_window();
            }
            "resize" => {
                if w.window.is_maximized() {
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
                let _ = w.window.drag_resize_window(d);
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
        let old = self.store.settings.clone();
        if let Ok(s) = serde_json::from_value(cur) {
            self.store.settings = s;
        }
        self.store.save_settings();
        let s = self.store.settings.clone();
        if s.theme != old.theme {
            let code = theme_code(&s.theme, &self.cw().window);
            if let Some(c) = ctx() {
                c.dark.set(code);
            }
            let th = hooks::theme_of(code);
            for w in &self.wins {
                hooks::set_theme(&w.ui, th);
                for t in &w.tabs {
                    if let Some(wv) = &t.wv {
                        hooks::set_theme(wv, hooks::theme_of(code));
                    }
                }
            }
            if let Some(wv) = &self.popup.wv {
                hooks::set_theme(wv, hooks::theme_of(code));
            }
        }
        if s.theme != old.theme || s.ui != old.ui {
            let code = ctx().map(|c| c.dark.get()).unwrap_or(1);
            for w in &self.wins {
                let bg = Self::ui_bg(&self.store, code, w.kind);
                let _ = w.ui.set_background_color(bg);
            }
            let ids: Vec<u64> = self.wins.iter().map(|w| w.id).collect();
            for id in ids {
                self.apply_window_chrome(id);
            }
        }
        if s.language != old.language {
            if let Ok(mut l) = self.proto.lang.lock() {
                *l = s.language.clone();
            }
            self.jump_dirty = true;
        }
        if s.ytdlp_path != old.ytdlp_path {
            self.tools.ytdlp = util::resolve_tool(&s.ytdlp_path, "yt-dlp");
        }
        if s.ffmpeg_path != old.ffmpeg_path {
            self.tools.ffmpeg = util::resolve_tool(&s.ffmpeg_path, "ffmpeg");
        }
        self.sync_dl_prefs();
        if s.show_bookmark_bar != old.show_bookmark_bar || s.heights() != old.heights() {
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
