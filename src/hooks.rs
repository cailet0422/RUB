//! WebView construction and WebView2 COM event wiring.

use std::cell::RefCell;
use std::collections::HashMap;
use std::num::NonZeroIsize;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use tao::event_loop::EventLoopProxy;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    AcceleratorKeyPressedEventHandler, CallDevToolsProtocolMethodCompletedHandler, ContainsFullScreenElementChangedEventHandler,
    DownloadStartingEventHandler, FaviconChangedEventHandler, GetFaviconCompletedHandler, HistoryChangedEventHandler,
    IsDocumentPlayingAudioChangedEventHandler, NavigationStartingEventHandler, SourceChangedEventHandler, TrySuspendCompletedHandler,
    WebResourceResponseReceivedEventHandler, WindowCloseRequestedEventHandler, take_pwstr,
};
use windows::Win32::System::Com::{IStream, STREAM_SEEK_SET};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_MENU, VK_SHIFT};
use windows::core::{HSTRING, Interface, PWSTR};
use wry::raw_window_handle::{
    HandleError, HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle,
};
use wry::{NewWindowResponse, PageLoadEvent, Rect, WebView, WebViewBuilder, WebViewBuilderExtWindows, WebViewExtWindows};

use crate::app::App;
use crate::protocol::{self, ProtoCtx};
use crate::{docview, media, util};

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

/// Raw HWND wrapper so webviews can be built from callbacks without a tao `Window`.
pub struct Parent(pub isize);
impl HasWindowHandle for Parent {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let h = Win32WindowHandle::new(NonZeroIsize::new(self.0).ok_or(HandleError::Unavailable)?);
        Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Win32(h)) })
    }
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
    pub env: ICoreWebView2Environment,
    pub proxy: Proxy,
    pub proto: Arc<ProtoCtx>,
    pub dark: std::cell::Cell<u8>,
}

thread_local! {
    pub static CTX: RefCell<Option<Rc<Ctx>>> = const { RefCell::new(None) };
    /// Webviews created synchronously for `window.open`, waiting to be adopted as tabs.
    pub static ADOPT: RefCell<HashMap<u64, WebView>> = RefCell::new(HashMap::new());
    /// Download-starting args waiting for a decision from the main loop.
    pub static PENDING_DL: RefCell<HashMap<u64, (ICoreWebView2DownloadStartingEventArgs, ICoreWebView2Deferral)>> = RefCell::new(HashMap::new());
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

/// Build a content (tab) webview.
pub fn build_tab(c: &Ctx, id: u64, url: Option<&str>, bounds: Rect, visible: bool, parent: isize, kind: WinKind) -> wry::Result<WebView> {
    let p1 = c.proxy.clone();
    let p2 = c.proxy.clone();
    let p3 = c.proxy.clone();
    let p4 = c.proxy.clone();
    let p5 = c.proxy.clone();
    let proto = c.proto.clone();
    let mut b = WebViewBuilder::new()
        .with_environment(c.env.clone())
        .with_browser_extensions_enabled(true)
        .with_theme(theme_of(c.dark.get()))
        .with_bounds(bounds)
        .with_visible(visible)
        .with_devtools(true)
        .with_hotkeys_zoom(true)
        .with_clipboard(true)
        .with_incognito(kind == WinKind::Incognito)
        .with_asynchronous_custom_protocol("rub".into(), move |_id, req, resp| {
            protocol::handle(proto.clone(), req, resp)
        })
        .with_ipc_handler(move |req| {
            let url = req.uri().to_string();
            let _ = p1.send_event(UserEvent::Ipc { src: Src::Tab(id), url, body: req.into_body() });
        })
        .with_document_title_changed_handler(move |t| run(&p2, move |app| app.on_tab_title(id, t)))
        .with_on_page_load_handler(move |ev, url| {
            let fin = matches!(ev, PageLoadEvent::Finished);
            run(&p3, move |app| app.on_tab_load(id, fin, url))
        })
        .with_navigation_handler(move |url| {
            if url.starts_with("file:") {
                if let Some(path) = util::path_from_file_url(&url) {
                    let ext = util::ext_of(&path.to_string_lossy());
                    if docview::is_convertible(&ext) {
                        run(&p4, move |app| app.open_viewer(Some(id), &path));
                        return false;
                    }
                }
            }
            true
        })
        .with_new_window_req_handler(move |url, _features| {
            let new_id = next_tab_id();
            let built = ctx().and_then(|cc| build_tab(&cc, new_id, None, Rect::default(), false, parent, kind).ok());
            match built {
                Some(wv) => {
                    let core = wv.webview();
                    ADOPT.with(|a| a.borrow_mut().insert(new_id, wv));
                    run(&p5, move |app| app.adopt_tab(new_id, id, url));
                    NewWindowResponse::Create { webview: core }
                }
                None => {
                    run(&p5, move |app| {
                        app.new_tab(Some(&url), true, Some(id));
                    });
                    NewWindowResponse::Deny
                }
            }
        });
    if kind == WinKind::Mobile {
        b = b.with_user_agent(MOBILE_UA);
    }
    if let Some(u) = url {
        b = b.with_url(u);
    }
    let wv = b.build_as_child(&Parent(parent))?;
    attach_tab_hooks(&wv, id, &c.proxy);
    attach_accel(&wv, Src::Tab(id), &c.proxy);
    crate::passwords::attach(&wv, id, &c.proxy);
    Ok(wv)
}

pub fn pwstr_get(f: impl FnOnce(*mut PWSTR) -> windows::core::Result<()>) -> String {
    let mut p = PWSTR::null();
    if f(&mut p).is_ok() { take_pwstr(p) } else { String::new() }
}

pub fn read_stream(stream: &IStream) -> Vec<u8> {
    let mut out = Vec::new();
    unsafe {
        let _ = stream.Seek(0, STREAM_SEEK_SET, None);
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let mut read = 0u32;
            let hr = stream.Read(buf.as_mut_ptr() as _, buf.len() as u32, Some(&mut read));
            if hr.is_err() || read == 0 {
                break;
            }
            out.extend_from_slice(&buf[..read as usize]);
        }
    }
    out
}

