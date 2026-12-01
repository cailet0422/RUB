//! Linux: WebKitGTK webviews inside a `gtk::Fixed` per browser window, wired up
//! through WebKit/GTK signals.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::Arc;

use gtk::gdk;
use gtk::glib;
use gtk::prelude::*;
use tao::platform::unix::WindowExtUnix;
use tao::window::Window;
use webkit2gtk::{
    DownloadExt, FindControllerExt, HardwareAccelerationPolicy, LoadEvent, SettingsExt, URIRequestExt, URIResponseExt, WebContextExt as WkContextExt,
    WebResourceExt, WebViewExt,
};
use wry::{NewWindowResponse, PageLoadEvent, Rect, WebContext, WebView, WebViewBuilder, WebViewBuilderExtUnix, WebViewExtUnix};

use super::{ADOPT, Ctx, MOBILE_UA, Proxy, Src, TAB_PARENTS, UserEvent, WinKind, ctx, map_key, next_tab_id, run, theme_of};
use crate::protocol::{self, ORIGIN, ProtoCtx};
use crate::{docview, media, util};

/// WebKitGTK has no separate engine object to share; the profile lives in a WebContext.
pub type Env = ();
/// Downloads are tracked by an id into [`DOWNLOADS`].
pub type DlOp = u64;

thread_local! {
    /// gtk::Fixed of each browser window (toolbar + tabs), by window id.
    static CONTAINERS: RefCell<HashMap<isize, gtk::Fixed>> = RefCell::new(HashMap::new());
    /// Layer above the tabs for menus/suggestions/toasts, by window id.
    static POPUP_LAYERS: RefCell<HashMap<isize, gtk::Fixed>> = RefCell::new(HashMap::new());
    /// The persistent profile shared by every normal webview (leaked: lives as long as the process).
    static SHARED: RefCell<Option<&'static mut WebContext>> = const { RefCell::new(None) };
    /// WebKit view of each tab (for `window.open` related views).
    static TAB_VIEWS: RefCell<HashMap<u64, webkit2gtk::WebView>> = RefCell::new(HashMap::new());
    /// Running downloads.
    static DOWNLOADS: RefCell<HashMap<u64, webkit2gtk::Download>> = RefCell::new(HashMap::new());
    static HW_ACCEL: Cell<bool> = const { Cell::new(true) };
    static DL_HOOKED: Cell<bool> = const { Cell::new(false) };
    static HOOKED_CTX: RefCell<std::collections::HashSet<usize>> = RefCell::new(std::collections::HashSet::new());
    static NEXT_DL: Cell<u64> = const { Cell::new(1) };
}

fn with_shared<R>(f: impl FnOnce(&mut WebContext) -> R) -> R {
    SHARED.with(|s| {
        let mut s = s.borrow_mut();
        if s.is_none() {
            let wc: &'static mut WebContext = Box::leak(Box::new(WebContext::new(Some(util::data_dir().join("webview")))));
            *s = Some(wc);
        }
        f(s.as_mut().expect("shared web context"))
    })
}

/// wry gives every webview a download handler; this one applies RUB's folder rules
/// (default folder, sort by type, ask where to save).
fn dl_started(url: String, path: &mut std::path::PathBuf) -> bool {
    let suggested = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    match crate::downloads::destination_for(&suggested, &url) {
        Some(p) => {
            if let Some(parent) = p.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            util::log(|| format!("download {url} -> {}", p.display()));
            *path = p;
            true
        }
        None => false,
    }
}

fn container(handle: isize) -> Option<gtk::Fixed> {
    CONTAINERS.with(|m| m.borrow().get(&handle).cloned())
}

fn no_window() -> wry::Error {
    wry::Error::Io(std::io::Error::other("browser window is gone"))
}

/// Child webviews are placed by window id.
pub fn native_handle(_w: &Window, wid: u64) -> isize {
    wid as isize
}

pub struct UiSpec<'a> {
    pub url: String,
    pub bounds: Rect,
    pub bg: (u8, u8, u8, u8),
    pub theme: u8,
    pub proto: Arc<ProtoCtx>,
    pub proxy: Proxy,
    pub wid: u64,
    pub first: Option<(&'a mut WebContext, String)>,
    pub env: Option<&'a Env>,
    pub hw_accel: bool,
}

