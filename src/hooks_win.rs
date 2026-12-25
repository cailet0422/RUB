//! Windows: WebView2 construction and COM event wiring.

use std::collections::{HashMap, HashSet};
use std::num::NonZeroIsize;
use std::time::{Duration, Instant};

use tao::window::Window;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    AcceleratorKeyPressedEventHandler, AddScriptToExecuteOnDocumentCreatedCompletedHandler, CallDevToolsProtocolMethodCompletedHandler,
    ContainsFullScreenElementChangedEventHandler, ContextMenuRequestedEventHandler, CustomItemSelectedEventHandler,
    DownloadStartingEventHandler, FaviconChangedEventHandler,
    FindActiveMatchIndexChangedEventHandler, FindMatchCountChangedEventHandler, FindStartCompletedHandler, GetCookiesCompletedHandler, GetFaviconCompletedHandler,
    HistoryChangedEventHandler, IsDocumentPlayingAudioChangedEventHandler, NavigationStartingEventHandler, SourceChangedEventHandler,
    WebMessageReceivedEventHandler, WebResourceResponseReceivedEventHandler, WindowCloseRequestedEventHandler, ZoomFactorChangedEventHandler,
    take_pwstr,
};
use windows::Win32::System::Com::{IStream, STREAM_SEEK_SET};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_MBUTTON, VK_MENU, VK_SHIFT};
use windows::core::{HSTRING, Interface, PWSTR};
use wry::raw_window_handle::{HandleError, HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle};
use wry::{MemoryUsageLevel, NewWindowResponse, PageLoadEvent, Rect, WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows, WebViewExtWindows};

use super::{ADOPT, Ctx, Proxy, Src, TAB_PARENTS, UserEvent, WinKind, ctx, map_key, next_tab_id, run, theme_of, MOBILE_UA};
use crate::app::App;
use crate::protocol::{self, ProtoCtx};
use crate::{docview, media, util};

/// The shared browser engine instance (one WebView2 environment per process).
pub type Env = ICoreWebView2Environment;
/// A running download.
pub type DlOp = ICoreWebView2DownloadOperation;

thread_local! {
    /// Download-starting args waiting for a decision from the main loop.
    pub static PENDING_DL: std::cell::RefCell<HashMap<u64, (ICoreWebView2DownloadStartingEventArgs, ICoreWebView2Deferral)>> = std::cell::RefCell::new(HashMap::new());
    /// Timestamp of a recent middle-click or Ctrl+click on a link (opens in background tab).
    static LAST_BG_CLICK: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
    /// Tabs that already have WebView2 Find event handlers registered.
    static FIND_HOOKED: std::cell::RefCell<HashSet<u64>> = std::cell::RefCell::new(HashSet::new());
    /// Active WebResourceResponseReceived event tokens per tab (detached on YouTube for zero IPC).
    static RESP_HOOKS: std::cell::RefCell<HashMap<u64, i64>> = std::cell::RefCell::new(HashMap::new());
    /// Per-tab secret tokens for native WebView2 mouse-gesture / content-input IPC.
    static GESTURE_TOKENS: std::cell::RefCell<HashMap<u64, String>> = std::cell::RefCell::new(HashMap::new());
    /// Active AddScriptToExecuteOnDocumentCreated IDs for mouse-gestures.js per tab.
    static GESTURE_SCRIPTS: std::cell::RefCell<HashMap<u64, String>> = std::cell::RefCell::new(HashMap::new());
}

/// Raw HWND wrapper so webviews can be built from callbacks without a tao `Window`.
pub struct Parent(pub isize);
impl HasWindowHandle for Parent {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let h = Win32WindowHandle::new(NonZeroIsize::new(self.0).ok_or(HandleError::Unavailable)?);
        Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Win32(h)) })
    }
}

/// Native handle used to parent child webviews (the HWND).
pub fn native_handle(w: &Window, _wid: u64) -> isize {
    use tao::platform::windows::WindowExtWindows;
    w.hwnd()
}

/// Everything needed to build a window's tab-strip/toolbar webview.
pub struct UiSpec<'a> {
    pub url: String,
    pub bounds: Rect,
    pub bg: (u8, u8, u8, u8),
    pub theme: u8,
    pub proto: std::sync::Arc<ProtoCtx>,
    pub proxy: Proxy,
    pub wid: u64,
    /// The very first window creates the engine (profile folder + browser arguments).
    pub first: Option<(&'a mut WebContext, String)>,
    pub env: Option<&'a Env>,
    /// Applied through the browser arguments in `first` on Windows.
    #[allow(dead_code)]
    pub hw_accel: bool,
}

