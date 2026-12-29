//! Browser core: windows, tabs, layout, actions.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tao::dpi::{LogicalPosition, LogicalSize, PhysicalPosition};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoop, EventLoopWindowTarget};
#[cfg(windows)]
use tao::platform::windows::WindowBuilderExtWindows;
use tao::window::{Fullscreen, ResizeDirection, Window, WindowBuilder};
use wry::{Rect, WebContext, WebView};

use crate::hooks::{self, Ctx, Proxy, Src, UserEvent, WinKind, build_tab, ctx, next_tab_id};
use crate::popup::PopupWin;
use crate::protocol::{self, ORIGIN, ProtoCtx};
use crate::store::{BmNode, ClosedItem, SessionTab, SessionWin, Store};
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
    #[cfg(windows)]
    pub last_sleep_check: Option<Instant>,
    pub suspended: bool,
    memory_low: bool,
    pub media: Vec<media::MediaItem>,
    pub zoom: f64,
    zoom_site: Option<String>,
    pub opener: Option<u64>,
    pub pinned: bool,
    pub ads_blocked: u32,
    pub tr_state: String,
    pub tr_error: String,
    pub tr_engine: String,
    pub tr_target: String,
    pub tr_token: String,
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
            #[cfg(windows)]
            last_sleep_check: None,
            suspended: false,
            memory_low: false,
            media: vec![],
            zoom: 1.0,
            zoom_site: None,
            opener: None,
            pinned: false,
            ads_blocked: 0,
            tr_state: String::new(),
            tr_error: String::new(),
            tr_engine: String::new(),
            tr_target: String::new(),
            tr_token: String::new(),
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
    /// Tabs in the last full list sent to the strip.
    ui_tabs: Vec<u64>,
    pub tabs: Vec<Tab>,
    pub active: u64,
    pub fs_mode: Option<FsMode>,
    pub maximized: bool,
    #[cfg(windows)]
    pub web_app: Option<crate::webapp::WebApp>,
}

impl Win {
    fn session_snapshot(&self) -> SessionWin {
        let mut session = SessionWin { maximized: self.window.is_maximized(), ..Default::default() };
        for tab in self.tabs.iter().filter(|tab| !tab.url.is_empty() && !tab.url.starts_with("about:")) {
            if tab.id == self.active {
                session.active = session.tabs.len();
            }
            session.tabs.push(SessionTab { url: tab.url.clone(), title: tab.title.clone(), pinned: tab.pinned });
        }
        if !session.maximized && self.fs_mode.is_none() {
            let scale = self.window.scale_factor();
            let size = self.window.inner_size().to_logical::<f64>(scale);
            session.width = size.width;
            session.height = size.height;
            if let Ok(point) = self.window.outer_position() {
                let point = point.to_logical::<f64>(scale);
                session.x = point.x;
                session.y = point.y;
                session.has_pos = true;
            }
        }
        session
    }
}

/// A window waiting to be created on the event loop (needs the window target).
pub struct PendingWin {
    pub kind: WinKind,
    pub urls: Vec<String>,
    pub session: Option<SessionWin>,
    pub adopt_tab: Option<u64>,
    pub position: Option<PhysicalPosition<i32>>,
    #[cfg(windows)]
    pub web_app: Option<crate::webapp::WebApp>,
}

struct TabDrag {
    source: u64,
    tab: u64,
    sequence: u64,
    start: (f64, f64),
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
    pub closed: Vec<ClosedItem>,
    tab_drag: Option<TabDrag>,
    drag_hover_win: Option<u64>,
    pub find_query: String,
    pub find_case: bool,
    pub find_tab: Option<u64>,
    pub pending_bm_import: Option<crate::store::ImportedBookmarks>,
    pub store: Store,
    pub proxy: Proxy,
    pub proto: Arc<ProtoCtx>,
    pub env: hooks::Env,
    pub dl_ops: HashMap<u64, hooks::DlOp>,
    /// Tab whose webview runs each engine download.
    #[cfg(windows)]
    pub dl_tabs: HashMap<u64, u64>,
    /// Webviews of closed tabs, kept hidden until their downloads end.
    #[cfg(windows)]
    pub dl_parked: Vec<(u64, WebView)>,
    pub dl_cancel: HashMap<u64, Arc<AtomicBool>>,
    pub dl_stats: HashMap<u64, crate::downloads::DlStat>,
    pub dl_last_push: Instant,
    pub omni_seq: u64,
    /// Text and completions last shown in the address bar list.
    pub omni_last: (String, Vec<String>),
    /// Window whose address bar had the focus when another app came to the front.
    #[cfg(windows)]
    pub address_left: Option<u64>,
    #[cfg(windows)]
    pub ext_workers_checked: bool,
    pub tick: u64,
    pub exiting: bool,
    pub ext_cache: Vec<extensions::ExtState>,
    pub tools: Tools,
    pub session_dirty: bool,
    pub jump_dirty: bool,
    ads_counted: bool,
    #[cfg(windows)]
    pub(crate) spare_tab: crate::spare_tab::SpareTab,
    /// Restart RUB after shutting down (settings that need a new engine).
    pub relaunch: bool,
    shut_down: bool,
    pub pw: passwords::PwState,
    #[cfg(windows)]
    pub filter_updates: crate::filter_updates::FilterUpdates,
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
    #[cfg(windows)]
    pub web_app: Option<crate::webapp::WebApp>,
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
            #[cfg(windows)]
            s if s.starts_with("--web-app=") => {
                if let Some(app) = crate::webapp::launch(&s["--web-app=".len()..]) {
                    l.kind = Some(WinKind::WebApp);
                    l.targets = vec![app.start.clone()];
                    l.web_app = Some(app);
                    break;
                }
            }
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
    #[cfg(windows)]
    web_app: Option<&'a crate::webapp::WebApp>,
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
        WinKind::WebApp => "RUB 웹 앱",
    };
    let icon = crate::icon::window_icon_for(p.kind);
    #[cfg(windows)]
    let (title, icon) = match p.web_app {
        Some(app) => (app.name.as_str(), app.window_icon().unwrap_or(icon)),
        None => (title, icon),
    };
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
    // Position: saved (if visible on a connected monitor), cascaded from current window, or centered.
    let mut pos = match (p.session, p.near) {
        (Some(s), _) if s.has_pos => Some((s.x, s.y)),
        (_, Some((x, y))) => Some((x + 32.0, y + 32.0)),
        _ => None,
    };
    if let Some((x, y)) = pos {
        let on_any_monitor = window.available_monitors().any(|m| {
            let s = m.scale_factor();
            let mp = m.position().to_logical::<f64>(s);
            let ms = m.size().to_logical::<f64>(s);
            x + w > mp.x + 60.0 && x < mp.x + ms.width - 60.0 && y + 40.0 > mp.y && y < mp.y + ms.height - 40.0
        });
        if !on_any_monitor {
            pos = None;
        }
    }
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
    #[cfg(windows)]
    if let Some(app) = p.web_app {
        app.apply_window_identity(hwnd);
    }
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
        ui_tabs: vec![],
        fs_mode: None,
        maximized: p.session.map(|s| s.maximized).unwrap_or(false),
        #[cfg(windows)]
        web_app: p.web_app.cloned(),
    }
}