fn apply_settings(wk: &webkit2gtk::WebView, devtools: bool) {
    if let Some(s) = WebViewExt::settings(wk) {
        if !HW_ACCEL.with(|h| h.get()) {
            s.set_hardware_acceleration_policy(HardwareAccelerationPolicy::Never);
        }
        s.set_enable_developer_extras(devtools);
    }
}

/// Create the window's layout container and its tab-strip/toolbar webview.
pub fn build_ui(window: &Window, s: UiSpec) -> WebView {
    if s.first.is_some() {
        HW_ACCEL.with(|h| h.set(s.hw_accel));
    }
    // Toolbar and tabs in a Fixed; popups in a second Fixed stacked on top of it.
    // Pass-through lets clicks reach the pages except where a popup actually is.
    let overlay = gtk::Overlay::new();
    let fixed = gtk::Fixed::new();
    let layer = gtk::Fixed::new();
    overlay.add(&fixed);
    overlay.add_overlay(&layer);
    overlay.set_overlay_pass_through(&layer, true);
    if let Some(vbox) = window.default_vbox() {
        vbox.pack_start(&overlay, true, true, 0);
    }
    overlay.show_all();
    CONTAINERS.with(|m| m.borrow_mut().insert(s.wid as isize, fixed.clone()));
    POPUP_LAYERS.with(|m| m.borrow_mut().insert(s.wid as isize, layer));
    let wid = s.wid;
    let p_ipc = s.proxy.clone();
    let proto = s.proto.clone();
    set_theme(&(), theme_of(s.theme));
    let ui = with_shared(|wc| {
        let need_proto = !wc.is_custom_protocol_registered("rub");
        let mut b = WebViewBuilder::new_with_web_context(wc);
        if need_proto {
            b = b.with_asynchronous_custom_protocol("rub".into(), move |_id, req, resp| protocol::handle(proto.clone(), req, resp));
        }
        b.with_url(s.url)
            .with_download_started_handler(dl_started)
            .with_bounds(s.bounds)
            .with_background_color(s.bg)
            .with_devtools(cfg!(debug_assertions))
            .with_hotkeys_zoom(false)
            .with_ipc_handler(move |req| {
                let url = req.uri().to_string();
                let _ = p_ipc.send_event(UserEvent::Ipc { src: Src::Ui(wid), url, body: req.into_body() });
            })
            .build_gtk(&fixed)
    })
    .expect("ui webview");
    let wk = ui.webview();
    apply_settings(&wk, cfg!(debug_assertions));
    // No page context menu on the browser's own toolbar.
    wk.connect_context_menu(|_, _, _, _| true);
    attach_accel(&ui, Src::Ui(wid), &s.proxy);
    hook_downloads(&wk, &s.proxy);
    ui
}

/// WebKitGTK follows GTK's dark preference for `prefers-color-scheme` (app-wide).
pub fn set_theme<T: ?Sized>(_wv: &T, theme: wry::Theme) {
    if let Some(s) = gtk::Settings::default() {
        s.set_gtk_application_prefer_dark_theme(matches!(theme, wry::Theme::Dark));
    }
}

/// Nothing to share on Linux.
pub fn env_of(_wv: &WebView) -> Env {}

/// WebKitGTK manages background memory itself.
pub fn set_memory_low(_wv: &WebView, _low: bool) {}

/// Move a tab into another window's container.
pub fn reparent_tab(wv: &WebView, id: u64, handle: isize) -> bool {
    let Some(f) = container(handle) else { return false };
    if wv.reparent(&f).is_err() {
        return false;
    }
    TAB_PARENTS.with(|parents| parents.borrow_mut().insert(id, handle));
    true
}

pub fn unregister_window(id: u64) {
    CONTAINERS.with(|m| m.borrow_mut().remove(&(id as isize)));
    POPUP_LAYERS.with(|m| m.borrow_mut().remove(&(id as isize)));
}

/// Popups live in their own layer above the tabs, so nothing to restack.
pub fn raise(_wv: &WebView) {}

/// Move the popup webview into another window's popup layer.
pub fn reparent_overlay(wv: &WebView, handle: isize) {
    if let Some(f) = POPUP_LAYERS.with(|m| m.borrow().get(&handle).cloned()) {
        let _ = wv.reparent(&f);
    }
}