fn attach_tab_hooks(wv: &WebView, id: u64, proxy: &Proxy) {
    let core = wv.webview();
    let mut token = 0i64;
    unsafe {
        let p = proxy.clone();
        let _ = core.add_HistoryChanged(
            &HistoryChangedEventHandler::create(Box::new(move |_, _| {
                run(&p, move |app| app.on_tab_history(id));
                Ok(())
            })),
            &mut token,
        );
        let p = proxy.clone();
        let _ = core.add_SourceChanged(
            &SourceChangedEventHandler::create(Box::new(move |_, _| {
                run(&p, move |app| app.on_tab_history(id));
                Ok(())
            })),
            &mut token,
        );
        let p = proxy.clone();
        let _ = core.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args {
                    let url = pwstr_get(|p| args.Uri(p));
                    run(&p, move |app| app.on_tab_nav_start(id, url));
                }
                Ok(())
            })),
            &mut token,
        );
        let p = proxy.clone();
        let _ = core.add_WindowCloseRequested(
            &WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
                run(&p, move |app| app.close_tab(id));
                Ok(())
            })),
            &mut token,
        );
        let p = proxy.clone();
        let _ = core.add_ContainsFullScreenElementChanged(
            &ContainsFullScreenElementChangedEventHandler::create(Box::new(move |sender, _| {
                if let Some(s) = sender {
                    let mut b = windows::core::BOOL::default();
                    let _ = s.ContainsFullScreenElement(&mut b);
                    let on = b.as_bool();
                    run(&p, move |app| app.on_tab_fullscreen(id, on));
                }
                Ok(())
            })),
            &mut token,
        );
        if let Ok(c15) = core.cast::<ICoreWebView2_15>() {
            let p = proxy.clone();
            let _ = c15.add_FaviconChanged(
                &FaviconChangedEventHandler::create(Box::new(move |sender, _| {
                    let Some(s) = sender.and_then(|s| s.cast::<ICoreWebView2_15>().ok()) else { return Ok(()) };
                    let uri = pwstr_get(|x| s.FaviconUri(x));
                    if uri.is_empty() {
                        run(&p, move |app| app.on_tab_favicon(id, String::new()));
                        return Ok(());
                    }
                    let p2 = p.clone();
                    let _ = s.GetFavicon(
                        COREWEBVIEW2_FAVICON_IMAGE_FORMAT_PNG,
                        &GetFaviconCompletedHandler::create(Box::new(move |hr, stream| {
                            if hr.is_ok() {
                                if let Some(st) = stream {
                                    let bytes = read_stream(&st);
                                    if !bytes.is_empty() {
                                        use base64::Engine;
                                        let data = format!(
                                            "data:image/png;base64,{}",
                                            base64::engine::general_purpose::STANDARD.encode(bytes)
                                        );
                                        run(&p2, move |app| app.on_tab_favicon(id, data));
                                    }
                                }
                            }
                            Ok(())
                        })),
                    );
                    Ok(())
                })),
                &mut token,
            );
        }
        if let Ok(c8) = core.cast::<ICoreWebView2_8>() {
            let p = proxy.clone();
            let _ = c8.add_IsDocumentPlayingAudioChanged(
                &IsDocumentPlayingAudioChangedEventHandler::create(Box::new(move |sender, _| {
                    if let Some(s) = sender.and_then(|s| s.cast::<ICoreWebView2_8>().ok()) {
                        let mut b = windows::core::BOOL::default();
                        let _ = s.IsDocumentPlayingAudio(&mut b);
                        let on = b.as_bool();
                        run(&p, move |app| app.on_tab_audio(id, on));
                    }
                    Ok(())
                })),
                &mut token,
            );
        }
        if let Ok(c2) = core.cast::<ICoreWebView2_2>() {
            let p = proxy.clone();
            let _ = c2.add_WebResourceResponseReceived(
                &WebResourceResponseReceivedEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else { return Ok(()) };
                    let Ok(req) = args.Request() else { return Ok(()) };
                    let uri = pwstr_get(|x| req.Uri(x));
                    if !uri.starts_with("http") {
                        return Ok(());
                    }
                    let Ok(resp) = args.Response() else { return Ok(()) };
                    let Ok(h) = resp.Headers() else { return Ok(()) };
                    let header = |name: &str| pwstr_get(|x| h.GetHeader(&HSTRING::from(name), x));
                    let ctype = header("Content-Type");
                    if !media::might_be_media(&uri, &ctype) {
                        return Ok(());
                    }
                    let len = header("Content-Length").trim().parse::<i64>().unwrap_or(-1);
                    let range = header("Content-Range");
                    let total = range
                        .rsplit('/')
                        .next()
                        .and_then(|t| t.trim().parse::<i64>().ok())
                        .unwrap_or(len);
                    if let Some(kind) = media::classify(&uri, &ctype, total) {
                        run(&p, move |app| app.on_media_found(id, uri, kind, ctype, total));
                    }
                    Ok(())
                })),
                &mut token,
            );
        }
        if let Ok(c4) = core.cast::<ICoreWebView2_4>() {
            let p = proxy.clone();
            let _ = c4.add_DownloadStarting(
                &DownloadStartingEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else { return Ok(()) };
                    let pid = next_tab_id() + 1_000_000;
                    let deferral = args.GetDeferral()?;
                    PENDING_DL.with(|m| m.borrow_mut().insert(pid, (args, deferral)));
                    run(&p, move |app| app.on_download_starting(pid, id));
                    Ok(())
                })),
                &mut token,
            );
        }
    }
}