const WEB_APP_BAR: f64 = 38.0;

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
        #[cfg(windows)]
        let filter_updates = crate::filter_updates::FilterUpdates::new(&store.dir);
        #[cfg(windows)]
        if store.settings.ad_blocking {
            crate::adblock_win::compile_in_background();
        }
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
        for flag in store.settings.proxy_browser_args() {
            args.push(' ');
            args.push_str(&flag);
        }
        if let Ok(port) = std::env::var("RUB_DEBUG_PORT") {
            args.push_str(&format!(" --remote-debugging-port={port}"));
        }
        if std::env::var_os("RUB_MUTE_AUDIO").is_some() {
            args.push_str(" --mute-audio");
        }

        // A throwaway window is not needed: the first browser window creates the environment.
        let tmp_theme = {
            let probe = WindowBuilder::new().with_visible(false).build(event_loop).expect("probe");
            let c = theme_code(&store.settings.theme, &probe);
            drop(probe);
            c
        };
        let (th, tt, tb) = store.settings.heights();
        let first_kind = launch.kind.unwrap_or(WinKind::Normal);
        let top = if first_kind == WinKind::WebApp { WEB_APP_BAR } else { th + tt + if store.settings.show_bookmark_bar { tb } else { 0.0 } };
        let bg = Self::ui_bg(&store, tmp_theme, WinKind::Normal);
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
            WinParams { id: 1, kind: first_kind, session: first_session.as_ref(), near: None, proxy: &proxy, proto: &proto, tcode: tmp_theme, top, bg,
                #[cfg(windows)]
                web_app: launch.web_app.as_ref(),
            },
            first,
            None,
            store.settings.hw_accel,
        );
        let env = hooks::env_of(&win.ui);
        if let Some(ua) = hooks::user_agent_of(&win.ui) {
            let _ = util::USER_AGENT.set(ua);
        }
        let c = std::rc::Rc::new(Ctx {
            env: env.clone(),
            proxy: proxy.clone(),
            proto: proto.clone(),
            dark: std::cell::Cell::new(tmp_theme),
            #[cfg(windows)]
            ad_blocking: std::rc::Rc::new(std::cell::Cell::new(store.settings.ad_blocking)),
            #[cfg(windows)]
            adblock_allowlist: std::rc::Rc::new(std::cell::RefCell::new(
                store.settings.adblock_allowlist.iter().map(|h| crate::adblock_win::normalize_host(h)).collect(),
            )),
            #[cfg(windows)]
            adblock_custom_rules: std::rc::Rc::new(std::cell::RefCell::new(
                store.settings.adblock_custom_rules.iter().map(|(h, v)| (crate::adblock_win::normalize_host(h), v.clone())).collect(),
            )),
            #[cfg(windows)]
            mouse_gestures: std::cell::Cell::new(store.settings.mouse_gestures),
        });
        hooks::CTX.with(|x| *x.borrow_mut() = Some(c));

        let popup = PopupWin::new(event_loop, win.hwnd, "popup");
        let ext_popup = PopupWin::new(event_loop, win.hwnd, "ext");
        let mut closed = store.load_closed();
        // The last explicitly closed normal window can also be restored by startup settings.
        if restore && matches!(closed.last(), Some(ClosedItem::Window { window, kind: WinKind::Normal, last: true })
            if first_session.as_ref() == Some(window))
        {
            closed.pop();
            store.save_closed(&closed);
        }
        let tools = Tools {
            ytdlp: util::resolve_tool(&store.settings.ytdlp_path, "yt-dlp"),
            ffmpeg: util::resolve_tool(&store.settings.ffmpeg_path, "ffmpeg"),
        };

        let mut app = App {
            #[cfg(windows)]
            filter_updates,
            wins: vec![win],
            cur: 1,
            next_win: 2,
            pending_wins: vec![],
            #[cfg(windows)]
            _web_context: web_context,
            popup,
            ext_popup,
            popup_win: 1,
            closed,
            tab_drag: None,
            drag_hover_win: None,
            find_query: String::new(),
            find_case: false,
            find_tab: None,
            pending_bm_import: None,
            store,
            proxy: proxy.clone(),
            proto,
            env,
            dl_ops: HashMap::new(),
            #[cfg(windows)]
            dl_tabs: HashMap::new(),
            #[cfg(windows)]
            dl_parked: vec![],
            dl_cancel: HashMap::new(),
            dl_stats: HashMap::new(),
            dl_last_push: Instant::now(),
            omni_seq: 0,
            omni_last: Default::default(),
            #[cfg(windows)]
            address_left: None,
            #[cfg(windows)]
            ext_workers_checked: false,
            tick: 0,
            exiting: false,
            ext_cache: vec![],
            tools,
            session_dirty: false,
            jump_dirty: true,
            ads_counted: false,
            #[cfg(windows)]
            spare_tab: Default::default(),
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
                app.pending_wins.push(PendingWin { kind: WinKind::Normal, urls: vec![], session: Some(sw.clone()), adopt_tab: None, position: None,
                    #[cfg(windows)]
                    web_app: None,
                });
            }
        }
        crate::popup::install_foreground_hook(&proxy);
        app.sync_dl_prefs();
        // Keep the browser registration pointing at this exe.
        if std::env::var_os("RUB_DATA_DIR").is_none() && defaultbrowser::is_registered() {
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
            let mut t = Tab::new(id, protocol::from_saved(&st.url), st.title.clone(), None);
            t.loading = false;
            t.pinned = st.pinned;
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
        self.pending_wins.push(PendingWin { kind, urls, session: None, adopt_tab: None, position: None,
            #[cfg(windows)]
            web_app: None,
        });
    }

    pub fn begin_tab_drag(&mut self, source: u64, tab: u64, sequence: u64, x: f64, y: f64) {
        if self.win_of_tab(tab) != Some(source) {
            return;
        }
        self.clear_tab_drag_hover();
        self.tab_drag = Some(TabDrag { source, tab, sequence, start: (x, y) });
        #[cfg(windows)]
        if let (Some(w), Some(t)) = (self.win(source), self.tab(tab)) {
            if let Ok(origin) = w.window.inner_position() {
                let scale = w.window.scale_factor();
                let width = w.window.inner_size().to_logical::<f64>(scale).width;
                let strip_height = self.store.settings.heights().0;
                let title = if t.title.is_empty() { protocol::to_display(&t.url) } else { t.title.clone() };
                let dark = ctx().is_some_and(|c| c.dark.get() == 2);
                hooks::watch_tab_release(&self.proxy, source, sequence, origin, strip_height, width, scale, title, dark);
            }
        }
    }

    #[cfg(windows)]
    pub fn on_tab_drag_hover(&mut self, source: u64, sequence: u64, point: PhysicalPosition<i32>) {
        let Some(drag) = &self.tab_drag else { return };
        if drag.source != source || drag.sequence != sequence {
            return;
        }
        let Some(source_kind) = self.win(source).map(|w| w.kind) else { return };
        let strip_height = self.store.settings.heights().0;
        let hit = self.tab_strip_at(point, source, source_kind, strip_height);
        match hit {
            Some((target, x)) => {
                if self.drag_hover_win != Some(target) {
                    self.clear_tab_drag_hover();
                    self.drag_hover_win = Some(target);
                }
                self.ui_send_to(target, "tab_drag_indicator", json!({ "x": x }));
            }
            None => self.clear_tab_drag_hover(),
        }
    }

    fn clear_tab_drag_hover(&mut self) {
        if let Some(prev) = self.drag_hover_win.take() {
            self.ui_send_to(prev, "tab_drag_indicator", json!({ "x": Value::Null }));
        }
    }

    pub fn finish_tab_drag(&mut self, source: u64, sequence: u64, x: f64, y: f64, index: usize) {
        let Some(drag) = self.take_tab_drag(source, sequence) else { return };
        let screen = self.win(source).and_then(|w| {
            let origin = w.window.inner_position().ok()?;
            let scale = w.window.scale_factor();
            Some(PhysicalPosition::new(
                origin.x.saturating_add((x * scale).round() as i32),
                origin.y.saturating_add((y * scale).round() as i32),
            ))
        });
        self.drop_tab(drag, x, y, screen, Some(index));
    }

    #[cfg(windows)]
    pub fn finish_native_tab_drag(&mut self, source: u64, sequence: u64, point: Option<PhysicalPosition<i32>>) {
        let Some(drag) = self.take_tab_drag(source, sequence) else { return };
        self.ui_send_to(source, "tab_drag_clear", json!({}));
        let (Some(point), Some(w)) = (point, self.win(source)) else { return };
        let Ok(origin) = w.window.inner_position() else { return };
        let scale = w.window.scale_factor();
        let x = (f64::from(point.x) - f64::from(origin.x)) / scale;
        let y = (f64::from(point.y) - f64::from(origin.y)) / scale;
        self.drop_tab(drag, x, y, Some(point), None);
    }

    fn take_tab_drag(&mut self, source: u64, sequence: u64) -> Option<TabDrag> {
        let drag = self.tab_drag.as_ref()?;
        if drag.source != source || drag.sequence != sequence {
            return None;
        }
        self.clear_tab_drag_hover();
        self.tab_drag.take().filter(|drag| self.win_of_tab(drag.tab) == Some(source))
    }

    fn drop_tab(&mut self, drag: TabDrag, x: f64, y: f64, point: Option<PhysicalPosition<i32>>, index: Option<usize>) {
        let Some(source) = self.win(drag.source) else { return };
        let source_kind = source.kind;
        let sole_tab = source.tabs.len() <= 1;
        if (x - drag.start.0).hypot(y - drag.start.1) < 6.0 {
            if source.active != drag.tab {
                self.activate(drag.tab);
            }
            return;
        }
        let strip_height = self.store.settings.heights().0;
        let width = source.window.inner_size().to_logical::<f64>(source.window.scale_factor()).width;
        if let Some((target, target_x)) = point.and_then(|point| self.tab_strip_at(point, drag.source, source_kind, strip_height)) {
            self.drop_tab_in_strip(drag, target, target_x);
        } else if x < -24.0 || x > width + 24.0 || y < -24.0 || y > strip_height + 26.0 {
            if sole_tab {
                // Dragging the only tab onto empty desktop moves this window instead of recreating it.
                if let Some(pos) = self.detach_position_for(drag.source, (x, y)) {
                    if let Some(w) = self.win(drag.source) {
                        if w.window.is_maximized() {
                            w.window.set_maximized(false);
                        }
                        w.window.set_outer_position(pos);
                        w.window.set_focus();
                    }
                }
            } else {
                self.detach_tab(drag.tab, Some((x, y)));
            }
        } else if let Some(index) = index {
            self.move_tab(drag.tab, index);
            self.activate(drag.tab);
        } else {
            let target = drag.source;
            self.drop_tab_in_strip(drag, target, x);
        }
    }

    fn tab_strip_at(&self, point: PhysicalPosition<i32>, source: u64, source_kind: WinKind, height: f64) -> Option<(u64, f64)> {
        #[cfg(windows)]
        let root = hooks::root_at(point);
        self.wins.iter().rev().find_map(|w| {
            if w.id == source || w.kind != source_kind || !w.ui_ready || w.fs_mode.is_some() || w.window.is_minimized() {
                return None;
            }
            #[cfg(windows)]
            if w.hwnd != root {
                return None;
            }
            let origin = w.window.inner_position().ok()?;
            let scale = w.window.scale_factor();
            let x = (f64::from(point.x) - f64::from(origin.x)) / scale;
            let y = (f64::from(point.y) - f64::from(origin.y)) / scale;
            let width = w.window.inner_size().to_logical::<f64>(scale).width;
            (x >= 0.0 && x < width && y >= 0.0 && y < height + 14.0).then_some((w.id, x))
        })
    }

    fn detach_position_for(&self, win_id: u64, (x, y): (f64, f64)) -> Option<PhysicalPosition<i32>> {
        let window = self.win(win_id)?;
        let origin = window.window.inner_position().ok()?;
        let scale = window.window.scale_factor();
        let cursor = PhysicalPosition::new(
            origin.x.saturating_add((x * scale).round() as i32),
            origin.y.saturating_add((y * scale).round() as i32),
        );
        let monitor = window
            .window
            .available_monitors()
            .find(|monitor| {
                let pos = monitor.position();
                let size = monitor.size();
                cursor.x >= pos.x
                    && cursor.y >= pos.y
                    && i64::from(cursor.x) < i64::from(pos.x) + i64::from(size.width)
                    && i64::from(cursor.y) < i64::from(pos.y) + i64::from(size.height)
            })
            .or_else(|| window.window.current_monitor());
        let (min_x, min_y) = monitor.map(|m| (m.position().x, m.position().y)).unwrap_or((i32::MIN, i32::MIN));
        Some(PhysicalPosition::new(
            cursor.x.saturating_sub((75.0 * scale) as i32).max(min_x),
            cursor.y.saturating_sub((18.0 * scale) as i32).max(min_y),
        ))
    }

    fn drop_tab_in_strip(&mut self, drag: TabDrag, target: u64, x: f64) {
        let Some(w) = self.win(target) else { return };
        let proxy = self.proxy.clone();
        let script = format!("window.BRRR?.tabDropIndex?.({x}, {})", if target == drag.source { drag.tab } else { 0 });
        let _ = w.ui.evaluate_script_with_callback(&script, move |value| {
            let index = value.parse().unwrap_or(usize::MAX);
            hooks::run(&proxy, move |app| {
                if app.win_of_tab(drag.tab) != Some(drag.source) {
                    return;
                }
                if target == drag.source {
                    app.move_tab(drag.tab, index);
                    app.activate(drag.tab);
                } else if app.move_tab_to_window(drag.tab, target, index) {
                    app.cw().window.set_focus();
                }
            });
        });
    }

    pub fn detach_tab(&mut self, tab: u64, point: Option<(f64, f64)>) {
        let Some(win_id) = self.win_of_tab(tab) else { return };
        let Some(kind) = self.win(win_id).map(|w| w.kind) else { return };
        let position = point.and_then(|pt| self.detach_position_for(win_id, pt));
        self.pending_wins.push(PendingWin {
            kind, urls: vec![], session: None, adopt_tab: Some(tab), position,
            #[cfg(windows)]
            web_app: None,
        });
    }

    #[cfg(windows)]
    pub fn request_web_app(&mut self, app: crate::webapp::WebApp) {
        if let Some(open) = self.wins.iter().find(|w| w.web_app.as_ref().is_some_and(|a| a.id == app.id)) {
            if open.window.is_minimized() {
                open.window.set_minimized(false);
            }
            open.window.set_focus();
            return;
        }
        if self.pending_wins.iter().any(|w| w.web_app.as_ref().is_some_and(|a| a.id == app.id)) {
            return;
        }
        let app = crate::webapp::ensure_shell_shortcuts(&self.store.dir, app);
        self.pending_wins.push(PendingWin { kind: WinKind::WebApp, urls: vec![app.start.clone()],
            session: None, adopt_tab: None, position: None, web_app: Some(app) });
    }

    pub fn open_in_browser(&mut self, url: Option<String>) {
        let normal = self.wins.iter().find(|window| window.kind == WinKind::Normal).map(|window| window.id);
        if let Some(win) = normal {
            self.new_tab_in(win, url.as_deref(), true, None);
            if let Some(window) = self.win(win) {
                if window.window.is_minimized() { window.window.set_minimized(false); }
                window.window.set_focus();
            }
        } else {
            self.request_window(WinKind::Normal, url.into_iter().collect());
        }
    }

    fn create_pending(&mut self, target: &EventLoopWindowTarget<UserEvent>) {
        while !self.pending_wins.is_empty() {
            let req = self.pending_wins.remove(0);
            let id = self.next_win;
            self.next_win += 1;
            let tcode = ctx().map(|c| c.dark.get()).unwrap_or(1);
            let (th, tt, tb) = self.store.settings.heights();
            let top = if req.kind == WinKind::WebApp { WEB_APP_BAR } else { th + tt + if self.store.settings.show_bookmark_bar { tb } else { 0.0 } };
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
                WinParams { id, kind: req.kind, session: req.session.as_ref(), near: if req.session.is_some() { None } else { near }, proxy: &self.proxy, proto: &self.proto, tcode, top, bg,
                    #[cfg(windows)]
                    web_app: req.web_app.as_ref(),
                },
                None,
                Some(&self.env),
                self.store.settings.hw_accel,
            );
            if let Some(position) = req.position {
                win.window.set_outer_position(position);
            }
            self.wins.push(win);
            self.cur = id;
            self.apply_window_chrome(id);
            if let Some(tab) = req.adopt_tab {
                if !self.move_tab_to_window(tab, id, usize::MAX) {
                    self.close_window(id);
                    continue;
                }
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
        crate::disk_writer::flush();
        crate::jumplist::update_now(self);
        crate::instance::cleanup();
        self.update.finish(self.store.settings.auto_update, self.relaunch);
    }

    pub fn save_session(&mut self) {
        let windows: Vec<_> = self.wins.iter().filter(|w| w.kind == WinKind::Normal)
            .map(Win::session_snapshot).collect();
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
        if std::mem::take(&mut self.ads_counted) {
            self.push_tab(self.active());
        }
        self.poll_downloads();
        if self.tick % 30 == 0 {
            self.sleep_tabs();
            self.trim_background_tabs();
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
        #[cfg(windows)]
        {
            self.tick_filter_updates();
            self.tick_spare();
        }
        self.update_tick();
        if self.tick == 8 {
            self.maybe_ask_default();
        }
    }

    #[cfg(windows)]
    fn tick_filter_updates(&mut self) {
        let enabled = self.store.settings.ad_blocking;
        let generation = crate::adblock_win::generation();
        if !self.filter_updates.tick(enabled) {
            return;
        }
        if generation != crate::adblock_win::generation() {
            if let Some(c) = ctx() {
                let allowed = c.adblock_allowlist.borrow();
                for tab in self.wins.iter().flat_map(|w| &w.tabs) {
                    if let Some(wv) = &tab.wv {
                        crate::adblock_win::apply_cosmetic_css(wv, &tab.url, enabled, &allowed);
                    }
                }
            }
        }
        self.push_filter_status();
    }

    #[cfg(windows)]
    pub fn push_filter_status(&mut self) {
        if self.popup.kind == "site_info" {
            self.popup_eval(&format!("P.filterStatus({})", self.filter_updates.status()));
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

    #[cfg(not(windows))]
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
        if self.win(win).is_some_and(|w| w.kind == WinKind::WebApp) {
            return WEB_APP_BAR;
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

    pub fn focus_address(&self, win: u64) {
        if let Some(w) = self.win(win).filter(|w| w.ui_ready) {
            let _ = w.ui.focus();
            self.ui_send_to(win, "focus_address", json!({}));
        }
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
    fn web_app_scope(&self, win: u64) -> Option<String> {
        #[cfg(windows)]
        { self.win(win).and_then(|window| window.web_app.as_ref()).map(|app| app.scope().to_owned()) }
        #[cfg(not(windows))]
        { let _ = win; None }
    }

    pub fn tab_json(&self, t: &Tab) -> Value {
        let internal = protocol::is_internal(&t.url);
        #[cfg(windows)]
        let adblock_site = adblock_site(&t.url);
        #[cfg(not(windows))]
        let adblock_site: Option<String> = None;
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
            "pinned": t.pinned,
            "adsBlocked": t.ads_blocked,
            "adblockAllowed": self.is_site_adblock_allowed(&t.url),
            "translate": t.tr_state,
            "sleeping": t.suspended || t.wv.is_none(),
            "internal": internal,
            "newtab": newtab,
            "media": media::tab_media_count(&t.media, &t.url, &t.title),
            "back": t.can_back,
            "fwd": t.can_fwd,
            "zoom": t.zoom,
            "bookmarked": self.store.bookmarks.find_url(&t.url).is_some(),
            "secure": t.url.starts_with("https://"),
            "adblockSite": adblock_site,
            "store": extensions::store_kind(&t.url),
            "pw": t.pw.as_ref().map(|p| p.2).unwrap_or(0),
            "pwPending": self.pw.pending.as_ref().map(|p| p.tab == t.id).unwrap_or(false),
        })
    }

    pub fn push_tabs_win(&mut self, win: u64) {
        let Some(w) = self.win(win) else { return };
        let tabs: Vec<Value> = w.tabs.iter().map(|t| self.tab_json(t)).collect();
        let active = w.active;
        let ids = w.tabs.iter().map(|t| t.id).collect();
        self.ui_send_to(win, "tabs", json!({ "tabs": tabs, "active": active }));
        if let Some(w) = self.win_mut(win) {
            // Messages before the strip is ready are lost, so they do not count.
            w.ui_tabs = if w.ui_ready { ids } else { vec![] };
        }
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
        #[cfg(windows)]
        let web_app = w.and_then(|window| window.web_app.as_ref()).map(|app| json!({"name": app.name, "icon": app.title_icon()}));
        #[cfg(not(windows))]
        let web_app: Option<Value> = None;
        json!({
            "lang": s.language,
            "theme": s.theme,
            "ui": s.ui,
            "showBookmarkBar": s.show_bookmark_bar && w.is_some_and(|w| w.kind != WinKind::WebApp),
            "searchEngine": s.search_engine,
            "adblockEnabled": s.ad_blocking,
            "maximized": w.map(|w| w.window.is_maximized()).unwrap_or(false),
            "kind": w.map(|w| w.kind.as_str()).unwrap_or("normal"),
            "webApp": web_app,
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
            if host_only.starts_with('[') && host_only.contains(']') {
                return format!("http://{t}");
            }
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
        if self.win(win).is_some_and(|w| w.kind == WinKind::WebApp && !w.tabs.is_empty()) {
            self.open_in_browser(url.map(str::to_owned));
            return 0;
        }
        let focus_address = url.is_none() && activate;
        let id = next_tab_id();
        let url = url.map(|u| self.resolve_input(u)).unwrap_or_else(|| {
            #[cfg(windows)]
            if self.win(win).is_some_and(|w| w.kind == WinKind::Normal) {
                if let Some(page) = extensions::profile_newtab(&self.store.dir.join("extensions"), &mut self.store.exts.items, &self.ext_cache) {
                    return page;
                }
            }
            NEWTAB.to_string()
        });
        if let Some(p) = util::path_from_file_url(&url) {
            if docview::is_convertible(&util::ext_of(&p.to_string_lossy())) {
                let vurl = viewer_url(&p);
                return self.insert_tab(win, id, vurl, activate, opener);
            }
        }
        let id = self.insert_tab(win, id, url, activate, opener);
        if focus_address && id != 0 {
            self.focus_address(win);
        }
        id
    }

    fn insert_tab(&mut self, win: u64, id: u64, url: String, activate: bool, opener: Option<u64>) -> u64 {
        let r = self.content_rect_of(win);
        let Some((hwnd, kind)) = self.win(win).map(|w| (w.hwnd, w.kind)) else { return 0 };
        #[cfg(windows)]
        let spare = self.take_spare(kind, hwnd);
        #[cfg(not(windows))]
        let spare: Option<(u64, WebView)> = None;
        let (id, wv) = match spare {
            Some((spare_id, wv)) => {
                let _ = wv.set_bounds(r);
                let _ = wv.load_url(&url);
                (spare_id, Some(wv))
            }
            // `activate` shows the tab in the strip first and then builds its webview.
            None if activate => (id, None),
            None => (id, ctx().and_then(|c| build_tab(&c, id, Some(&url), r, false, hwnd, kind, self.web_app_scope(win)).ok())),
        };
        let mut t = Tab::new(id, url, String::new(), wv);
        if !activate {
            t.hidden_since = Some(Instant::now());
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
        let pinned = w.tabs.iter().take_while(|t| t.pinned).count();
        let Some(o) = opener else { return w.tabs.len() };
        let Some(i) = w.tabs.iter().position(|t| t.id == o) else { return w.tabs.len() };
        // Keep tabs opened from the same tab in order, never inside the pinned section.
        let mut j = (i + 1).max(pinned);
        while j < w.tabs.len() && w.tabs[j].opener == Some(o) {
            j += 1;
        }
        j
    }

    pub fn adopt_tab(&mut self, id: u64, opener: u64, url: String, activate: bool) {
        let wv = hooks::ADOPT.with(|a| a.borrow_mut().remove(&id));
        let Some(wv) = wv else { return };
        let win = self.win_of_tab(opener).unwrap_or(self.cur_id());
        let bounds = self.content_rect_of(win);
        let mut t = Tab::new(id, url, String::new(), Some(wv));
        t.loading = true;
        t.opener = Some(opener);
        if !activate {
            t.hidden_since = Some(Instant::now());
            if let Some(wv) = &t.wv {
                let _ = wv.set_bounds(bounds);
                let _ = wv.set_visible(false);
            }
        }
        let idx = self.insert_index(win, Some(opener));
        if let Some(w) = self.win_mut(win) {
            w.tabs.insert(idx, t);
        }
        if activate {
            self.activate(id);
        } else {
            self.push_tabs_win(win);
        }
    }

    pub fn activate(&mut self, id: u64) {
        let Some(win) = self.win_of_tab(id) else { return };
        let prev_active = self.win(win).map(|w| w.active).unwrap_or(0);
        if prev_active != id && self.popup_win == win {
            self.hide_ext_popup();
        }
        if prev_active != id && self.popup.visible && self.popup.kind == "find" {
            self.hide_popup();
        }
        let r = self.content_rect_of(win);
        let Some((hwnd, kind)) = self.win(win).map(|w| (w.hwnd, w.kind)) else { return };
        let scope = self.web_app_scope(win);
        let w = self.win_mut(win).unwrap();
        let prev = w.active;
        w.active = id;
        let needs_build = w.tabs.iter().find(|t| t.id == id).map(|t| t.wv.is_none()).unwrap_or(false);
        if needs_build {
            let url = w.tabs.iter().find(|t| t.id == id).map(|t| t.url.clone()).unwrap_or_default();
            // Building takes a moment; the strip answers the click right away.
            self.push_active(win, prev, id);
            let wv = ctx().and_then(|c| build_tab(&c, id, Some(&url), r, true, hwnd, kind, scope).ok());
            if let Some(t) = self.tab_mut(id) {
                t.wv = wv;
                t.loading = true;
            }
        }
        if let Some(t) = self.tab_mut(id) {
            t.hidden_since = None;
            #[cfg(windows)]
            { t.last_sleep_check = None; }
            t.suspended = false;
            if let Some(wv) = &t.wv {
                let _ = wv.set_bounds(r);
                hooks::resume(wv);
                if std::mem::take(&mut t.memory_low) {
                    hooks::set_memory_low(wv, false);
                }
                let _ = wv.set_visible(true);
                let _ = wv.focus();
            }
        }
        // Hidden last, so the window never shows an empty area in between.
        if prev != id && let Some(t) = self.tab_mut(prev) {
            t.hidden_since = Some(Instant::now());
            if let Some(wv) = &t.wv {
                let _ = wv.set_visible(false);
            }
        }
        self.push_active(win, prev, id);
    }

    /// Tell the strip which tab is active; the whole list is sent only if it changed.
    fn push_active(&mut self, win: u64, prev: u64, id: u64) {
        let Some(w) = self.win(win) else { return };
        if !w.ui_tabs.iter().copied().eq(w.tabs.iter().map(|t| t.id)) {
            self.push_tabs_win(win);
            return;
        }
        let tabs: Vec<Value> = w.tabs.iter().filter(|t| t.id == prev || t.id == id).map(|t| self.tab_json(t)).collect();
        self.ui_send_to(win, "active", json!({ "tabs": tabs, "active": id }));
        self.session_dirty = true;
    }

    /// Trim tabs that stay in the background. Doing it on every switch would make
    /// going back to a recent tab reload its memory from disk.
    fn trim_background_tabs(&mut self) {
        for w in &mut self.wins {
            for t in w.tabs.iter_mut().filter(|t| t.id != w.active && !t.memory_low && !t.suspended && !t.loading) {
                if t.hidden_since.is_some_and(|at| at.elapsed() >= Duration::from_secs(120)) && let Some(wv) = &t.wv {
                    hooks::set_memory_low(wv, true);
                    t.memory_low = true;
                }
            }
        }
    }

    pub fn close_tab(&mut self, id: u64) {
        let Some(win) = self.win_of_tab(id) else { return };
        if self.find_tab == Some(id) && self.popup.visible && self.popup.kind == "find" {
            self.hide_popup();
        }
        let kind = self.win(win).map(|w| w.kind).unwrap_or(WinKind::Normal);
        let only_window = self.wins.len() == 1;
        let last_tab_snapshot = self.win(win).filter(|w| w.tabs.len() == 1).map(Win::session_snapshot);
        let w = self.win_mut(win).unwrap();
        let Some(i) = w.tabs.iter().position(|t| t.id == id) else { return };
        #[cfg_attr(not(windows), allow(unused_mut))]
        let mut t = w.tabs.remove(i);
        let remaining = w.tabs.len();
        let was_active = w.active == id;
        let next = if remaining > 0 { Some(w.tabs[i.min(remaining - 1)].id) } else { None };
        if was_active {
            w.active = 0;
        }
        let meaningful = !t.url.starts_with(NEWTAB) && !t.url.is_empty();
        if matches!(kind, WinKind::Normal | WinKind::Mobile) && meaningful {
            if remaining == 0 && only_window {
                if let Some(window) = last_tab_snapshot.filter(|s| !s.tabs.is_empty()) {
                    self.remember_closed(ClosedItem::Window { window, kind, last: true });
                }
            } else {
                let tab = SessionTab { url: t.url.clone(), title: t.title.clone(), pinned: t.pinned };
                self.remember_closed(ClosedItem::Tab { tab, kind, index: Some(i) });
            }
        }
        if let Some(wv) = &t.wv {
            let _ = wv.set_visible(false);
        }
        passwords::forget(id);
        hooks::forget_tab(id);
        if self.pw.pending.as_ref().map(|p| p.tab == id).unwrap_or(false) {
            self.pw.pending = None;
        }
        #[cfg(windows)]
        if let Some(wv) = t.wv.take() {
            self.park_downloads(id, wv, win);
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
        let Some(w) = self.win(win) else { return };
        let last = self.wins.len() == 1;
        let kind = w.kind;
        if matches!(kind, WinKind::Normal | WinKind::Mobile) && !w.tabs.is_empty() {
            let window = w.session_snapshot();
            let only_blank_newtab = window.tabs.len() == 1 && window.tabs[0].url.starts_with(NEWTAB);
            if !window.tabs.is_empty() && !only_blank_newtab {
                self.remember_closed(ClosedItem::Window { window, kind, last });
            }
        }
        if last {
            self.exiting = true;
            return;
        }
        if self.popup_win == win {
            self.hide_popups();
        }
        if let Some(w) = self.win(win) {
            w.window.set_visible(false);
        }
        // Popups are owned by a window; re-own them before it is destroyed.
        if let Some(i) = self.wins.iter().position(|w| w.id == win) {
            #[cfg_attr(not(windows), allow(unused_mut))]
            let mut w = self.wins.remove(i);
            for tab in &w.tabs {
                hooks::forget_tab(tab.id);
                passwords::forget(tab.id);
            }
            let next = self.wins[0].hwnd;
            #[cfg(windows)]
            {
                self.drop_spare();
                for tab in &mut w.tabs {
                    if let Some(wv) = tab.wv.take() {
                        self.park_downloads(tab.id, wv, win);
                    }
                }
                // Child webviews die with their parent window.
                for (id, wv) in &self.dl_parked {
                    hooks::reparent_tab(wv, *id, next);
                }
            }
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
    pub fn move_tab_to_window(&mut self, tab: u64, target: u64, index: usize) -> bool {
        let Some(src) = self.win_of_tab(tab) else { return false };
        if src == target {
            return false;
        }
        let Some((thwnd, kind)) = self.win(target).map(|w| (w.hwnd, w.kind)) else { return false };
        let w = self.win_mut(src).unwrap();
        if w.kind != kind {
            return false;
        }
        let Some(i) = w.tabs.iter().position(|t| t.id == tab) else { return false };
        let was_active = w.active == tab;
        if let Some(wv) = &w.tabs[i].wv {
            let _ = wv.set_visible(false);
            if !hooks::reparent_tab(wv, tab, thwnd) {
                let _ = wv.set_visible(was_active);
                return false;
            }
        }
        let mut t = w.tabs.remove(i);
        let src_empty = w.tabs.is_empty();
        let next = if !src_empty { Some(w.tabs[i.min(w.tabs.len() - 1)].id) } else { None };
        if was_active {
            w.active = 0;
        }
        t.opener = None;
        if let Some(tw) = self.win_mut(target) {
            let pinned_n = tw.tabs.iter().take_while(|x| x.pinned).count();
            let pos = if t.pinned {
                index.min(pinned_n)
            } else {
                index.clamp(pinned_n, tw.tabs.len())
            };
            tw.tabs.insert(pos, t);
        }
        self.cur = target;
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
        true
    }

    pub fn navigate(&mut self, id: u64, url: &str) {
        let url = if let Some(p) = util::path_from_file_url(url) {
            if docview::is_convertible(&util::ext_of(&p.to_string_lossy())) { viewer_url(&p) } else { url.to_string() }
        } else {
            url.to_string()
        };
        let Some(win) = self.win_of_tab(id) else { return };
        let scope = self.web_app_scope(win);
        #[cfg(windows)]
        if scope.as_ref().is_some_and(|scope| !crate::webapp::in_scope(scope, &url)) {
            self.open_in_browser(Some(url));
            return;
        }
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
                t.wv = ctx().and_then(|c| build_tab(&c, id, Some(&url), r, active, hwnd, kind, scope).ok());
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
        #[cfg(windows)]
        if let Some(app) = l.web_app {
            self.request_web_app(app);
            return;
        }
        match l.kind {
            Some(kind) => self.request_window(kind, l.targets),
            None if l.targets.is_empty() => self.request_window(WinKind::Normal, vec![]),
            None => {
                if self.cw().kind != WinKind::Normal {
                    if let Some(w) = self.wins.iter().rev().find(|w| w.kind == WinKind::Normal) {
                        self.cur = w.id;
                    } else {
                        self.request_window(WinKind::Normal, l.targets);
                        return;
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

    fn remember_closed(&mut self, item: ClosedItem) {
        self.closed.push(item);
        if self.closed.len() > 25 {
            self.closed.drain(..self.closed.len() - 25);
        }
        self.store.save_closed(&self.closed);
        self.jump_dirty = true;
    }

    pub fn clear_history(&mut self) {
        self.store.history.entries.clear();
        self.store.save_history();
        self.closed.clear();
        self.store.save_closed(&self.closed);
        self.jump_dirty = true;
    }

    pub fn reopen_tab(&mut self) {
        if self.cw().kind == WinKind::Incognito {
            return;
        }
        let Some(item) = self.closed.pop() else { return };
        self.restore_closed_item(item);
        self.store.save_closed(&self.closed);
        self.jump_dirty = true;
    }

    pub fn reopen_closed_at(&mut self, rev_index: usize) {
        if self.cw().kind == WinKind::Incognito || rev_index >= self.closed.len() {
            return;
        }
        let idx = self.closed.len() - 1 - rev_index;
        let item = self.closed.remove(idx);
        self.restore_closed_item(item);
        self.store.save_closed(&self.closed);
        self.jump_dirty = true;
    }

    fn restore_closed_item(&mut self, item: ClosedItem) {
        match item {
            ClosedItem::Window { window, kind, .. } => {
                self.pending_wins.push(PendingWin {
                    kind, urls: vec![], session: Some(window), adopt_tab: None, position: None,
                    #[cfg(windows)]
                    web_app: None,
                });
            }
            ClosedItem::Tab { tab, kind, index } => {
                let target = if self.cw().kind == kind { Some(self.cw()) }
                    else { self.wins.iter().rev().find(|w| w.kind == kind) };
                if let Some(w) = target {
                    let win = w.id;
                    let opener = w.active;
                    self.cur = win;
                    let id = self.new_tab_in(win, Some(&protocol::from_saved(&tab.url)), true, Some(opener));
                    if id != 0 {
                        if tab.pinned {
                            if let Some(t) = self.tab_mut(id) {
                                t.pinned = true;
                            }
                        }
                        if let Some(orig) = index {
                            self.move_tab(id, orig);
                        } else if tab.pinned {
                            self.move_tab(id, 0);
                        }
                    }
                    self.cw().window.set_focus();
                } else {
                    self.request_window(kind, vec![tab.url]);
                }
            }
        }
    }

    pub fn toggle_pin_tab(&mut self, id: u64) {
        let Some(win) = self.win_of_tab(id) else { return };
        let Some(w) = self.win_mut(win) else { return };
        let Some(i) = w.tabs.iter().position(|t| t.id == id) else { return };
        let mut t = w.tabs.remove(i);
        t.pinned = !t.pinned;
        let pinned_n = w.tabs.iter().take_while(|x| x.pinned).count();
        w.tabs.insert(pinned_n, t);
        self.push_tabs_win(win);
    }

    pub fn move_tab(&mut self, id: u64, index: usize) {
        let Some(win) = self.win_of_tab(id) else { return };
        let w = self.win_mut(win).unwrap();
        let Some(i) = w.tabs.iter().position(|t| t.id == id) else { return };
        let t = w.tabs.remove(i);
        let pinned_n = w.tabs.iter().take_while(|x| x.pinned).count();
        let idx = if t.pinned {
            index.min(pinned_n)
        } else {
            index.clamp(pinned_n, w.tabs.len())
        };
        w.tabs.insert(idx, t);
        self.push_tabs_win(win);
    }

    pub fn move_tab_relative(&mut self, id: u64, delta: isize) {
        let Some(win) = self.win_of_tab(id) else { return };
        let Some(w) = self.win(win) else { return };
        let Some(i) = w.tabs.iter().position(|t| t.id == id) else { return };
        let target = (i as isize + delta).clamp(0, w.tabs.len().saturating_sub(1) as isize) as usize;
        if target != i {
            self.move_tab(id, target);
        }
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

    fn search_tabs(&mut self) {
        let private = self.cw().kind == WinKind::Incognito;
        let tabs: Vec<_> = self.wins.iter().filter(|w| (w.kind == WinKind::Incognito) == private)
            .flat_map(|w| &w.tabs)
            .map(|t| json!({
                "id": t.id, "title": t.title, "url": protocol::to_display(&t.url),
                "newtab": t.url.starts_with(NEWTAB),
            }))
            .collect();
        let w = self.cw();
        let x = w.window.inner_size().to_logical::<f64>(w.window.scale_factor()).width / 2.0;
        let y = self.store.settings.heights().0;
        self.open_popup("search_tabs", json!({ "tabs": tabs }), [x, y, x, y], "center", false);
    }

    pub fn choose_search_tab(&mut self, id: u64) {
        let Some(win) = self.win_of_tab(id) else { return };
        if (self.cw().kind == WinKind::Incognito) != (self.kind_of_tab(id) == WinKind::Incognito) {
            return;
        }
        self.hide_popup();
        self.cur = win;
        self.cw().window.set_minimized(false);
        self.cw().window.set_focus();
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
        if self.active() == id {
            self.refresh_media_popup();
        }
    }

    pub fn on_tab_load(&mut self, id: u64, finished: bool, url: String) {
        let incognito = self.kind_of_tab(id) == WinKind::Incognito;
        let Some(t) = self.tab_mut(id) else { return };
        if !url.is_empty() && !same_view_source(&t.url, &url) {
            t.url = url.clone();
        }
        t.loading = !finished;
        if let Some(wv) = &t.wv {
            let (b, f) = hooks::can_nav(wv);
            t.can_back = b;
            t.can_fwd = f;
        }
        let title = t.title.clone();
        if finished {
            self.restore_tab_zoom(id);
            #[cfg(windows)]
            {
                let ad_on = self.store.settings.ad_blocking;
                let allow = ctx().map(|c| c.adblock_allowlist.borrow().clone()).unwrap_or_default();
                let custom = ctx().map(|c| c.adblock_custom_rules.borrow().clone()).unwrap_or_default();
                if let Some(wv) = self.tab(id).and_then(|t| t.wv.as_ref()) {
                    passwords::ensure_tab_committed(wv, id, &url);
                    crate::adblock_win::apply_cosmetic_css(wv, &url, ad_on, &allow);
                    crate::adblock_win::apply_custom_css(wv, &url, ad_on, &allow, &custom);
                }
                self.sync_store_tab(id);
            }
        }
        if finished && is_web(&url) && self.is_site_always_translate(&url) {
            self.start_tab_translate(id, None, None);
        }
        if finished && is_web(&url) && !incognito {
            self.store.history.visit(&url, &title);
            self.store.history_dirty = true;
            if self.tick % 5 == 0 {
                self.jump_dirty = true;
            }
        }
        self.push_tab(id);
    }

    fn restore_tab_zoom(&mut self, id: u64) {
        let Some(tab) = self.tab(id) else { return };
        let site = zoom_site(&tab.url);
        let private = self.kind_of_tab(id) == WinKind::Incognito;
        let zoom = if private || site.is_none() {
            if tab.zoom_site == site { tab.zoom } else { 1.0 }
        } else {
            site.as_ref().and_then(|host| self.store.site_zoom.get(host)).copied()
                .filter(|zoom| (0.25..=5.0).contains(zoom)).unwrap_or(1.0)
        };
        if let Some(tab) = self.tab_mut(id) {
            tab.zoom_site = site;
            Self::apply_tab_zoom(tab, zoom);
        }
    }

    fn apply_tab_zoom(tab: &mut Tab, zoom: f64) {
        tab.zoom = zoom;
        if let Some(wv) = &tab.wv {
            if (hooks::zoom_of(wv) - zoom).abs() >= 0.001 {
                hooks::set_zoom(wv, zoom);
            }
        }
    }

    pub fn on_tab_native_zoom(&mut self, id: u64, source: &str, zoom: f64) {
        let Some(tab) = self.tab(id) else { return };
        // The engine can reset its zoom as part of navigation.
        if !tab.loading && strip_hash(&tab.url) == strip_hash(source) {
            self.record_tab_zoom(id, zoom);
        }
    }

    fn record_tab_zoom(&mut self, id: u64, zoom: f64) {
        if !zoom.is_finite() {
            return;
        }
        let zoom = zoom.clamp(0.25, 5.0);
        let Some(tab) = self.tab(id) else { return };
        if (tab.zoom - zoom).abs() < 0.001 {
            return;
        }
        let site = zoom_site(&tab.url);
        if let Some(tab) = self.tab_mut(id) {
            tab.zoom_site = site.clone();
            Self::apply_tab_zoom(tab, zoom);
        }
        if let Some(site) = site.filter(|_| self.kind_of_tab(id) != WinKind::Incognito) {
            if (zoom - 1.0).abs() < 0.001 {
                self.store.site_zoom.remove(&site);
            } else {
                self.store.site_zoom.insert(site.clone(), zoom);
            }
            self.store.save_site_zoom();
            let mut updated = Vec::new();
            for w in self.wins.iter_mut().filter(|w| w.kind != WinKind::Incognito) {
                for tab in w.tabs.iter_mut().filter(|t| t.id != id && zoom_site(&t.url).as_ref() == Some(&site)) {
                    tab.zoom_site = Some(site.clone());
                    Self::apply_tab_zoom(tab, zoom);
                    updated.push(tab.id);
                }
            }
            for id in updated {
                self.push_tab(id);
            }
        }
        self.push_tab(id);
        if self.active() == id && self.popup.visible && self.popup.kind == "menu" {
            self.popup_eval(&format!("P.zoom({zoom})"));
        }
    }

    pub fn on_tab_history(&mut self, id: u64) {
        let mut page_changed = false;
        let mut changed = false;
        let Some(t) = self.tab_mut(id) else { return };
        if let Some(wv) = &t.wv {
            let src = hooks::source_of(wv);
            if !src.is_empty() && !same_view_source(&t.url, &src) {
                if strip_hash(&t.url) != strip_hash(&src) {
                    t.media.clear();
                    page_changed = true;
                }
                t.url = src;
                changed = true;
            }
            let (b, f) = hooks::can_nav(wv);
            if t.can_back != b || t.can_fwd != f {
                t.can_back = b;
                t.can_fwd = f;
                changed = true;
            }
        }
        if changed {
            self.push_tab(id);
        }
        if page_changed && self.active() == id {
            self.refresh_media_popup();
        }
    }

    pub fn on_tab_nav_start(&mut self, id: u64, url: String) {
        if url.starts_with("http") || url.starts_with("file:") {
            if let Some(wv) = self.tab(id).and_then(|t| t.wv.as_ref()) {
                passwords::inject_tab_for(wv, id, &url);
            }
        }
        if self.find_tab == Some(id) && self.popup.visible && self.popup.kind == "find" {
            self.popup_eval("P.findStats(0,0)");
        }
        let Some(t) = self.tab_mut(id) else { return };
        t.loading = true;
        #[cfg(windows)]
        { t.last_sleep_check = None; t.suspended = false; }
        if !url.starts_with("about:") {
            let same_page = strip_hash(&t.url) == strip_hash(&url);
            if !same_page {
                t.media.clear();
                t.favicon.clear();
                t.pw = None;
                t.ads_blocked = 0;
                t.tr_state.clear();
                t.tr_error.clear();
                t.tr_engine.clear();
                t.tr_target.clear();
            }
            if !same_view_source(&t.url, &url) {
                t.url = url;
            }
        }
        self.push_tab(id);
    }

    pub fn on_tab_ad_blocked(&mut self, id: u64) {
        if let Some(t) = self.tab_mut(id) {
            t.ads_blocked = t.ads_blocked.saturating_add(1);
        }
        // Ad-heavy pages report hundreds in a burst; the next tick shows the total.
        self.ads_counted |= self.active() == id;
    }

    pub fn is_site_adblock_allowed(&self, url: &str) -> bool {
        let Some(host) = zoom_site(url) else { return false };
        self.store.settings.adblock_allowlist.iter().any(|entry| site_matches(&host, entry))
    }

    pub fn toggle_site_adblock(&mut self, host: &str) {
        let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
        if host.is_empty() { return }
        let mut exceptions = self.store.settings.adblock_allowlist.clone();
        let former_count = exceptions.len();
        exceptions.retain(|entry| !site_matches(&host, entry));
        if exceptions.len() == former_count {
            #[cfg(windows)]
            let host = psl::domain_str(&host).unwrap_or(&host).to_owned();
            exceptions.retain(|entry| !site_matches(entry, &host));
            exceptions.push(host);
            exceptions.sort();
        }
        self.apply_settings(json!({ "adblock_allowlist": exceptions }));
        if let Some(wv) = self.active_wv() { let _ = wv.reload(); }
    }

    pub fn custom_adblock_rule_count(&self, url: &str) -> usize {
        let Some(host) = zoom_site(url) else { return 0 };
        let h = host.trim().trim_end_matches('.').to_ascii_lowercase();
        self.store.settings.adblock_custom_rules.get(&h).map(|v| v.len()).unwrap_or(0)
    }

    pub fn start_adblock_picker(&mut self) {
        let Some(tab) = self.tab(self.active()) else { return };
        if !is_web(&tab.url) || !self.store.settings.ad_blocking || self.is_site_adblock_allowed(&tab.url) {
            return;
        }
        let lang = self.store.settings.language.clone();
        if let Some(wv) = &tab.wv {
            passwords::start_ad_picker(wv, &lang);
        }
    }

    pub fn add_custom_adblock_rule(&mut self, tab: u64, selector: &str) {
        let sel = selector.trim();
        if sel.is_empty() || sel.len() > 400 || matches!(sel.to_ascii_lowercase().as_str(), "html" | "body" | "*") {
            return;
        }
        let Some(url) = self.tab(tab).map(|t| t.url.clone()) else { return };
        let Some(host) = zoom_site(&url) else { return };
        let h = host.trim().trim_end_matches('.').to_ascii_lowercase();
        if h.is_empty() {
            return;
        }
        let mut rules = self.store.settings.adblock_custom_rules.clone();
        let entry = rules.entry(h).or_default();
        if !entry.iter().any(|s| s == sel) {
            entry.push(sel.to_string());
        }
        self.apply_settings(json!({ "adblock_custom_rules": rules }));
        self.on_tab_ad_blocked(tab);
        self.toast("info", json!({ "text": "site_adblock_added" }));
    }

    pub fn clear_site_adblock_rules(&mut self, host: &str) {
        let h = host.trim().trim_end_matches('.').to_ascii_lowercase();
        if h.is_empty() {
            return;
        }
        let mut rules = self.store.settings.adblock_custom_rules.clone();
        if rules.remove(&h).is_some() {
            self.apply_settings(json!({ "adblock_custom_rules": rules }));
            self.toast("info", json!({ "text": "site_adblock_cleared" }));
        }
    }

    pub fn open_find(&mut self) {
        let (w, _) = self.size();
        let top = self.top_h();
        let tab = self.active();
        self.find_tab = Some(tab);
        let q = self.find_query.clone();
        let cs = self.find_case;
        if self.popup.visible && self.popup.kind == "find" {
            self.popup_eval("P.findFocus()");
            return;
        }
        self.open_popup("find", json!({ "query": q, "caseSensitive": cs }), [w - 16.0, top + 6.0, w - 16.0, top + 6.0], "right", false);
        if !self.find_query.is_empty() {
            if let Some(wv) = self.tab(tab).and_then(|t| t.wv.as_ref()) {
                hooks::find_start(wv, tab, &self.find_query, self.find_case, &self.proxy);
            }
        }
    }

    pub fn find_query_update(&mut self, query: String, case_sensitive: bool) {
        let tab = self.active();
        self.find_query = query;
        self.find_case = case_sensitive;
        self.find_tab = Some(tab);
        if let Some(wv) = self.tab(tab).and_then(|t| t.wv.as_ref()) {
            hooks::find_start(wv, tab, &self.find_query, self.find_case, &self.proxy);
        }
    }

    pub fn find_step(&mut self, forward: bool) {
        if self.find_query.is_empty() {
            self.open_find();
            return;
        }
        let tab = self.active();
        self.find_tab = Some(tab);
        if !self.popup.visible || self.popup.kind != "find" {
            self.open_find();
            return;
        }
        if let Some(wv) = self.tab(tab).and_then(|t| t.wv.as_ref()) {
            if forward {
                hooks::find_next(wv, tab, &self.find_query, self.find_case, &self.proxy);
            } else {
                hooks::find_prev(wv, tab, &self.find_query, self.find_case, &self.proxy);
            }
        }
    }

    pub fn stop_find_highlight(&mut self) {
        if let Some(tab) = self.find_tab.take() {
            if let Some(wv) = self.tab(tab).and_then(|t| t.wv.as_ref()) {
                hooks::find_stop(wv);
            }
        }
    }

    pub fn on_find_stats(&mut self, tab: u64, active: u32, total: u32) {
        if self.find_tab == Some(tab) && self.popup.kind == "find" {
            self.popup_eval(&format!("P.findStats({active},{total})"));
        }
    }

    pub fn save_page(&mut self) {
        let a = self.active();
        let Some(t) = self.tab(a) else { return };
        let title = if t.title.trim().is_empty() { "page".to_string() } else { t.title.clone() };
        let suggested = format!("{}.mhtml", util::sanitize_filename(&title));
        let Some(wv) = t.wv.as_ref() else { return };
        let proxy = self.proxy.clone();
        hooks::capture_mhtml(wv, &proxy, move |app, res| {
            let mhtml = res
                .ok()
                .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                .and_then(|v| v.get("data").and_then(Value::as_str).map(String::from));
            let Some(data) = mhtml else {
                app.toast("info", json!({ "text": "save_page_failed" }));
                return;
            };
            let dir = app.store.settings.download_dir();
            let picked = rfd::FileDialog::new()
                .set_directory(&dir)
                .set_file_name(&suggested)
                .add_filter("Web Archive (*.mhtml)", &["mhtml", "mht"])
                .add_filter("HTML (*.html)", &["html", "htm"])
                .save_file();
            if let Some(path) = picked {
                if std::fs::write(&path, data.as_bytes()).is_ok() {
                    let name = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                    app.toast("dl_done", json!({ "name": name, "path": path.to_string_lossy(), "id": 0 }));
                } else {
                    app.toast("info", json!({ "text": "save_page_failed" }));
                }
            }
        });
    }

    pub fn bookmark_all_tabs(&mut self) {
        let urls: Vec<(String, String)> = self
            .cw()
            .tabs
            .iter()
            .filter(|t| !t.url.starts_with(NEWTAB) && !t.url.is_empty())
            .map(|t| (if t.title.is_empty() { protocol::to_display(&t.url) } else { t.title.clone() }, t.url.clone()))
            .collect();
        if urls.is_empty() {
            return;
        }
        let folder_name = format!("Tabs {}", util::local_stamp().get(..10).unwrap_or(""));
        if let Some(fid) = self.store.bookmarks.add(2, None, "folder", &folder_name, "") {
            for (title, url) in &urls {
                self.store.bookmarks.add(fid, None, "url", title, url);
            }
            self.store.save_bookmarks();
            self.push_bookmarks();
            self.toast("info", json!({ "text": "bm_all_saved", "name": format!("{} ({})", folder_name, urls.len()) }));
        }
    }

    pub fn open_clear_data(&mut self) {
        let (w, _) = self.size();
        let top = self.top_h();
        self.open_popup("clear_data", json!({}), [w / 2.0, top, w / 2.0, top], "center", false);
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
        let entering = w.fs_mode.is_none();
        if entering {
            w.fs_mode = Some(FsMode::Browser);
            w.window.set_fullscreen(Some(Fullscreen::Borderless(None)));
        } else {
            w.fs_mode = None;
            w.window.set_fullscreen(None);
        }
        self.layout_win(win);
        if entering {
            self.toast("info", json!({ "text": "fullscreen_hint" }));
        }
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
            "search_tabs" => self.search_tabs(),
            "next_tab" => self.cycle_tab(1),
            "prev_tab" => self.cycle_tab(-1),
            "move_tab_left" => self.move_tab_relative(a, -1),
            "move_tab_right" => self.move_tab_relative(a, 1),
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
                if self.cw().kind == WinKind::WebApp {
                    self.open_in_browser(self.tab(a).map(|tab| tab.url.clone()));
                } else {
                    self.focus_address(self.cur_id());
                }
            }
            "web_app_open_in_browser" => self.open_in_browser(self.tab(a).map(|tab| tab.url.clone())),
            "open_menu" => self.ui_send("open_menu", json!({})),
            "translate" => self.ui_send("open_translate", json!({})),
            "bookmark_page" => self.ui_send("open_star", json!({})),
            "bookmark_all_tabs" => self.bookmark_all_tabs(),
            "find" => self.open_find(),
            "find_next" => self.find_step(true),
            "find_prev" => self.find_step(false),
            "translate_page" => self.start_tab_translate(a, None, None),
            "view_source" => {
                if let Some(url) = self.tab(a).map(|t| t.url.clone()) {
                    if !url.is_empty() && !url.starts_with("view-source:") {
                        let vs = format!("view-source:{url}");
                        self.new_tab(Some(&vs), true, Some(a));
                    }
                }
            }
            "save_page" => self.save_page(),
            "open_clear_data" => self.open_clear_data(),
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
            #[cfg(windows)]
            "install_web_app" => self.install_active_web_app(),
            #[cfg(windows)]
            "open_web_app" => self.existing_web_app_action(false),
            #[cfg(windows)]
            "remove_web_app" => self.existing_web_app_action(true),
            #[cfg(windows)]
            "toggle_site_adblock" => {
                if let Some(host) = self.tab(a).and_then(|tab| zoom_site(&tab.url)) {
                    self.toggle_site_adblock(&host);
                }
            }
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
            "translate_settings" => {
                let url = format!("{ORIGIN}/settings");
                let existing = self.cw().tabs.iter().find(|t| t.url.starts_with(&url)).map(|t| t.id);
                match existing {
                    Some(id) => {
                        self.activate(id);
                        self.pages_send("goto_section", json!("translate"));
                    }
                    None => self.open_page("settings#translate"),
                }
            }
            "about" => self.open_page("about"),
            "update_restart" if !self.private_request(src) => self.update_restart(),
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
            "hard_reload" => {
                if let Some(wv) = self.active_wv() {
                    hooks::hard_reload(wv, &self.proxy);
                }
            }
            "stop" => {
                if let Some(wv) = self.active_wv() {
                    hooks::stop(wv);
                }
            }
            "back" => {
                if let Some(wv) = self.active_wv() {
                    hooks::go_back(wv);
                }
            }
            "forward" => {
                if let Some(wv) = self.active_wv() {
                    hooks::go_forward(wv);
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
                if let Some(wv) = self.active_wv() {
                    let z = hooks::zoom_of(wv);
                    let nz = match action {
                        "zoom_in" => steps.iter().copied().find(|s| *s > z + 0.001).unwrap_or(5.0),
                        "zoom_out" => steps.iter().rev().copied().find(|s| *s < z - 0.001).unwrap_or(0.25),
                        _ => 1.0,
                    };
                    self.record_tab_zoom(a, nz);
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
                self.clear_history();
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
        #[cfg(windows)]
        if self.store.settings.tab_keep_awake_sites != old.tab_keep_awake_sites {
            self.resume_keep_awake_sites();
        }
        if !matches!(self.store.settings.update_channel.as_str(), "stable" | "beta") {
            self.store.settings.update_channel = old.update_channel.clone();
        }
        self.store.save_settings();
        #[cfg(windows)]
        self.drop_spare();
        let s = self.store.settings.clone();
        let changed_channel = s.update_channel != old.update_channel;
        if changed_channel || s.auto_update != old.auto_update {
            self.update_preferences_changed(changed_channel);
        }
        if s.language != old.language {
            if let Ok(mut l) = self.proto.lang.lock() {
                *l = s.language.clone();
            }
            self.jump_dirty = true;
        }
        #[cfg(windows)]
        if let Some(c) = ctx() {
            let ad_changed = s.ad_blocking != old.ad_blocking
                || s.adblock_allowlist != old.adblock_allowlist
                || s.adblock_custom_rules != old.adblock_custom_rules;
            c.ad_blocking.set(s.ad_blocking);
            if s.adblock_allowlist != old.adblock_allowlist {
                let mut set = c.adblock_allowlist.borrow_mut();
                set.clear();
                for h in &s.adblock_allowlist {
                    set.insert(crate::adblock_win::normalize_host(h));
                }
            }
            if s.adblock_custom_rules != old.adblock_custom_rules {
                let mut map = c.adblock_custom_rules.borrow_mut();
                map.clear();
                for (h, v) in &s.adblock_custom_rules {
                    let nh = crate::adblock_win::normalize_host(h);
                    if !nh.is_empty() && !v.is_empty() {
                        map.insert(nh, v.clone());
                    }
                }
            }
            if ad_changed {
                let allow_snapshot = c.adblock_allowlist.borrow().clone();
                let custom_snapshot = c.adblock_custom_rules.borrow().clone();
                for tab in self.wins.iter().flat_map(|w| &w.tabs) {
                    if let Some(wv) = &tab.wv {
                        crate::adblock_win::sync_tab_filter(wv, tab.id, &tab.url, s.ad_blocking, &allow_snapshot);
                        crate::adblock_win::update_tab_script(wv, tab.id, s.ad_blocking, &allow_snapshot, &custom_snapshot);
                        crate::adblock_win::apply_cosmetic_css(wv, &tab.url, s.ad_blocking, &allow_snapshot);
                        crate::adblock_win::apply_custom_css(wv, &tab.url, s.ad_blocking, &allow_snapshot, &custom_snapshot);
                    }
                }
            }
            if c.mouse_gestures.replace(s.mouse_gestures) != s.mouse_gestures || s.language != old.language {
                for tab in self.wins.iter().flat_map(|w| &w.tabs) {
                    if let Some(wv) = &tab.wv {
                        hooks::update_gestures(wv, tab.id, s.mouse_gestures, &s.language);
                    }
                }
            }
        }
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

pub(crate) fn zoom_site(url: &str) -> Option<String> {
    if !is_web(url) {
        return None;
    }
    url::Url::parse(url).ok()?.host_str().map(|host| host.trim_end_matches('.').to_string())
}

#[cfg(windows)]
pub(crate) fn adblock_site(url: &str) -> Option<String> {
    let host = zoom_site(url)?;
    Some(psl::domain_str(&host).unwrap_or(&host).to_owned())
}

pub(crate) fn site_matches(host: &str, entry: &str) -> bool {
    let entry = entry.trim().trim_end_matches('.').to_ascii_lowercase();
    !entry.is_empty() && (host == entry || host.strip_suffix(&entry).is_some_and(|prefix| prefix.ends_with('.')))
}

fn strip_hash(u: &str) -> &str {
    u.split('#').next().unwrap_or(u)
}

fn same_view_source(cur: &str, incoming: &str) -> bool {
    cur.strip_prefix("view-source:").is_some_and(|inner| incoming == "about:blank" || strip_hash(inner) == strip_hash(incoming))
}