/// Build the popup (menus, suggestions, toasts) webview inside a window.
pub fn build_overlay(handle: isize, url: &str, bg: (u8, u8, u8, u8), theme: u8, proxy: &Proxy, src: Src) -> Option<WebView> {
    let fixed = POPUP_LAYERS.with(|m| m.borrow().get(&handle).cloned())?;
    let p = proxy.clone();
    let wv = with_shared(|wc| {
        WebViewBuilder::new_with_web_context(wc)
            .with_url(url)
            .with_download_started_handler(dl_started)
            // A real size while hidden, so the page lays out and can measure itself.
            .with_bounds(crate::app::rect(0.0, 0.0, 900.0, 760.0))
            .with_visible(false)
            .with_background_color(bg)
            .with_devtools(cfg!(debug_assertions))
            .with_hotkeys_zoom(false)
            .with_ipc_handler(move |req| {
                let url = req.uri().to_string();
                let _ = p.send_event(UserEvent::Ipc { src, url, body: req.into_body() });
            })
            .build_gtk(&fixed)
    })
    .ok()?;
    util::log(|| format!("overlay built in window {handle}"));
    let wk = wv.webview();
    apply_settings(&wk, cfg!(debug_assertions));
    wk.connect_context_menu(|_, _, _, _| true);
    attach_accel(&wv, src, proxy);
    // Clicking anywhere else closes menus.
    let pp = proxy.clone();
    wk.connect_focus_out_event(move |_, _| {
        run(&pp, |app| app.on_popup_blur());
        glib::Propagation::Proceed
    });
    Some(wv)
}

/// Build a content (tab) webview.
pub fn build_tab(c: &Ctx, id: u64, url: Option<&str>, bounds: Rect, visible: bool, parent: isize, kind: WinKind, _scope: Option<String>) -> wry::Result<WebView> {
    build_tab_inner(c, id, url, bounds, visible, parent, kind, None)
}

#[allow(clippy::too_many_arguments)]
fn build_tab_inner(
    c: &Ctx,
    id: u64,
    url: Option<&str>,
    bounds: Rect,
    visible: bool,
    parent: isize,
    kind: WinKind,
    related: Option<webkit2gtk::WebView>,
) -> wry::Result<WebView> {
    let fixed = container(parent).ok_or_else(no_window)?;
    let p1 = c.proxy.clone();
    let p2 = c.proxy.clone();
    let p3 = c.proxy.clone();
    let p4 = c.proxy.clone();
    let p5 = c.proxy.clone();
    let proto = c.proto.clone();
    let cfg = TabCfg { id, bounds, visible, parent, kind, dark: c.dark.get(), proxies: [p1, p2, p3, p4, p5] };
    let wv = if kind == WinKind::Incognito {
        // Ephemeral profile; it needs its own rub:// handler.
        let mut b = configure(WebViewBuilder::new().with_incognito(true), cfg)
            .with_asynchronous_custom_protocol("rub".into(), move |_id, req, resp| protocol::handle(proto.clone(), req, resp));
        if let Some(u) = url {
            b = b.with_url(u);
        }
        b.build_gtk(&fixed)?
    } else {
        with_shared(|wc| {
            let need_proto = !wc.is_custom_protocol_registered("rub");
            let mut b = configure(WebViewBuilder::new_with_web_context(wc), cfg);
            if need_proto {
                b = b.with_asynchronous_custom_protocol("rub".into(), move |_id, req, resp| protocol::handle(proto.clone(), req, resp));
            }
            if let Some(r) = related {
                b = b.with_related_view(r);
            }
            if let Some(u) = url {
                b = b.with_url(u);
            }
            b.build_gtk(&fixed)
        })?
    };
    let wk = wv.webview();
    TAB_PARENTS.with(|parents| parents.borrow_mut().insert(id, parent));
    apply_settings(&wk, true);
    TAB_VIEWS.with(|m| m.borrow_mut().insert(id, wk.clone()));
    attach_tab_hooks(&wk, id, &c.proxy);
    attach_accel(&wv, Src::Tab(id), &c.proxy);
    hook_downloads(&wk, &c.proxy);
    Ok(wv)
}

