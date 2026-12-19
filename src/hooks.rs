//! Shared window events and browser commands for the Rust webview host.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use winit::event_loop::EventLoopProxy;
use crate::engine::{WebView, Rect, ViewSpec};
pub use crate::engine::Env;
pub(crate) use crate::engine::tools::{
    can_nav, find_start, find_stop, find_prev, find_next, get_nav_history,
    nav_to_history_entry, snapshot,
};

use crate::app::App;
use crate::protocol::ProtoCtx;

#[cfg(windows)]
#[path = "hooks_win.rs"]
mod plat;
#[cfg(windows)]
pub use plat::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Src {
    Ui(u64),
    Popup,
    ExtPopup,
    Tab(u64),
}

pub enum UserEvent {
    Pump,
    Run(Box<dyn FnOnce(&mut App) + Send>),
    Accel { src: Src, action: &'static str },
    Tick,
}

pub type Proxy = EventLoopProxy<UserEvent>;

pub fn run(proxy: &Proxy, f: impl FnOnce(&mut App) + Send + 'static) {
    let _ = proxy.send_event(UserEvent::Run(Box::new(f)));
}

static TAB_ID: AtomicU64 = AtomicU64::new(1);
pub fn next_tab_id() -> u64 {
    TAB_ID.fetch_add(1, Ordering::Relaxed)
}

/// What kind of browser window a tab lives in.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WinKind {
    Normal,
    Incognito,
    Mobile,
    WebApp,
}

impl WinKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            WinKind::Normal => "normal",
            WinKind::Incognito => "incognito",
            WinKind::Mobile => "mobile",
            WinKind::WebApp => "webapp",
        }
    }
}


pub struct Ctx {
    pub env: Env,
    pub proxy: Proxy,
    pub proto: Arc<ProtoCtx>,
    pub dark: std::cell::Cell<u8>,
    pub ad_blocking: Rc<std::cell::Cell<bool>>,
    pub adblock_allowlist: Rc<RefCell<std::collections::HashSet<String>>>,
    pub adblock_custom_rules: Rc<RefCell<HashMap<String, Vec<String>>>>,
    pub mouse_gestures: std::cell::Cell<bool>,
}

thread_local! {
    pub static CTX: RefCell<Option<Rc<Ctx>>> = const { RefCell::new(None) };
    /// Webviews created synchronously for `window.open`, waiting to be adopted as tabs.
    pub static ADOPT: RefCell<HashMap<u64, WebView>> = RefCell::new(HashMap::new());
}

pub fn ctx() -> Option<Rc<Ctx>> {
    CTX.with(|c| c.borrow().clone())
}

pub fn theme_of(v: u8) -> servo::Theme {
    if v == 2 { servo::Theme::Dark } else { servo::Theme::Light }
}

pub fn set_theme(view: &WebView, theme: servo::Theme) { view.inner().notify_theme_change(theme); }

pub fn native_handle(window: &winit::window::Window, wid: u64) -> isize {
    #[cfg(windows)]
    {
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if let Ok(handle) = window.window_handle()
            && let RawWindowHandle::Win32(hwnd) = handle.as_raw() {
            return hwnd.hwnd.get();
        }
    }
    let _ = window;
    wid as isize
}

pub fn build_tab(c: &Ctx, id: u64, url: Option<&str>, bounds: Rect, visible: bool,
    parent: isize, kind: WinKind, scope: Option<String>) -> Result<WebView, String> {
    let spec = ViewSpec {
        src: Src::Tab(id), url: url.unwrap_or("about:blank"), bounds, visible,
        parent, kind, scope, theme: c.dark.get(),
    };
    WebView::new(&c.env, &c.proto, spec).inspect_err(|e| crate::util::log(|| format!("Tab {id}: {e}")))
}

pub fn forget_tab(id: u64) { ADOPT.with_borrow_mut(|v| v.remove(&id)); }

pub fn set_muted(wv: &WebView, value: bool) { wv.set_muted(value); }
pub fn zoom_of(wv: &WebView) -> f64 { wv.inner().page_zoom() as f64 }
pub fn set_zoom(wv: &WebView, zoom: f64) { wv.inner().set_page_zoom(zoom as f32); }
pub fn source_of(wv: &WebView) -> String { wv.inner().url().map(String::from).unwrap_or_default() }
pub fn go_back(wv: &WebView) {
    if let Some(c) = ctx() { crate::engine::tools::history_step(wv, true, &c.proxy); }
}
pub fn go_forward(wv: &WebView) {
    if let Some(c) = ctx() { crate::engine::tools::history_step(wv, false, &c.proxy); }
}
pub fn stop(wv: &WebView) { wv.evaluate_script("window.stop()"); }
pub fn clear_browsing_data() { if let Some(c) = ctx() { c.env.clear_site_data(); } }
pub fn hard_reload(wv: &WebView) {
    if let Some(c) = ctx() { c.env.servo.network_manager().clear_cache(); }
    wv.reload();
}