pub fn build_ui(window: &Window, s: UiSpec) -> WebView {
    let wid = s.wid;
    let p_ipc = s.proxy.clone();
    let proto_ui = s.proto.clone();
    let mut b = match s.first {
        Some((ctx, args)) => WebViewBuilder::new_with_web_context(ctx).with_additional_browser_args(args),
        None => WebViewBuilder::new(),
    };
    if let Some(e) = s.env {
        b = b.with_environment(e.clone());
    }
    let ui = b
        .with_url(s.url)
        .with_bounds(s.bounds)
        .with_background_color(s.bg)
        .with_devtools(cfg!(debug_assertions))
        .with_hotkeys_zoom(false)
        .with_default_context_menus(false)
        .with_browser_accelerator_keys(false)
        .with_browser_extensions_enabled(true)
        .with_profile_name("brrrui")
        .with_theme(theme_of(s.theme))
        .with_asynchronous_custom_protocol("rub".into(), move |_id, req, resp| protocol::handle(proto_ui.clone(), req, resp))
        .with_ipc_handler(move |req| {
            let url = req.uri().to_string();
            let _ = p_ipc.send_event(UserEvent::Ipc { src: Src::Ui(wid), url, body: req.into_body() });
        })
        .build_as_child(window)
        .expect("ui webview");
    attach_accel(&ui, Src::Ui(wid), &s.proxy);
    ui
}

/// The engine instance created by the first webview.
pub fn env_of(wv: &WebView) -> Env {
    wv.environment()
}

/// Background tabs: ask the engine to trim memory.
pub fn set_memory_low(wv: &WebView, low: bool) {
    if crate::util::exp("nomem") { return; }
    let _ = wv.set_memory_usage_level(if low { MemoryUsageLevel::Low } else { MemoryUsageLevel::Normal });
}

/// Move a tab webview into another browser window.
pub fn reparent_tab(wv: &WebView, id: u64, handle: isize) -> bool {
    if wv.reparent(handle).is_err() {
        return false;
    }
    TAB_PARENTS.with(|parents| parents.borrow_mut().insert(id, handle));
    true
}

/// Unused on Windows: the native foreground hook tracks windows.
pub fn unregister_window(_id: u64) {}
pub fn forget_tab(id: u64) {
    TAB_PARENTS.with(|parents| parents.borrow_mut().remove(&id));
    FIND_HOOKED.with(|hooked| hooked.borrow_mut().remove(&id));
    RESP_HOOKS.with(|hooks| hooks.borrow_mut().remove(&id));
    GESTURE_TOKENS.with(|tokens| tokens.borrow_mut().remove(&id));
    GESTURE_SCRIPTS.with(|scripts| scripts.borrow_mut().remove(&id));
    crate::adblock_win::forget(id);
}

fn gesture_token(tab: u64) -> String {
    GESTURE_TOKENS.with(|m| {
        if let Some(t) = m.borrow().get(&tab) {
            return t.clone();
        }
        use std::hash::{BuildHasher, Hasher};
        let mut h1 = std::collections::hash_map::RandomState::new().build_hasher();
        h1.write_u64(tab);
        let mut h2 = std::collections::hash_map::RandomState::new().build_hasher();
        h2.write_u64(util::now_ms());
        let tok = format!("{:016x}{:016x}", h1.finish(), h2.finish());
        m.borrow_mut().insert(tab, tok.clone());
        tok
    })
}

pub fn take_gesture_ipc(tab: u64, body: &str) -> Option<String> {
    if !body.contains("\"__rub_g\"") {
        return None;
    }
    let v: serde_json::Value = serde_json::from_str(body).ok()?;
    let got = v.get("__rub_g")?.as_str()?;
    let ok = GESTURE_TOKENS.with(|m| m.borrow().get(&tab).is_some_and(|exp| exp == got));
    if !ok {
        return None;
    }
    v.get("action")?.as_str().map(String::from)
}

fn install_gestures_script(core: &ICoreWebView2, tab: u64, enabled: bool, lang: &str) {
    let tok = gesture_token(tab);
    let old_id = GESTURE_SCRIPTS.with(|m| m.borrow().get(&tab).cloned());
    let tok_js = serde_json::to_string(&tok).unwrap_or_else(|_| "\"\"".into());
    let lang_js = serde_json::to_string(lang).unwrap_or_else(|_| "\"en\"".into());
    const GESTURES_JS: &str = include_str!("../ui/shared/mouse-gestures.js");
    // Runs natively via WebView2 AddScriptToExecuteOnDocumentCreated at document_start so
    // gestures NEVER drop across renderer process swaps (e.g. DCInside BFCache swaps) or while loading.
    let script = format!(
        "(function(){{\n\
        const __rubTok = {tok_js};\n\
        let __rubGestEnabled = {enabled};\n\
        let __rubGestLang = {lang_js};\n\
        const __rubWv = (window.chrome && window.chrome.webview) || (function(){{ try {{ return window.top && window.top.chrome && window.top.chrome.webview; }} catch {{ return null; }} }})();\n\
        const __rubPost = __rubWv && typeof __rubWv.postMessage === 'function' ? __rubWv.postMessage.bind(__rubWv) : null;\n\
        const __rubSend = __rubPost ? (action) => {{ try {{ __rubPost(JSON.stringify({{ __rub_g: __rubTok, action }})); }} catch {{}} }} : null;\n\
        try {{ Object.defineProperty(window, '__rubSyncGestures', {{ configurable: true, value(t, en, lg) {{ if (t === __rubTok) {{ __rubGestEnabled = !!en; __rubGestLang = lg || 'en'; }} }} }}); }} catch {{}}\n\
        {GESTURES_JS}\n\
        }})();"
    );
    let core_after = core.clone();
    unsafe {
        let handler = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(move |hr, id| {
            if hr.is_ok() && !id.is_empty() {
                GESTURE_SCRIPTS.with(|m| m.borrow_mut().insert(tab, id));
                if let Some(old) = old_id.as_ref() {
                    let _ = core_after.RemoveScriptToExecuteOnDocumentCreated(&HSTRING::from(old));
                }
            }
            Ok(())
        }));
        let _ = core.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(script), &handler);
    }
}

