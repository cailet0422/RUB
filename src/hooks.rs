//! WebView construction and engine event wiring (platform code in `hooks_win.rs` / `hooks_gtk.rs`).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use tao::event_loop::EventLoopProxy;
use wry::WebView;

use crate::app::App;
use crate::protocol::ProtoCtx;

#[cfg(windows)]
#[path = "hooks_win.rs"]
mod plat;
#[cfg(target_os = "linux")]
#[path = "hooks_gtk.rs"]
mod plat;
pub use plat::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Src {
    Ui(u64),
    Popup,
    ExtPopup,
    Tab(u64),
}

pub enum UserEvent {
    Ipc { src: Src, url: String, body: String },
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
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WinKind {
    Normal,
    Incognito,
    Mobile,
}

impl WinKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            WinKind::Normal => "normal",
            WinKind::Incognito => "incognito",
            WinKind::Mobile => "mobile",
        }
    }
}

pub const MOBILE_UA: &str = "Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Mobile Safari/537.36";

pub struct Ctx {
    pub env: Env,
    pub proxy: Proxy,
    pub proto: Arc<ProtoCtx>,
    pub dark: std::cell::Cell<u8>,
}

thread_local! {
    pub static CTX: RefCell<Option<Rc<Ctx>>> = const { RefCell::new(None) };
    /// Webviews created synchronously for `window.open`, waiting to be adopted as tabs.
    pub static ADOPT: RefCell<HashMap<u64, WebView>> = RefCell::new(HashMap::new());
}

pub fn ctx() -> Option<Rc<Ctx>> {
    CTX.with(|c| c.borrow().clone())
}

pub fn theme_of(v: u8) -> wry::Theme {
    match v {
        1 => wry::Theme::Light,
        2 => wry::Theme::Dark,
        _ => wry::Theme::Auto,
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
        (0x57, true, false, false) | (0x73, true, false, false) => "close_tab", // Ctrl+W / Ctrl+F4
        (0x09, true, false, false) | (0x22, true, false, false) => "next_tab", // Ctrl+Tab / Ctrl+PgDn
        (0x09, true, true, false) | (0x21, true, false, false) => "prev_tab",
        (0x31..=0x38, true, false, false) => ["tab_1", "tab_2", "tab_3", "tab_4", "tab_5", "tab_6", "tab_7", "tab_8"][(vk - 0x31) as usize],
        (0x39, true, false, false) => "tab_last",
        (0x4C, true, false, false) | (0x44, false, false, true) | (0x75, false, false, false) => "focus_address", // Ctrl+L / Alt+D / F6
        (0x44, true, false, false) => "bookmark_page",          // Ctrl+D
        (0x42, true, true, false) => "toggle_bm_bar",           // Ctrl+Shift+B
        (0x4F, true, true, false) => "bookmarks",               // Ctrl+Shift+O
        (0x4A, true, false, false) => "downloads",              // Ctrl+J
        (0x48, true, false, false) => "history",                // Ctrl+H
        (0x4F, true, false, false) => "open_file",              // Ctrl+O
        (0x7A, false, false, false) => "fullscreen",            // F11
        (0x53, true, true, false) => "capture_region",          // Ctrl+Shift+S
        (0x24, false, false, true) => "home",                   // Alt+Home
        (0x74, false, _, false) | (0x52, true, _, false) if !content => "reload",
        (0x25, false, false, true) if !content => "back",
        (0x27, false, false, true) if !content => "forward",
        (0x7B, false, false, false) if !content => "devtools",
        (0x50, true, false, false) if !content => "print",
        (0xBB | 0x6B, true, _, false) if !content => "zoom_in",
        (0xBD | 0x6D, true, _, false) if !content => "zoom_out",
        (0x30 | 0x60, true, false, false) if !content => "zoom_reset",
        (0x1B, false, false, false) if matches!(src, Src::Popup | Src::ExtPopup) => "close_popup",
        _ => return None,
    })
}