pub fn update_gestures(wv: &WebView, enabled: bool, lang: &str) {
    if !wv.privileged() {
        wv.evaluate_script(&format!("window.__rubSyncGestures?.({enabled}, {})", serde_json::json!(lang)));
    }
}

/// Map a key press (Windows virtual-key codes) to a browser action.
pub(crate) fn map_key(vk: u32, ctrl: bool, shift: bool, alt: bool, src: Src) -> Option<&'static str> {
    let content = matches!(src, Src::Tab(_));
    Some(match (vk, ctrl, shift, alt) {
        (0x54, true, false, false) => "new_tab",                // Ctrl+T
        (0x4E, true, false, false) => "new_window",             // Ctrl+N
        (0x4E, true, true, false) => "new_incognito",           // Ctrl+Shift+N
        (0x54, true, true, false) => "reopen_tab",              // Ctrl+Shift+T
        (0x57, true, true, false) => "close_window",            // Ctrl+Shift+W
        (0x41, true, true, false) => "search_tabs",             // Ctrl+Shift+A
        (0x57, true, false, false) | (0x73, true, false, false) => "close_tab", // Ctrl+W / Ctrl+F4
        (0x09, true, false, false) | (0x22, true, false, false) => "next_tab",  // Ctrl+Tab / Ctrl+PgDn
        (0x09, true, true, false) | (0x21, true, false, false) => "prev_tab",   // Ctrl+Shift+Tab / Ctrl+PgUp
        (0x21, true, true, false) => "move_tab_left",           // Ctrl+Shift+PgUp
        (0x22, true, true, false) => "move_tab_right",          // Ctrl+Shift+PgDn
        (0x31..=0x38, true, false, false) => ["tab_1", "tab_2", "tab_3", "tab_4", "tab_5", "tab_6", "tab_7", "tab_8"][(vk - 0x31) as usize],
        (0x39, true, false, false) => "tab_last",
        (0x4C, true, false, false) | (0x44, false, false, true) | (0x75, false, false, false) | (0x45, true, false, false) => "focus_address", // Ctrl+L / Alt+D / F6 / Ctrl+E
        (0x4B, true, false, false) if !content => "focus_address", // Ctrl+K (in chrome/popup)
        (0x44, true, false, false) => "bookmark_page",          // Ctrl+D
        (0x44, true, true, false) => "bookmark_all_tabs",       // Ctrl+Shift+D
        (0x42, true, true, false) => "toggle_bm_bar",           // Ctrl+Shift+B
        (0x4F, true, true, false) => "bookmarks",               // Ctrl+Shift+O
        (0x4A, true, false, false) => "downloads",              // Ctrl+J
        (0x48, true, false, false) => "history",                // Ctrl+H
        (0x4F, true, false, false) => "open_file",              // Ctrl+O
        (0x46, true, false, false) => "find",                   // Ctrl+F
        (0x72, false, false, false) | (0x47, true, false, false) => "find_next", // F3 / Ctrl+G
        (0x72, false, true, false) | (0x47, true, true, false) => "find_prev",   // Shift+F3 / Ctrl+Shift+G
        (0x55, true, false, false) => "view_source",            // Ctrl+U
        (0x53, true, false, false) => "save_page",              // Ctrl+S
        (0x2E, true, true, false) => "open_clear_data",         // Ctrl+Shift+Delete
        (0x1B, false, true, false) => "task_manager",           // Shift+Escape
        (0x7A, false, false, false) => "fullscreen",            // F11
        (0x53, true, true, false) => "capture_region",          // Ctrl+Shift+S
        (0x24, false, false, true) => "home",                   // Alt+Home
        (0x46, false, false, true) | (0x45, false, false, true) => "open_menu", // Alt+F / Alt+E
        (0x52, true, true, false) | (0x74, true, false, false) => "hard_reload", // Ctrl+Shift+R / Ctrl+F5
        (0x74, false, false, false) | (0x52, true, false, false) if !content => "reload", // F5 / Ctrl+R
        (0x25, false, false, true) if !content => "back",       // Alt+Left
        (0x27, false, false, true) if !content => "forward",    // Alt+Right
        (0x49, true, true, false) | (0x7B, false, false, false) => "devtools", // Ctrl+Shift+I / F12
        (0x50, true, false, false) if !content => "print",      // Ctrl+P
        (0xBB | 0x6B, true, _, false) if !content => "zoom_in", // Ctrl++
        (0xBD | 0x6D, true, _, false) if !content => "zoom_out", // Ctrl+-
        (0x30 | 0x60, true, false, false) if !content => "zoom_reset", // Ctrl+0
        (0x1B, false, false, false) if matches!(src, Src::Popup | Src::ExtPopup) => "close_popup",
        _ => return None,
    })
}