struct TabCfg {
    id: u64,
    bounds: Rect,
    visible: bool,
    parent: isize,
    kind: WinKind,
    dark: u8,
    proxies: [Proxy; 5],
}

fn configure(b: WebViewBuilder<'_>, c: TabCfg) -> WebViewBuilder<'_> {
    let TabCfg { id, bounds, visible, parent, kind, dark, proxies } = c;
    let [p1, p2, p3, p4, p5] = proxies;
    let _ = dark; // GTK-wide dark preference, see set_theme
    let mut b = b
        .with_download_started_handler(dl_started)
        .with_bounds(bounds)
        .with_visible(visible)
        .with_devtools(true)
        .with_hotkeys_zoom(true)
        .with_clipboard(true)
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
            // Related views keep `window.opener` working (sign-in popups etc.).
            let opener = TAB_VIEWS.with(|m| m.borrow().get(&id).cloned());
            let parent = TAB_PARENTS.with(|parents| parents.borrow().get(&id).copied()).unwrap_or(parent);
            if kind != WinKind::Incognito {
                if let Some(op) = opener {
                    let new_id = next_tab_id();
                    let built = ctx().and_then(|cc| build_tab_inner(&cc, new_id, None, Rect::default(), false, parent, kind, Some(op)).ok());
                    if let Some(wv) = built {
                        let core = wv.webview();
                        ADOPT.with(|a| a.borrow_mut().insert(new_id, wv));
                        run(&p5, move |app| app.adopt_tab(new_id, id, url, true));
                        return NewWindowResponse::Create { webview: core };
                    }
                }
            }
            run(&p5, move |app| {
                app.new_tab(Some(&url), true, Some(id));
            });
            NewWindowResponse::Deny
        });
    if kind == WinKind::Mobile {
        b = b.with_user_agent(MOBILE_UA);
    }
    b
}

/// Forget per-tab state when a tab closes.
pub fn forget_tab(id: u64) {
    TAB_VIEWS.with(|m| m.borrow_mut().remove(&id));
    TAB_PARENTS.with(|parents| parents.borrow_mut().remove(&id));
}

fn attach_tab_hooks(wk: &webkit2gtk::WebView, id: u64, proxy: &Proxy) {
    let p = proxy.clone();
    wk.connect_zoom_level_notify(move |w| {
        let Some(source) = w.uri().map(|uri| uri.to_string()) else { return };
        let zoom = w.zoom_level();
        run(&p, move |app| app.on_tab_native_zoom(id, &source, zoom));
    });
    let p = proxy.clone();
    wk.connect_uri_notify(move |_| run(&p, move |app| app.on_tab_history(id)));
    let p = proxy.clone();
    wk.connect_load_changed(move |w, ev| {
        let uri = w.uri().map(|u| u.to_string()).unwrap_or_default();
        match ev {
            LoadEvent::Started => {
                let u = uri.clone();
                run(&p, move |app| app.on_tab_nav_start(id, u));
            }
            LoadEvent::Committed => {
                // WebKitGTK only exposes favicons through its database; RUB's own
                // favicon service gives the same icon for the site.
                let host = util::host_of(&uri);
                if uri.starts_with("http") && !host.is_empty() {
                    let fav = format!("{ORIGIN}/api/favicon?domain={}", util::url_encode(&host));
                    run(&p, move |app| app.on_tab_favicon(id, fav));
                }
            }
            _ => {}
        }
    });
    let p = proxy.clone();
    wk.connect_close(move |_| run(&p, move |app| app.close_tab(id)));
    let p = proxy.clone();
    wk.connect_enter_fullscreen(move |_| {
        run(&p, move |app| app.on_tab_fullscreen(id, true));
        false
    });
    let p = proxy.clone();
    wk.connect_leave_fullscreen(move |_| {
        run(&p, move |app| app.on_tab_fullscreen(id, false));
        false
    });
    let p = proxy.clone();
    wk.connect_is_playing_audio_notify(move |w| {
        let on = w.is_playing_audio();
        run(&p, move |app| app.on_tab_audio(id, on));
    });
    // Video detection from network responses.
    let p = proxy.clone();
    wk.connect_resource_load_started(move |_, res, _req| {
        let p = p.clone();
        res.connect_response_notify(move |r| {
            let Some(resp) = r.response() else { return };
            let status = resp.status_code();
            if status != 0 && !(200..300).contains(&status) {
                return;
            }
            let uri = resp.uri().map(|u| u.to_string()).unwrap_or_default();
            if !uri.starts_with("http") {
                return;
            }
            let ctype = resp.mime_type().map(|m| m.to_string()).unwrap_or_default();
            if !media::might_be_media(&uri, &ctype) {
                return;
            }
            let total = resp.content_length() as i64;
            let total = if total > 0 { total } else { -1 };
            if let Some(kind) = media::classify(&uri, &ctype, total) {
                run(&p, move |app| app.on_media_found(id, uri, kind, ctype, total));
            }
        });
    });
}