fn key_down(vk: u16) -> bool {
    unsafe { (GetKeyState(vk as i32) as u16 & 0x8000) != 0 }
}

/// Map a key press to a browser action.
fn map_key(vk: u32, ctrl: bool, shift: bool, alt: bool, src: Src) -> Option<&'static str> {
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

pub fn attach_accel(wv: &WebView, src: Src, proxy: &Proxy) {
    let controller = wv.controller();
    let p = proxy.clone();
    let mut token = 0i64;
    unsafe {
        let _ = controller.add_AcceleratorKeyPressed(
            &AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
                args.KeyEventKind(&mut kind)?;
                if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN {
                    return Ok(());
                }
                let mut vk = 0u32;
                args.VirtualKey(&mut vk)?;
                let mut st = COREWEBVIEW2_PHYSICAL_KEY_STATUS::default();
                let _ = args.PhysicalKeyStatus(&mut st);
                let ctrl = key_down(VK_CONTROL.0);
                let shift = key_down(VK_SHIFT.0);
                let alt = key_down(VK_MENU.0);
                if let Some(action) = map_key(vk, ctrl, shift, alt, src) {
                    args.SetHandled(true)?;
                    let repeat_ok = matches!(action, "next_tab" | "prev_tab" | "zoom_in" | "zoom_out");
                    if !st.WasKeyDown.as_bool() || repeat_ok {
                        let _ = p.send_event(UserEvent::Accel { src, action });
                    }
                }
                Ok(())
            })),
            &mut token,
        );
    }
}