pub fn update_gestures(wv: &WebView, tab: u64, enabled: bool, lang: &str) {
    let core = wv.webview();
    install_gestures_script(&core, tab, enabled, lang);
    let tok = gesture_token(tab);
    let tok_js = serde_json::to_string(&tok).unwrap_or_else(|_| "\"\"".into());
    let lang_js = serde_json::to_string(lang).unwrap_or_else(|_| "\"en\"".into());
    let _ = wv.evaluate_script(&format!(
        "if(typeof window.__rubSyncGestures==='function')window.__rubSyncGestures({tok_js},{enabled},{lang_js});"
    ));
}

pub fn root_at(point: tao::dpi::PhysicalPosition<i32>) -> isize {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::{GA_ROOT, GetAncestor, WindowFromPoint};
    unsafe { GetAncestor(WindowFromPoint(POINT { x: point.x, y: point.y }), GA_ROOT).0 as isize }
}

// WebView2 can stop delivering pointer events once a drag crosses native windows.
pub fn watch_tab_release(
    proxy: &Proxy, source: u64, sequence: u64,
    origin: tao::dpi::PhysicalPosition<i32>, strip_height: f64, width: f64, scale: f64,
    title: String, dark: bool,
) {
    use tao::dpi::PhysicalPosition;
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE, VK_LBUTTON, VK_RBUTTON};
    use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetSystemMetrics, SM_SWAPBUTTON};

    let button = unsafe { if GetSystemMetrics(SM_SWAPBUTTON) != 0 { VK_RBUTTON } else { VK_LBUTTON } };
    let held = move || unsafe { GetAsyncKeyState(i32::from(button.0)) < 0 };
    if !held() { return; }
    let proxy = proxy.clone();
    std::thread::spawn(move || {
        let _ = unsafe { windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        ) };
        let start = Instant::now();
        let mut preview: Option<crate::tab_preview_win::TabPreview> = None;
        let mut preview_visible = false;
        let mut preview_available = true;
        let mut last_pt = POINT { x: i32::MIN, y: i32::MIN };
        let point = loop {
            if unsafe { GetAsyncKeyState(i32::from(VK_ESCAPE.0)) < 0 } || start.elapsed() > Duration::from_secs(60) {
                break None;
            }
            if !held() {
                let mut point = POINT::default();
                break unsafe { GetCursorPos(&mut point) }.ok().map(|_| PhysicalPosition::new(point.x, point.y));
            }
            let mut current = POINT::default();
            if unsafe { GetCursorPos(&mut current) }.is_ok() {
                let x = (f64::from(current.x) - f64::from(origin.x)) / scale;
                let y = (f64::from(current.y) - f64::from(origin.y)) / scale;
                let outside_strip = x < -14.0 || x > width + 14.0 || y < -14.0 || y > strip_height + 16.0;
                if outside_strip {
                    if let Some(p) = &preview {
                        if !preview_visible {
                            p.set_visible(true);
                            preview_visible = true;
                        }
                        p.move_to(current);
                    } else if preview_available {
                        preview = crate::tab_preview_win::TabPreview::new(current, scale, &title, dark);
                        preview_available = preview.is_some();
                        preview_visible = preview_available;
                    }
                } else if preview_visible {
                    if let Some(p) = &preview {
                        p.set_visible(false);
                    }
                    preview_visible = false;
                }
                if current.x != last_pt.x || current.y != last_pt.y {
                    last_pt = current;
                    let pt = PhysicalPosition::new(current.x, current.y);
                    run(&proxy, move |app| app.on_tab_drag_hover(source, sequence, pt));
                }
            }
            std::thread::sleep(Duration::from_millis(12));
        };
        drop(preview);
        // Only yield briefly for JS pointerup if released inside the source chrome area.
        if let Some(pt) = point {
            let rx = (f64::from(pt.x) - f64::from(origin.x)) / scale;
            let ry = (f64::from(pt.y) - f64::from(origin.y)) / scale;
            if rx >= 0.0 && rx <= width && ry >= 0.0 && ry <= strip_height + 10.0 {
                std::thread::sleep(Duration::from_millis(24));
            }
        }
        run(&proxy, move |app| app.finish_native_tab_drag(source, sequence, point));
    });
}