// ------------------------------------------------------------------ keyboard

/// GDK key value -> the Windows virtual-key code `map_key` understands.
fn vk_of(keyval: u32) -> Option<(u32, bool)> {
    Some(match keyval {
        0x61..=0x7a => (keyval - 0x20, false), // a-z
        0x41..=0x5a => (keyval, false),
        0x30..=0x39 => (keyval, false),
        0xffbe..=0xffc9 => (0x70 + keyval - 0xffbe, false), // F1-F12
        0xff09 => (0x09, false),                           // Tab
        0xfe20 => (0x09, true),                            // Shift+Tab
        0xff55 => (0x21, false),                           // Page Up
        0xff56 => (0x22, false),                           // Page Down
        0xff51 => (0x25, false),                           // Left
        0xff53 => (0x27, false),                           // Right
        0xff50 => (0x24, false),                           // Home
        0xff1b => (0x1b, false),                           // Escape
        0x3d | 0x2b => (0xbb, false),                      // = +
        0x2d | 0x5f => (0xbd, false),                      // - _
        0xffab => (0x6b, false),                           // keypad +
        0xffad => (0x6d, false),                           // keypad -
        0xffb0 => (0x60, false),                           // keypad 0
        _ => return None,
    })
}

pub fn attach_accel(wv: &WebView, src: Src, proxy: &Proxy) {
    let wk = wv.webview();
    let held = std::rc::Rc::new(Cell::new(0u32));
    let h2 = held.clone();
    let p = proxy.clone();
    wk.connect_key_press_event(move |_, ev| {
        let st = ev.state();
        let ctrl = st.contains(gdk::ModifierType::CONTROL_MASK);
        let alt = st.contains(gdk::ModifierType::MOD1_MASK);
        let mut shift = st.contains(gdk::ModifierType::SHIFT_MASK);
        let kv = *ev.keyval();
        let Some((vk, forced_shift)) = vk_of(kv) else { return glib::Propagation::Proceed };
        shift |= forced_shift;
        let Some(action) = map_key(vk, ctrl, shift, alt, src) else { return glib::Propagation::Proceed };
        let repeat_ok = matches!(action, "next_tab" | "prev_tab" | "zoom_in" | "zoom_out");
        if held.get() != kv || repeat_ok {
            let _ = p.send_event(UserEvent::Accel { src, action });
        }
        held.set(kv);
        glib::Propagation::Stop
    });
    wk.connect_key_release_event(move |_, _| {
        h2.set(0);
        glib::Propagation::Proceed
    });
}

// ------------------------------------------------------------------ downloads