/// Call a Chrome DevTools Protocol method; the result is delivered on the main loop.
pub fn cdp(
    core: &ICoreWebView2,
    proxy: &Proxy,
    method: &str,
    params: &str,
    f: impl FnOnce(&mut App, Result<String, String>) + Send + 'static,
) {
    let p = proxy.clone();
    let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |hr, json| {
        let res = match hr {
            Ok(()) => Ok(json),
            Err(e) => Err(e.message().to_string()),
        };
        run(&p, move |app| f(app, res));
        Ok(())
    }));
    unsafe {
        if let Err(e) = core.CallDevToolsProtocolMethod(&HSTRING::from(method), &HSTRING::from(params), &handler) {
            let msg = e.message().to_string();
            let _ = msg;
        }
    }
}

pub fn set_muted(wv: &WebView, muted: bool) {
    unsafe {
        if let Ok(c8) = wv.webview().cast::<ICoreWebView2_8>() {
            let _ = c8.SetIsMuted(muted);
        }
    }
}

pub fn try_suspend(wv: &WebView) {
    unsafe {
        if let Ok(c3) = wv.webview().cast::<ICoreWebView2_3>() {
            let _ = c3.TrySuspend(&TrySuspendCompletedHandler::create(Box::new(|_, _| Ok(()))));
        }
    }
}

pub fn resume(wv: &WebView) {
    unsafe {
        if let Ok(c3) = wv.webview().cast::<ICoreWebView2_3>() {
            let mut s = windows::core::BOOL::default();
            if c3.IsSuspended(&mut s).is_ok() && s.as_bool() {
                let _ = c3.Resume();
            }
        }
    }
}

pub fn zoom_of(wv: &WebView) -> f64 {
    let mut z = 1.0f64;
    unsafe {
        let _ = wv.controller().ZoomFactor(&mut z);
    }
    z
}

pub fn set_zoom(wv: &WebView, z: f64) {
    unsafe {
        let _ = wv.controller().SetZoomFactor(z);
    }
}

pub fn user_agent_of(wv: &WebView) -> Option<String> {
    unsafe {
        let s = wv.webview().Settings().ok()?.cast::<ICoreWebView2Settings2>().ok()?;
        let ua = pwstr_get(|p| s.UserAgent(p));
        (!ua.is_empty()).then_some(ua)
    }
}

pub fn can_nav(wv: &WebView) -> (bool, bool) {
    let core = wv.webview();
    let mut b = windows::core::BOOL::default();
    let mut f = windows::core::BOOL::default();
    unsafe {
        let _ = core.CanGoBack(&mut b);
        let _ = core.CanGoForward(&mut f);
    }
    (b.as_bool(), f.as_bool())
}

pub fn source_of(wv: &WebView) -> String {
    let core = wv.webview();
    pwstr_get(|p| unsafe { core.Source(p) })
}

pub fn stop(wv: &WebView) {
    unsafe {
        let _ = wv.webview().Stop();
    }
}

pub fn open_task_manager(wv: &WebView) {
    unsafe {
        if let Ok(c6) = wv.webview().cast::<ICoreWebView2_6>() {
            let _ = c6.OpenTaskManagerWindow();
        }
    }
}

pub fn clear_browsing_data(wv: &WebView) {
    let _ = wv.clear_all_browsing_data();
}