pub fn content_input(app: &mut App, tab: u64, action: &str) {
    let Some(win) = app.win_of_tab(tab).filter(|id| app.win(*id).is_some_and(|win| win.active == tab)) else {
        return;
    };
    if action == "popup_owner_click" {
        app.popup_owner_click(win);
        return;
    }
    if action.starts_with('{') {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(action) {
            match v.get("type").and_then(|t| t.as_str()) {
                Some("adblock_add_rule") => {
                    let sel = v.get("selector").and_then(|s| s.as_str()).unwrap_or("");
                    app.add_custom_adblock_rule(tab, sel);
                }
                Some("tr_req") => {
                    let req_id = v.get("reqId").and_then(|x| x.as_u64()).unwrap_or(0);
                    let texts: Vec<String> = v
                        .get("texts")
                        .and_then(|x| x.as_array())
                        .map(|a| a.iter().filter_map(|i| i.as_str().map(String::from)).collect())
                        .unwrap_or_default();
                    let engine = v.get("engine").and_then(|x| x.as_str()).map(String::from);
                    let target = v.get("target").and_then(|x| x.as_str()).map(String::from);
                    if req_id > 0 && !texts.is_empty() && texts.len() <= 50 {
                        app.on_translate_request(tab, req_id, texts, engine, target);
                    }
                }
                Some("tr_state") => {
                    let st = v.get("state").and_then(|x| x.as_str()).unwrap_or("");
                    let err = v.get("error").and_then(|x| x.as_str()).unwrap_or("");
                    app.on_translate_state(tab, st, err);
                }
                _ => {}
            }
        }
        return;
    }
    if action == "link_bg" {
        LAST_BG_CLICK.with(|c| c.set(Some(Instant::now())));
        return;
    }
    let src = Src::Tab(tab);
    if matches!(action, "zoom_in" | "zoom_out") {
        app.focus_from(src);
        app.on_action(action, src);
        return;
    }
    let Some(wv) = app.tab(tab).and_then(|t| t.wv.as_ref()) else { return };
    if !app.store.settings.mouse_gestures || !crate::app::is_web(&source_of(wv)) {
        return;
    }
    match action {
        "back" => go_back(wv),
        "forward" => go_forward(wv),
        "reload" => { let _ = wv.reload(); }
        "close_tab" | "new_tab" | "reopen_tab" | "prev_tab" | "next_tab" => {
            app.focus_from(src);
            app.on_action(action, src);
        }
        _ => {}
    }
}

/// Light/dark for the page's `prefers-color-scheme` and built-in UI.
pub fn set_theme(wv: &WebView, theme: wry::Theme) {
    let _ = wv.set_theme(theme);
}