/// Downloads of the shared profile go through RUB's organizer.
fn hook_downloads(wk: &webkit2gtk::WebView, proxy: &Proxy) {
    let Some(ctx) = WebViewExt::context(wk) else { return };
    // One handler per WebKit context: the shared one, plus each incognito tab's own.
    use gtk::glib::object::ObjectType;
    let key = ctx.as_ptr() as usize;
    if !HOOKED_CTX.with(|h| h.borrow_mut().insert(key)) {
        return;
    }
    DL_HOOKED.with(|h| h.set(true));
    let p = proxy.clone();
    util::log(|| "download handler attached".into());
    ctx.connect_download_started(move |_, dl| {
        let gid = NEXT_DL.with(|n| {
            let v = n.get();
            n.set(v + 1);
            v
        });
        util::log(|| format!("download {gid} started: {:?}", dl.request().and_then(|r| r.uri())));
        DOWNLOADS.with(|m| m.borrow_mut().insert(gid, dl.clone()));
        let assigned = std::rc::Rc::new(Cell::new(false));
        // The destination is chosen by `dl_started` (through wry); list the download once it is.
        let p1 = p.clone();
        let a1 = assigned.clone();
        dl.connect_destination_notify(move |d| {
            let Some(dest) = d.destination() else { return };
            if a1.get() {
                return;
            }
            a1.set(true);
            let path = dest_path(&dest);
            util::log(|| format!("download {gid} saving to {}", path.display()));
            let uri = d.request().and_then(|r| r.uri()).map(|u| u.to_string()).unwrap_or_default();
            let resp = d.response();
            let mime = resp.as_ref().and_then(|r| r.mime_type()).map(|m| m.to_string()).unwrap_or_default();
            let total = resp.as_ref().map(|r| r.content_length() as i64).filter(|t| *t > 0).unwrap_or(-1);
            run(&p1, move |app| app.on_gtk_download(gid, uri, path, mime, total));
        });
        let p2 = p.clone();
        let last = Cell::new(std::time::Instant::now());
        dl.connect_received_data(move |d, _| {
            if last.get().elapsed().as_millis() < 250 {
                return;
            }
            last.set(std::time::Instant::now());
            let got = d.received_data_length() as i64;
            let total = d.response().map(|r| r.content_length() as i64).filter(|t| *t > 0).unwrap_or(-1);
            run(&p2, move |app| app.on_gtk_download_progress(gid, got, total));
        });
        let p3 = p.clone();
        let failed = std::rc::Rc::new(Cell::new(false));
        let f2 = failed.clone();
        dl.connect_failed(move |_, err| {
            util::log(|| format!("download {gid} failed: {}", err.message()));
            f2.set(true);
            let canceled = err.message().to_lowercase().contains("cancel");
            let msg = err.message().to_string();
            run(&p3, move |app| app.on_gtk_download_done(gid, false, canceled, msg));
        });
        let p4 = p.clone();
        dl.connect_finished(move |d| {
            util::log(|| format!("download {gid} finished at {:?}", d.destination()));
            if !assigned.get() {
                // Saved by WebKit's own default: still list it in the organizer.
                let path = d.destination().map(|u| dest_path(&u)).unwrap_or_default();
                let uri = d.request().and_then(|r| r.uri()).map(|u| u.to_string()).unwrap_or_default();
                let total = d.received_data_length() as i64;
                run(&p4, move |app| app.on_gtk_download(gid, uri, path, String::new(), total));
            }
            if !failed.get() {
                run(&p4, move |app| app.on_gtk_download_done(gid, true, false, String::new()));
            }
            DOWNLOADS.with(|m| m.borrow_mut().remove(&gid));
        });
    });
}

/// A download destination as WebKit reports it: a path, or a `file://` URI on old versions.
fn dest_path(d: &str) -> std::path::PathBuf {
    if d.starts_with("file:") { util::path_from_file_url(d).unwrap_or_default() } else { std::path::PathBuf::from(d) }
}

pub fn cancel_download(gid: u64) {
    if let Some(d) = DOWNLOADS.with(|m| m.borrow().get(&gid).cloned()) {
        d.cancel();
    }
}

// ------------------------------------------------------------------ small helpers

pub fn set_muted(wv: &WebView, muted: bool) {
    wv.webview().set_is_muted(muted);
}

/// WebKitGTK can't freeze a page; sleeping tabs are released after a while instead.
pub fn try_suspend(_wv: &WebView) {}
pub fn resume(_wv: &WebView) {}

pub fn zoom_of(wv: &WebView) -> f64 {
    wv.webview().zoom_level()
}

pub fn set_zoom(wv: &WebView, z: f64) {
    wv.webview().set_zoom_level(z);
}

pub fn user_agent_of(wv: &WebView) -> Option<String> {
    WebViewExt::settings(&wv.webview()).and_then(|s| s.user_agent()).map(|u| u.to_string()).filter(|u| !u.is_empty())
}

pub fn can_nav(wv: &WebView) -> (bool, bool) {
    let w = wv.webview();
    (w.can_go_back(), w.can_go_forward())
}