/// Build a content (tab) webview.
pub fn build_tab(c: &Ctx, id: u64, url: Option<&str>, bounds: Rect, visible: bool, parent: isize, kind: WinKind, scope: Option<String>) -> wry::Result<WebView> {
    let p2 = c.proxy.clone();
    let p3 = c.proxy.clone();
    let p4 = c.proxy.clone();
    let p5 = c.proxy.clone();
    let proto = c.proto.clone();
    let mut b = WebViewBuilder::new()
        .with_environment(c.env.clone())
        .with_initialization_script_for_main_only(include_str!("tab_media_visibility.js"), false)
        .with_initialization_script_for_main_only(include_str!("tab_ipc.js"), true)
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
        .with_document_title_changed_handler(move |t| run(&p2, move |app| app.on_tab_title(id, t)))
        .with_on_page_load_handler(move |ev, url| {
            let fin = matches!(ev, PageLoadEvent::Finished);
            run(&p3, move |app| app.on_tab_load(id, fin, url))
        })
        .with_navigation_handler(move |url| {
            if let Some(scope) = &scope {
                if url == "about:blank" || crate::webapp::in_scope(scope, &url) {
                    return true;
                }
                if url.starts_with("https://") || url.starts_with("http://") {
                    run(&p4, move |app| app.open_in_browser(Some(url)));
                }
                return false;
            }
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
        .with_new_window_req_handler(move |url, features| {
            if crate::extensions::native_extension_popout(&url, features.size.is_some() || features.position.is_some()) {
                return NewWindowResponse::Allow;
            }
            if kind == WinKind::WebApp {
                if url.starts_with("https://") || url.starts_with("http://") {
                    run(&p5, move |app| app.open_in_browser(Some(url)));
                }
                return NewWindowResponse::Deny;
            }
            let recent_bg = LAST_BG_CLICK.with(|c| {
                let hit = c.get().is_some_and(|t| t.elapsed() < Duration::from_millis(700));
                if hit { c.set(None); }
                hit
            });
            let bg = (key_down(VK_CONTROL.0) && !key_down(VK_SHIFT.0)) || key_down(VK_MBUTTON.0) || recent_bg;
            let activate = !bg;
            let new_id = next_tab_id();
            let parent = TAB_PARENTS.with(|parents| parents.borrow().get(&id).copied()).unwrap_or(parent);
            let built = ctx().and_then(|cc| build_tab(&cc, new_id, None, Rect::default(), false, parent, kind, None).ok());
            match built {
                Some(wv) => {
                    let core = wv.webview();
                    ADOPT.with(|a| a.borrow_mut().insert(new_id, wv));
                    run(&p5, move |app| app.adopt_tab(new_id, id, url, activate));
                    NewWindowResponse::Create { webview: core }
                }
                None => {
                    run(&p5, move |app| {
                        app.new_tab(Some(&url), activate, Some(id));
                    });
                    NewWindowResponse::Deny
                }
            }
        });
    if kind == WinKind::Mobile {
        b = b.with_user_agent(MOBILE_UA);
    }
    let t0 = Instant::now();
    let wv = b.build_as_child(&Parent(parent))?;
    crate::util::explog("build.create", t0);
    let t0 = Instant::now();
    crate::adblock_win::attach(&wv, id, url, c.proxy.clone(), c.ad_blocking.clone(), c.adblock_allowlist.clone(), c.adblock_custom_rules.clone())?;
    crate::util::explog("build.adblock", t0);
    let t0 = Instant::now();
    attach_tab_hooks(&wv, id, url, &c.proxy);
    attach_translation_menu(&wv, id, c);
    attach_accel(&wv, Src::Tab(id), &c.proxy);
    crate::util::explog("build.hooks", t0);
    let t0 = Instant::now();
    if !crate::util::exp("nocdp") { crate::passwords::attach(&wv, id, &c.proxy); }
    crate::util::explog("build.cdp", t0);
    if let Some(u) = url {
        wv.load_url(u)?;
    }
    TAB_PARENTS.with(|parents| parents.borrow_mut().insert(id, parent));
    Ok(wv)
}

pub fn pwstr_get(f: impl FnOnce(*mut PWSTR) -> windows::core::Result<()>) -> String {
    let mut p = PWSTR::null();
    if f(&mut p).is_ok() { take_pwstr(p) } else { String::new() }
}

fn selection_translation_url(language: &str, text: &str) -> Option<String> {
    let selected = text.trim();
    if selected.is_empty() || selected.chars().nth(5000).is_some() {
        return None;
    }
    let mut target = url::Url::parse("https://translate.google.com/").ok()?;
    target.query_pairs_mut().append_pair("sl", "auto").append_pair("tl", language);
    target.query_pairs_mut().append_pair("text", selected).append_pair("op", "translate");
    Some(target.into())
}

fn attach_translation_menu(webview: &WebView, tab: u64, context: &Ctx) {
    use std::cell::RefCell;
    use std::rc::Rc;

    let Ok(core) = webview.webview().cast::<ICoreWebView2_11>() else { return };
    let Ok(env) = context.env.cast::<ICoreWebView2Environment9>() else { return };
    let proto = context.proto.clone();
    let proxy = context.proxy.clone();
    let selection_url = Rc::new(RefCell::new(None::<String>));
    let mut commands = None::<(&str, [ICoreWebView2ContextMenuItem; 2])>;
    unsafe {
        let _ = core.add_ContextMenuRequested(&ContextMenuRequestedEventHandler::create(Box::new(move |sender, args| {
            let (Some(sender), Some(args)) = (sender, args) else { return Ok(()) };
            let address = pwstr_get(|out| sender.Source(out));
            if !crate::app::is_web(&address) {
                return Ok(());
            }
            let hit = args.ContextMenuTarget()?;
            let mut editable = windows::core::BOOL::default();
            hit.IsEditable(&mut editable)?;
            let selection = if editable.as_bool() { String::new() } else { pwstr_get(|out| hit.SelectionText(out)) };
            let language = proto.lang.lock().ok().map(|lang| lang.clone()).unwrap_or_default();
            let (language, labels) = match language.as_str() {
                "en" => ("en", ["Translate selected text (Google)", "Translate page"]),
                "ja" => ("ja", ["選択したテキストを翻訳 (Google)", "ページを翻訳"]),
                _ => ("ko", ["선택한 텍스트 번역 (Google)", "페이지 번역"]),
            };
            *selection_url.borrow_mut() = selection_translation_url(language, &selection);
            if commands.as_ref().is_none_or(|(current, _)| *current != language) {
                let create = |index: usize| -> windows::core::Result<ICoreWebView2ContextMenuItem> {
                    let item = env.CreateContextMenuItem(&HSTRING::from(labels[index]), None::<&IStream>, COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_COMMAND)?;
                    let target = selection_url.clone();
                    let proxy = proxy.clone();
                    item.add_CustomItemSelected(&CustomItemSelectedEventHandler::create(Box::new(move |_, _| {
                        if index == 1 {
                            run(&proxy, move |app| app.start_tab_translate(tab, None, None));
                        } else if let Some(url) = target.borrow().clone() {
                            run(&proxy, move |app| {
                                if let Some(win) = app.win_of_tab(tab) {
                                    if app.kind_of_tab(tab) == WinKind::WebApp {
                                        app.open_in_browser(Some(url));
                                    } else {
                                        app.new_tab_in(win, Some(&url), true, Some(tab));
                                    }
                                }
                            });
                        }
                        Ok(())
                    })), &mut 0)?;
                    Ok(item)
                };
                commands = Some((language, [create(0)?, create(1)?]));
            }
            let Some((_, items)) = &commands else { return Ok(()) };
            let menu = args.MenuItems()?;
            let mut count = 0;
            menu.Count(&mut count)?;
            for (index, item) in items.iter().enumerate() {
                if index == 1 || selection_url.borrow().is_some() {
                    menu.InsertValueAtIndex(count, item)?;
                    count += 1;
                }
            }
            Ok(())
        })), &mut 0);
    }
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

fn set_media_sniffing_core(core: &ICoreWebView2, id: u64, proxy: &Proxy, enable: bool) {
    let Ok(c2) = core.cast::<ICoreWebView2_2>() else { return };
    let existing = RESP_HOOKS.with(|m| m.borrow().get(&id).copied());
    if !enable {
        if let Some(tok) = existing {
            unsafe {
                let _ = c2.remove_WebResourceResponseReceived(tok);
            }
            RESP_HOOKS.with(|m| m.borrow_mut().remove(&id));
        }
        return;
    }
    if existing.is_some() {
        return;
    }
    let p = proxy.clone();
    let mut tok = 0i64;
    unsafe {
        if c2
            .add_WebResourceResponseReceived(
                &WebResourceResponseReceivedEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else { return Ok(()) };
                    let Ok(req) = args.Request() else { return Ok(()) };
                    let uri = pwstr_get(|x| req.Uri(x));
                    if !uri.starts_with("http") || media::skip_response_uri(&uri) {
                        return Ok(());
                    }
                    let Ok(resp) = args.Response() else { return Ok(()) };
                    let mut status = 0i32;
                    if resp.StatusCode(&mut status).is_ok() && !(200..300).contains(&status) {
                        return Ok(());
                    }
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
                &mut tok,
            )
            .is_ok()
        {
            RESP_HOOKS.with(|m| m.borrow_mut().insert(id, tok));
        }
    }
}

/// Heavy web apps load without the per-response hook that looks for media files.
fn sniffs_media(url: &str) -> bool {
    !crate::util::exp("noresp") && !crate::adblock_win::is_youtube_url(url) && !crate::adblock_win::is_gmail_url(url)
}

fn attach_tab_hooks(wv: &WebView, id: u64, initial_url: Option<&str>, proxy: &Proxy) {
    let core = wv.webview();
    if let Some(c) = ctx() {
        let lang = c.proto.lang.lock().ok().map(|l| l.clone()).unwrap_or_else(|| "en".into());
        install_gestures_script(&core, id, c.mouse_gestures.get(), &lang);
    }
    let mut token = 0i64;
    unsafe {
        // Replaces wry's IPC handler, whose injected global breaks sites (see tab_ipc.js).
        let p = proxy.clone();
        let _ = core.add_WebMessageReceived(
            &WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let body = pwstr_get(|out| args.TryGetWebMessageAsString(out));
                if !body.is_empty() {
                    let url = pwstr_get(|out| args.Source(out));
                    let _ = p.send_event(UserEvent::Ipc { src: Src::Tab(id), url, body });
                }
                Ok(())
            })),
            &mut token,
        );
        let _ = core.AddScriptToExecuteOnDocumentCreated(
            &HSTRING::from(crate::extensions::STORE_BRIDGE_JS),
            &AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(|_, _| Ok(()))),
        );
        let p = proxy.clone();
        let _ = wv.controller().add_ZoomFactorChanged(
            &ZoomFactorChangedEventHandler::create(Box::new(move |controller, _| {
                let Some(controller) = controller else { return Ok(()) };
                let mut zoom = 1.0;
                controller.ZoomFactor(&mut zoom)?;
                let source = pwstr_get(|out| controller.CoreWebView2()?.Source(out));
                run(&p, move |app| app.on_tab_native_zoom(id, &source, zoom));
                Ok(())
            })),
            &mut token,
        );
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
            &NavigationStartingEventHandler::create(Box::new(move |sender, args| {
                if let Some(args) = args {
                    let url = pwstr_get(|p| args.Uri(p));
                    if let Some(core) = sender {
                        set_media_sniffing_core(&core, id, &p, sniffs_media(&url));
                        if let Some(c) = ctx() {
                            crate::adblock_win::sync_core_filter(
                                &core,
                                id,
                                &url,
                                c.ad_blocking.get(),
                                &c.adblock_allowlist.borrow(),
                            );
                        }
                    }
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
        set_media_sniffing_core(&core, id, proxy, initial_url.is_none_or(sniffs_media));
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

/// Read the cookies for a URL; `f` runs on the UI thread once the engine answers.
pub fn cookie_header_async(wv: &WebView, url: &str, f: impl FnOnce(String) + 'static) {
    let handler = GetCookiesCompletedHandler::create(Box::new(move |_, list| {
        let mut pairs = vec![];
        if let Some(list) = list {
            unsafe {
                let mut n = 0u32;
                let _ = list.Count(&mut n);
                for i in 0..n {
                    let Ok(c) = list.GetValueAtIndex(i) else { continue };
                    pairs.push(format!("{}={}", pwstr_get(|p| c.Name(p)), pwstr_get(|p| c.Value(p))));
                }
            }
        }
        f(pairs.join("; "));
        Ok(())
    }));
    unsafe {
        let Ok(manager) = wv.webview().cast::<ICoreWebView2_2>().and_then(|c| c.CookieManager()) else { return };
        let _ = manager.GetCookies(&HSTRING::from(url), &handler);
    }
}

pub fn set_muted(wv: &WebView, muted: bool) {
    unsafe {
        if let Ok(c8) = wv.webview().cast::<ICoreWebView2_8>() {
            let _ = c8.SetIsMuted(muted);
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

pub fn go_back(wv: &WebView) {
    let _ = unsafe { wv.webview().GoBack() };
}

pub fn go_forward(wv: &WebView) {
    let _ = unsafe { wv.webview().GoForward() };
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

pub fn clear_browsing_data(wv: &WebView) {
    let _ = wv.clear_all_browsing_data();
}

pub fn hard_reload(wv: &WebView, proxy: &Proxy) {
    cdp(&wv.webview(), proxy, "Page.reload", r#"{"ignoreCache":true}"#, |_, _| {});
}

fn push_find_stats(find: &ICoreWebView2Find, tab: u64, proxy: &Proxy) {
    let (mut active, mut total) = (0i32, 0i32);
    unsafe {
        let _ = find.ActiveMatchIndex(&mut active);
        let _ = find.MatchCount(&mut total);
    }
    run(proxy, move |app| app.on_find_stats(tab, active.max(0) as u32, total.max(0) as u32));
}

fn ensure_find(wv: &WebView, tab: u64, proxy: &Proxy) -> Option<ICoreWebView2Find> {
    let core28 = wv.webview().cast::<ICoreWebView2_28>().ok()?;
    let find = unsafe { core28.Find().ok()? };
    let need_hook = FIND_HOOKED.with(|h| h.borrow_mut().insert(tab));
    if need_hook {
        unsafe {
            let p1 = proxy.clone();
            let mut tok = 0i64;
            let _ = find.add_MatchCountChanged(
                &FindMatchCountChangedEventHandler::create(Box::new(move |sender, _| {
                    if let Some(f) = sender {
                        push_find_stats(&f, tab, &p1);
                    }
                    Ok(())
                })),
                &mut tok,
            );
            let p2 = proxy.clone();
            let _ = find.add_ActiveMatchIndexChanged(
                &FindActiveMatchIndexChangedEventHandler::create(Box::new(move |sender, _| {
                    if let Some(f) = sender {
                        push_find_stats(&f, tab, &p2);
                    }
                    Ok(())
                })),
                &mut tok,
            );
        }
    }
    Some(find)
}

fn js_find(wv: &WebView, tab: u64, mode: &str, query: &str, case_sensitive: bool, proxy: &Proxy) {
    let q = serde_json::to_string(query).unwrap_or_else(|_| "\"\"".into());
    let script = format!(
        r#"(function(q, cs, mode) {{
  const S = (window.__rubFind = window.__rubFind || {{ ranges: [], idx: -1, style: null }});
  const clear = () => {{
    if (window.CSS && CSS.highlights) {{ CSS.highlights.delete("rub-find"); CSS.highlights.delete("rub-find-active"); }}
    S.ranges = []; S.idx = -1;
  }};
  if (mode === "stop" || !q) {{ clear(); return [0, 0]; }}
  if (!S.style && document.head) {{
    const st = document.createElement("style");
    st.textContent = "::highlight(rub-find){{background:#fde047;color:#111}}::highlight(rub-find-active){{background:#f97316;color:#fff}}";
    document.head.appendChild(st);
    S.style = st;
  }}
  if (mode === "start" || S.q !== q || S.cs !== cs) {{
    clear();
    S.q = q; S.cs = cs;
    const needle = cs ? q : q.toLowerCase();
    const walker = document.createTreeWalker(document.body || document.documentElement, NodeFilter.SHOW_TEXT, {{
      acceptNode(n) {{
        const p = n.parentElement;
        if (!p || /^(SCRIPT|STYLE|NOSCRIPT|TEMPLATE)$/.test(p.tagName)) return NodeFilter.FILTER_REJECT;
        const r = p.getBoundingClientRect();
        if (r.width === 0 && r.height === 0) return NodeFilter.FILTER_REJECT;
        return NodeFilter.FILTER_ACCEPT;
      }}
    }});
    let node;
    while ((node = walker.nextNode())) {{
      const txt = cs ? node.data : node.data.toLowerCase();
      let pos = 0;
      while ((pos = txt.indexOf(needle, pos)) !== -1) {{
        const rg = document.createRange();
        rg.setStart(node, pos);
        rg.setEnd(node, pos + needle.length);
        S.ranges.push(rg);
        pos += needle.length;
      }}
    }}
    S.idx = S.ranges.length ? 0 : -1;
  }} else if (S.ranges.length) {{
    S.idx = (S.idx + (mode === "prev" ? -1 : 1) + S.ranges.length) % S.ranges.length;
  }}
  if (window.CSS && CSS.highlights && typeof Highlight === "function") {{
    if (S.ranges.length) {{
      CSS.highlights.set("rub-find", new Highlight(...S.ranges));
      CSS.highlights.set("rub-find-active", new Highlight(S.ranges[S.idx]));
    }} else {{
      CSS.highlights.delete("rub-find");
      CSS.highlights.delete("rub-find-active");
    }}
  }}
  if (S.idx >= 0 && S.ranges[S.idx]) {{
    const el = S.ranges[S.idx].startContainer.parentElement;
    if (el && el.scrollIntoView) el.scrollIntoView({{ block: "center", inline: "nearest" }});
  }}
  return [S.idx >= 0 ? S.idx + 1 : 0, S.ranges.length];
}})({q}, {case_sensitive}, "{mode}")"#
    );
    let p = proxy.clone();
    let _ = wv.evaluate_script_with_callback(&script, move |res| {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&res) {
            let active = v.get(0).and_then(serde_json::Value::as_u64).unwrap_or(0) as u32;
            let total = v.get(1).and_then(serde_json::Value::as_u64).unwrap_or(0) as u32;
            run(&p, move |app| app.on_find_stats(tab, active, total));
        }
    });
}

pub fn find_start(wv: &WebView, tab: u64, query: &str, case_sensitive: bool, proxy: &Proxy) {
    if query.is_empty() {
        find_stop(wv);
        run(proxy, move |app| app.on_find_stats(tab, 0, 0));
        return;
    }
    if let (Some(find), Ok(env15)) = (ensure_find(wv, tab, proxy), wv.environment().cast::<ICoreWebView2Environment15>()) {
        unsafe {
            if let Ok(opts) = env15.CreateFindOptions() {
                let _ = opts.SetFindTerm(&HSTRING::from(query));
                let _ = opts.SetIsCaseSensitive(case_sensitive);
                let _ = opts.SetShouldHighlightAllMatches(true);
                let _ = opts.SetSuppressDefaultFindDialog(true);
                let p = proxy.clone();
                let find_cb = find.clone();
                if find
                    .Start(
                        &opts,
                        &FindStartCompletedHandler::create(Box::new(move |_| {
                            push_find_stats(&find_cb, tab, &p);
                            Ok(())
                        })),
                    )
                    .is_ok()
                {
                    return;
                }
            }
        }
    }
    js_find(wv, tab, "start", query, case_sensitive, proxy);
}

pub fn find_next(wv: &WebView, tab: u64, query: &str, case_sensitive: bool, proxy: &Proxy) {
    if query.is_empty() {
        return;
    }
    if let Some(find) = ensure_find(wv, tab, proxy) {
        if unsafe { find.FindNext() }.is_ok() {
            push_find_stats(&find, tab, proxy);
            return;
        }
    }
    js_find(wv, tab, "next", query, case_sensitive, proxy);
}

pub fn find_prev(wv: &WebView, tab: u64, query: &str, case_sensitive: bool, proxy: &Proxy) {
    if query.is_empty() {
        return;
    }
    if let Some(find) = ensure_find(wv, tab, proxy) {
        if unsafe { find.FindPrevious() }.is_ok() {
            push_find_stats(&find, tab, proxy);
            return;
        }
    }
    js_find(wv, tab, "prev", query, case_sensitive, proxy);
}

pub fn find_stop(wv: &WebView) {
    if let Ok(core28) = wv.webview().cast::<ICoreWebView2_28>() {
        unsafe {
            if let Ok(find) = core28.Find() {
                let _ = find.Stop();
            }
        }
    }
    let _ = wv.evaluate_script(
        "if(window.CSS&&CSS.highlights){CSS.highlights.delete('rub-find');CSS.highlights.delete('rub-find-active');}if(window.__rubFind){__rubFind.ranges=[];__rubFind.idx=-1;}",
    );
}

pub fn get_nav_history(wv: &WebView, proxy: &Proxy, f: impl FnOnce(&mut App, Result<String, String>) + Send + 'static) {
    cdp(&wv.webview(), proxy, "Page.getNavigationHistory", "{}", f);
}

pub fn nav_to_history_entry(wv: &WebView, entry_id: i64, proxy: &Proxy) {
    cdp(&wv.webview(), proxy, "Page.navigateToHistoryEntry", &format!(r#"{{"entryId":{entry_id}}}"#), |_, _| {});
}

pub fn capture_mhtml(wv: &WebView, proxy: &Proxy, f: impl FnOnce(&mut App, Result<String, String>) + Send + 'static) {
    cdp(&wv.webview(), proxy, "Page.captureSnapshot", r#"{"format":"mhtml"}"#, f);
}