pub fn go_back(wv: &WebView) {
    wv.webview().go_back();
}

pub fn go_forward(wv: &WebView) {
    wv.webview().go_forward();
}

pub fn source_of(wv: &WebView) -> String {
    wv.webview().uri().map(|u| u.to_string()).unwrap_or_default()
}

pub fn stop(wv: &WebView) {
    wv.webview().stop_loading();
}

pub fn clear_browsing_data(wv: &WebView) {
    let _ = wv.clear_all_browsing_data();
}

pub fn hard_reload(wv: &WebView, _proxy: &Proxy) {
    wv.webview().reload_bypass_cache();
}

pub fn find_start(wv: &WebView, _tab: u64, query: &str, case_sensitive: bool, _proxy: &Proxy) {
    if query.is_empty() {
        find_stop(wv);
        return;
    }
    if let Some(fc) = wv.webview().find_controller() {
        let mut opts = webkit2gtk::FindOptions::WRAP_AROUND;
        if !case_sensitive {
            opts |= webkit2gtk::FindOptions::CASE_INSENSITIVE;
        }
        fc.search(query, opts.bits(), 1000);
    }
}

pub fn find_next(wv: &WebView, _tab: u64, _query: &str, _case_sensitive: bool, _proxy: &Proxy) {
    if let Some(fc) = wv.webview().find_controller() {
        fc.search_next();
    }
}

pub fn find_prev(wv: &WebView, _tab: u64, _query: &str, _case_sensitive: bool, _proxy: &Proxy) {
    if let Some(fc) = wv.webview().find_controller() {
        fc.search_previous();
    }
}

pub fn find_stop(wv: &WebView) {
    if let Some(fc) = wv.webview().find_controller() {
        fc.search_finish();
    }
}

pub fn get_nav_history(_wv: &WebView, proxy: &Proxy, f: impl FnOnce(&mut crate::app::App, Result<String, String>) + Send + 'static) {
    run(proxy, move |app| f(app, Err("unsupported".into())));
}

pub fn nav_to_history_entry(_wv: &WebView, _entry_id: i64, _proxy: &Proxy) {}

pub fn capture_mhtml(_wv: &WebView, proxy: &Proxy, f: impl FnOnce(&mut crate::app::App, Result<String, String>) + Send + 'static) {
    run(proxy, move |app| f(app, Err("unsupported".into())));
}

/// Visible area or whole page as PNG (delivered on the main loop).
pub fn snapshot(wv: &WebView, full: bool, proxy: &Proxy, f: impl FnOnce(&mut crate::app::App, Option<Vec<u8>>) + Send + 'static) {
    let p = proxy.clone();
    let region = if full { webkit2gtk::SnapshotRegion::FullDocument } else { webkit2gtk::SnapshotRegion::Visible };
    wv.webview().snapshot(region, webkit2gtk::SnapshotOptions::NONE, None::<&gtk::gio::Cancellable>, move |res| {
        let png = res.ok().and_then(surface_png);
        run(&p, move |app| f(app, png));
    });
}

fn surface_png(s: gtk::cairo::Surface) -> Option<Vec<u8>> {
    let mut img = gtk::cairo::ImageSurface::try_from(s).ok()?;
    img.flush();
    let (w, h, stride) = (img.width() as usize, img.height() as usize, img.stride() as usize);
    let data = img.data().ok()?;
    let mut rgba = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            let i = y * stride + x * 4;
            // ARGB32 premultiplied, little endian: B G R A
            let (b, g, r, a) = (data[i] as u32, data[i + 1] as u32, data[i + 2] as u32, data[i + 3] as u32);
            let un = |c: u32| if a == 0 { 0 } else { ((c * 255 + a / 2) / a).min(255) as u8 };
            rgba.extend_from_slice(&[un(r), un(g), un(b), a as u8]);
        }
    }
    drop(data);
    let im = image::RgbaImage::from_raw(w as u32, h as u32, rgba)?;
    let mut out = std::io::Cursor::new(Vec::new());
    im.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

/// Whether any WebKit context forwards downloads to RUB yet.
pub fn downloads_hooked() -> bool {
    DL_HOOKED.with(|h| h.get())
}
