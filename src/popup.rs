//! Popups (menus, suggestions, toasts, extension popups).
//!
//! - Windows: owned top-level windows, so they can float above the page content.
//! - Linux: one overlay webview inside the browser window (works on Wayland too,
//!   where applications can't place their own windows).

use std::time::Instant;

use serde_json::{Value, json};
use tao::event_loop::EventLoop;
use tao::window::WindowId;
use crate::app::App;
use crate::hooks::{self, Proxy, Src, UserEvent};
use crate::protocol::ORIGIN;
#[cfg(windows)]
use {crate::hooks::run, crate::protocol, wry::WebViewBuilder};

#[cfg(windows)]
use {
    std::cell::RefCell,
    tao::dpi::{LogicalPosition, LogicalSize},
    tao::platform::windows::{WindowBuilderExtWindows, WindowExtWindows},
    tao::window::{Window, WindowBuilder},
    windows::Win32::Foundation::HWND,
    windows::Win32::Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute},
    windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook},
    windows::Win32::UI::WindowsAndMessaging::{EVENT_SYSTEM_FOREGROUND, SW_HIDE, SW_SHOW, SW_SHOWNOACTIVATE, ShowWindow, WINEVENT_OUTOFCONTEXT},
    wry::{WebViewBuilderExtWindows, WebViewExtWindows},
};

pub struct PopupWin {
    #[cfg(windows)]
    pub win: Window,
    /// Windows: the popup's HWND. Linux: the browser window it is shown in.
    pub hwnd: isize,
    pub wv: Option<wry::WebView>,
    pub kind: String,
    pub visible: bool,
    pub noactivate: bool,
    pub anchor: [f64; 4],
    pub align: String,
    pub seq: u64,
    pub closed: Option<(String, Instant)>,
    pub ready: bool,
    pub queue: Vec<String>,
}

impl PopupWin {
    #[cfg(windows)]
    pub fn new(event_loop: &EventLoop<UserEvent>, owner: isize, _role: &str) -> PopupWin {
        let win = WindowBuilder::new()
            .with_title("RUB")
            .with_decorations(false)
            .with_visible(false)
            .with_resizable(false)
            .with_owner_window(owner)
            .with_skip_taskbar(true)
            .with_undecorated_shadow(true)
            .with_focused(false)
            .with_inner_size(LogicalSize::new(320.0, 200.0))
            .build(event_loop)
            .expect("popup window");
        let hwnd = win.hwnd();
        unsafe {
            let pref = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(HWND(hwnd as _), DWMWA_WINDOW_CORNER_PREFERENCE, &pref as *const _ as _, std::mem::size_of_val(&pref) as u32);
        }
        Self::with(hwnd, Some(win))
    }

    #[cfg(not(windows))]
    pub fn new(_event_loop: &EventLoop<UserEvent>, owner: isize, _role: &str) -> PopupWin {
        Self::with(owner, None)
    }

    fn with(hwnd: isize, #[cfg(windows)] win: Option<Window>, #[cfg(not(windows))] _win: Option<()>) -> PopupWin {
        PopupWin {
            #[cfg(windows)]
            win: win.expect("popup window"),
            hwnd,
            wv: None,
            kind: String::new(),
            visible: false,
            noactivate: false,
            anchor: [0.0; 4],
            align: "left".into(),
            seq: 0,
            closed: None,
            ready: false,
            queue: vec![],
        }
    }

    /// Is this native window the popup's own?
    pub fn owns(&self, id: WindowId) -> bool {
        #[cfg(windows)]
        return self.win.id() == id;
        #[cfg(not(windows))]
        {
            let _ = id;
            false
        }
    }

    /// Re-own the popup so it floats above another browser window.
    pub fn set_owner(&mut self, owner: isize) {
        #[cfg(windows)]
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::{GWLP_HWNDPARENT, SetWindowLongPtrW};
            SetWindowLongPtrW(HWND(self.hwnd as _), GWLP_HWNDPARENT, owner);
        }
        #[cfg(not(windows))]
        {
            if self.hwnd != owner {
                if let Some(wv) = &self.wv {
                    hooks::reparent_overlay(wv, owner);
                }
                self.hwnd = owner;
            }
        }
    }

    pub fn hide(&mut self) {
        if self.visible {
            // Win32 directly: tao doesn't know about SW_SHOWNOACTIVATE shows.
            #[cfg(windows)]
            unsafe {
                let _ = ShowWindow(HWND(self.hwnd as _), SW_HIDE);
            }
            #[cfg(not(windows))]
            if let Some(wv) = &self.wv {
                let _ = wv.set_visible(false);
            }
            self.visible = false;
            self.closed = Some((self.kind.clone(), Instant::now()));
        }
    }
}

#[cfg(windows)]
thread_local! {
    static FG_PROXY: RefCell<Option<Proxy>> = const { RefCell::new(None) };
}

#[cfg(windows)]
unsafe extern "system" fn fg_proc(_h: HWINEVENTHOOK, _ev: u32, hwnd: HWND, _o: i32, _c: i32, _t: u32, _time: u32) {
    let h = hwnd.0 as isize;
    FG_PROXY.with(|p| {
        if let Some(p) = &*p.borrow() {
            run(p, move |app| app.on_foreground(h));
        }
    });
}

/// Hide popups when another window comes to the front.
pub fn install_foreground_hook(proxy: &Proxy) {
    #[cfg(windows)]
    {
        FG_PROXY.with(|p| *p.borrow_mut() = Some(proxy.clone()));
        unsafe {
            SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(fg_proc), 0, 0, WINEVENT_OUTOFCONTEXT);
        }
    }
    #[cfg(not(windows))]
    let _ = proxy;
}

/// Kinds that toggle closed when their button is clicked again.
fn toggles(kind: &str) -> bool {
    !matches!(kind, "omni" | "toast" | "capture_region")
}

pub struct Origin {
    pub x: f64,
    pub y: f64,
}

impl App {
    /// Where popup coordinates start: the screen position of the window's client
    /// area on Windows, the window itself on Linux (popups live inside it).
    pub fn client_origin(&self) -> Origin {
        #[cfg(windows)]
        {
            let w = self.win(self.popup_win).unwrap_or(self.cw());
            let scale = w.window.scale_factor();
            let mut pt = windows::Win32::Foundation::POINT { x: 0, y: 0 };
            unsafe {
                let _ = windows::Win32::Graphics::Gdi::ClientToScreen(HWND(w.hwnd as _), &mut pt);
            }
            Origin { x: pt.x as f64 / scale, y: pt.y as f64 / scale }
        }
        #[cfg(not(windows))]
        Origin { x: 0.0, y: 0.0 }
    }

    /// Area popups must stay inside: the monitor (Windows) or the window (Linux).
    fn popup_area(&self) -> Option<(f64, f64, f64, f64)> {
        #[cfg(windows)]
        {
            let m = self.cw().window.current_monitor()?;
            let ms = m.scale_factor();
            let mp = m.position().to_logical::<f64>(ms);
            let msz = m.size().to_logical::<f64>(ms);
            Some((mp.x, mp.y, msz.width, msz.height))
        }
        #[cfg(not(windows))]
        {
            let (w, h) = self.size();
            Some((0.0, 0.0, w, h))
        }
    }

    pub fn ensure_popup_wv(&mut self) {
        if self.popup.wv.is_some() {
            return;
        }
        let code = hooks::ctx().map(|c| c.dark.get()).unwrap_or(0);
        let bg = if code == 2 { (40, 42, 47, 255) } else { (255, 255, 255, 255) };
        #[cfg(windows)]
        {
            let p = self.proxy.clone();
            let proto = self.proto.clone();
            let wv = WebViewBuilder::new()
                .with_environment(self.env.clone())
                .with_browser_extensions_enabled(true)
                .with_profile_name("brrrui")
                .with_theme(hooks::theme_of(code))
                .with_background_color(bg)
                .with_default_context_menus(false)
                .with_browser_accelerator_keys(false)
                .with_hotkeys_zoom(false)
                .with_devtools(cfg!(debug_assertions))
                .with_url(format!("{ORIGIN}/popup"))
                .with_asynchronous_custom_protocol("rub".into(), move |_id, req, resp| protocol::handle(proto.clone(), req, resp))
                .with_ipc_handler(move |req| {
                    let url = req.uri().to_string();
                    let _ = p.send_event(UserEvent::Ipc { src: Src::Popup, url, body: req.into_body() });
                })
                .build(&hooks::Parent(self.popup.hwnd));
            if let Ok(wv) = wv {
                hooks::attach_accel(&wv, Src::Popup, &self.proxy);
                self.popup.wv = Some(wv);
            }
        }
        #[cfg(not(windows))]
        {
            let owner = self.win(self.popup_win).map(|w| w.hwnd).unwrap_or(self.popup.hwnd);
            self.popup.hwnd = owner;
            self.popup.wv = hooks::build_overlay(owner, &format!("{ORIGIN}/popup?os=linux"), bg, code, &self.proxy, Src::Popup);
        }
    }

    pub fn popup_ready(&mut self) {
        crate::util::log(|| format!("popup ready, {} queued", self.popup.queue.len()));
        self.popup.ready = true;
        let st = serde_json::to_value(&self.store.settings).unwrap_or_default();
        if let Some(wv) = &self.popup.wv {
            let _ = wv.evaluate_script(&format!("P.settings({st})"));
            for js in self.popup.queue.drain(..) {
                let _ = wv.evaluate_script(&js);
            }
        }
    }

    pub fn popup_eval(&mut self, js: &str) {
        if self.popup.ready {
            if let Some(wv) = &self.popup.wv {
                let _ = wv.evaluate_script(js);
            }
        } else {
            self.popup.queue.push(js.to_string());
        }
    }

    /// anchor: [left, top, right, bottom] in main-window logical coordinates.
    pub fn open_popup(&mut self, kind: &str, data: Value, anchor: [f64; 4], align: &str, noactivate: bool) {
        if toggles(kind) {
            if let Some((k, t)) = &self.popup.closed {
                if k == kind && t.elapsed().as_millis() < 350 {
                    self.popup.closed = None;
                    return;
                }
            }
            if self.popup.visible && self.popup.kind == kind && !self.popup.noactivate {
                self.hide_popup();
                return;
            }
        }
        if self.cw().window.is_minimized() {
            return;
        }
        if self.popup_win != self.cur_id() {
            if self.popup.visible {
                self.hide_popup();
            }
            self.popup_win = self.cur_id();
            let owner = self.cw().hwnd;
            self.popup.set_owner(owner);
            self.ext_popup.set_owner(owner);
        }
        self.ensure_popup_wv();
        self.popup.seq += 1;
        self.popup.kind = kind.to_string();
        self.popup.anchor = anchor;
        self.popup.align = align.to_string();
        self.popup.noactivate = noactivate;
        let seq = self.popup.seq;
        let msg = json!({ "seq": seq, "kind": kind, "data": data });
        self.popup_eval(&format!("P.show({msg})"));
    }

    /// Re-render the current popup with new data (same kind) without moving focus.
    pub fn update_popup(&mut self, kind: &str, data: Value) {
        if self.popup.kind != kind {
            return;
        }
        let msg = json!({ "seq": self.popup.seq, "kind": kind, "data": data });
        self.popup_eval(&format!("P.show({msg})"));
    }

    pub fn on_popup_size(&mut self, seq: u64, w: f64, h: f64) {
        crate::util::log(|| format!("popup size seq={seq}/{} {w}x{h} kind={}", self.popup.seq, self.popup.kind));
        if seq != self.popup.seq {
            return;
        }
        let ip = self.client_origin();
        let (x, y, w, h) = if self.popup.kind == "capture_region" {
            let b = self.content_box();
            (ip.x + b[0], ip.y + b[1], b[2] - b[0], b[3] - b[1])
        } else {
            let a = self.popup.anchor;
            let w = w.clamp(60.0, 900.0);
            let h = h.clamp(20.0, 760.0);
            let mut x = ip.x
                + match self.popup.align.as_str() {
                    "right" => a[2] - w,
                    "center" => (a[0] + a[2]) / 2.0 - w / 2.0,
                    _ => a[0],
                };
            let mut y = ip.y + a[3] + 4.0;
            if let Some((mx, my, mw, mh)) = self.popup_area() {
                x = x.clamp(mx + 4.0, (mx + mw - w - 4.0).max(mx + 4.0));
                if y + h > my + mh - 4.0 {
                    let up = ip.y + a[1] - h - 4.0;
                    y = if up > my { up } else { (my + mh - h - 4.0).max(my) };
                }
            }
            (x, y, w, h)
        };
        self.show_popup_at(x, y, w, h);
    }

    #[cfg(windows)]
    fn show_popup_at(&mut self, x: f64, y: f64, w: f64, h: f64) {
        self.popup.win.set_inner_size(LogicalSize::new(w, h));
        self.popup.win.set_outer_position(LogicalPosition::new(x, y));
        if !self.popup.visible || self.popup.noactivate {
            let how = if self.popup.noactivate { SW_SHOWNOACTIVATE } else { SW_SHOW };
            unsafe {
                let _ = ShowWindow(HWND(self.popup.hwnd as _), how);
            }
        }
        if !self.popup.noactivate {
            self.popup.win.set_focus();
            if let Some(wv) = &self.popup.wv {
                let _ = wv.focus();
            }
        }
        self.popup.visible = true;
    }

    #[cfg(not(windows))]
    fn show_popup_at(&mut self, x: f64, y: f64, w: f64, h: f64) {
        let Some(wv) = &self.popup.wv else { return };
        if !self.popup.visible {
            hooks::raise(wv);
        }
        let _ = wv.set_bounds(crate::app::rect(x, y, w, h));
        let _ = wv.set_visible(true);
        if !self.popup.noactivate {
            let _ = wv.focus();
        }
        self.popup.visible = true;
    }

    pub fn hide_popup(&mut self) {
        if self.popup.visible {
            let had_focus = !self.popup.noactivate;
            self.popup.hide();
            // Linux: the popup is a view inside the window; give the keyboard back to the page.
            #[cfg(not(windows))]
            if had_focus {
                if let Some(wv) = self.active_wv() {
                    let _ = wv.focus();
                }
            }
            #[cfg(windows)]
            let _ = had_focus;
            self.popup_eval("P.hidden()");
            if self.popup.kind == "capture_region" {
                if let Ok(mut c) = self.proto.capture.lock() {
                    *c = None;
                }
            }
        }
    }

    pub fn hide_popups(&mut self) {
        self.hide_popup();
        self.hide_ext_popup();
    }

    pub fn hide_ext_popup(&mut self) {
        if self.ext_popup.visible {
            self.ext_popup.hide();
            // Free the extension page; it is recreated on next open.
            self.ext_popup.wv = None;
        }
    }

    pub fn on_foreground(&mut self, h: isize) {
        if self.popup.visible && !self.popup.noactivate && h != self.popup.hwnd {
            self.hide_popup();
        }
        if self.ext_popup.visible && h != self.ext_popup.hwnd {
            self.hide_ext_popup();
        }
        if let Some(w) = self.wins.iter().find(|w| w.hwnd == h) {
            self.cur = w.id;
        }
        let owner = self.win(self.popup_win).map(|w| w.hwnd).unwrap_or(0);
        if self.popup.visible && self.popup.noactivate && self.popup.kind == "omni" && h != owner && h != self.popup.hwnd {
            self.hide_popup();
        }
    }

    /// Another browser window was activated.
    pub fn on_foreground_window(&mut self, _wid: u64) {
        if self.popup.visible && self.popup.kind != "toast" {
            self.hide_popup();
        }
        self.hide_ext_popup();
    }

    /// Linux: the popup lost keyboard focus (the user clicked elsewhere).
    pub fn on_popup_blur(&mut self) {
        if self.popup.visible && !self.popup.noactivate && self.popup.kind != "capture_region" {
            self.hide_popup();
        }
    }

    pub fn show_toast(&mut self, data: Value) {
        if (self.popup.visible && !self.popup.noactivate) || self.ext_popup.visible || self.cw().window.is_minimized() {
            return;
        }
        if self.popup.visible && self.popup.kind == "omni" {
            return;
        }
        let (w, _) = self.size();
        let top = self.top_h();
        self.open_popup("toast", data, [w - 12.0, top, w - 12.0, top + 4.0], "right", true);
    }

    /// Open an extension's action popup (chrome-extension://id/popup.html).
    #[cfg(windows)]
    pub fn open_ext_popup(&mut self, ext_id: &str, anchor: [f64; 4]) {
        if let Some((k, t)) = &self.ext_popup.closed {
            if k == ext_id && t.elapsed().as_millis() < 350 {
                self.ext_popup.closed = None;
                return;
            }
        }
        self.hide_popup();
        if self.popup_win != self.cur_id() {
            self.popup_win = self.cur_id();
            let owner = self.cw().hwnd;
            self.popup.set_owner(owner);
            self.ext_popup.set_owner(owner);
        }
        let Some(info) = self.store.exts.items.iter().find(|e| e.id == ext_id).cloned() else { return };
        if info.popup.is_empty() {
            if !info.options.is_empty() {
                let u = format!("chrome-extension://{}/{}", info.id, info.options.trim_start_matches('/'));
                let a = self.active();
                self.new_tab(Some(&u), true, Some(a));
            } else {
                self.toast("info", json!({ "text": "ext_no_popup", "name": info.name }));
            }
            return;
        }
        let url = format!("chrome-extension://{}/{}", info.id, info.popup.trim_start_matches('/'));
        self.ext_popup.wv = None;
        self.ext_popup.kind = ext_id.to_string();
        self.ext_popup.anchor = anchor;
        let p = self.proxy.clone();
        let p2 = self.proxy.clone();
        let wv = WebViewBuilder::new()
            .with_environment(self.env.clone())
            .with_browser_extensions_enabled(true)
            .with_theme(hooks::theme_of(hooks::ctx().map(|c| c.dark.get()).unwrap_or(0)))
            .with_url(&url)
            .with_on_page_load_handler(move |ev, _| {
                if matches!(ev, wry::PageLoadEvent::Finished) {
                    run(&p, |app| app.measure_ext_popup());
                }
            })
            .with_new_window_req_handler(move |u, _| {
                run(&p2, move |app| {
                    app.hide_ext_popup();
                    app.new_tab(Some(&u), true, None);
                });
                wry::NewWindowResponse::Deny
            })
            .build(&hooks::Parent(self.ext_popup.hwnd));
        let Ok(wv) = wv else { return };
        hooks::attach_accel(&wv, Src::ExtPopup, &self.proxy);
        unsafe {
            use webview2_com::WindowCloseRequestedEventHandler;
            let p = self.proxy.clone();
            let mut tok = 0i64;
            let _ = wv.webview().add_WindowCloseRequested(
                &WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
                    run(&p, |app| app.hide_ext_popup());
                    Ok(())
                })),
                &mut tok,
            );
        }
        self.ext_popup.wv = Some(wv);
        // Show a small placeholder size right away; it is resized after load.
        self.place_ext_popup(360.0, 120.0);
    }

    /// Extensions need WebView2 (Windows).
    #[cfg(not(windows))]
    pub fn open_ext_popup(&mut self, _ext_id: &str, _anchor: [f64; 4]) {
        self.toast("info", json!({ "text": "linux_unsupported" }));
    }

    #[cfg(windows)]
    fn place_ext_popup(&mut self, w: f64, h: f64) {
        let ip = self.client_origin();
        let a = self.ext_popup.anchor;
        let mut x = ip.x + a[2] - w;
        let y = ip.y + a[3] + 4.0;
        if let Some((mx, _, mw, _)) = self.popup_area() {
            x = x.clamp(mx + 4.0, (mx + mw - w - 4.0).max(mx + 4.0));
        }
        self.ext_popup.win.set_inner_size(LogicalSize::new(w, h));
        self.ext_popup.win.set_outer_position(LogicalPosition::new(x, y));
        if !self.ext_popup.visible {
            unsafe {
                let _ = ShowWindow(HWND(self.ext_popup.hwnd as _), SW_SHOW);
            }
            self.ext_popup.win.set_focus();
            self.ext_popup.visible = true;
        }
        if let Some(wv) = &self.ext_popup.wv {
            let _ = wv.focus();
        }
    }

    pub fn measure_ext_popup(&mut self) {
        #[cfg(windows)]
        {
            let p = self.proxy.clone();
            if let Some(wv) = &self.ext_popup.wv {
                let _ = wv.evaluate_script_with_callback(
                    "(function(){var d=document.documentElement,b=document.body||d;return [Math.max(d.scrollWidth,b.scrollWidth),Math.max(d.scrollHeight,b.scrollHeight)]})()",
                    move |res| {
                        let v: Value = serde_json::from_str(&res).unwrap_or(Value::Null);
                        let w = v.get(0).and_then(Value::as_f64).unwrap_or(360.0);
                        let h = v.get(1).and_then(Value::as_f64).unwrap_or(400.0);
                        run(&p, move |app| {
                            if app.ext_popup.visible {
                                app.place_ext_popup(w.clamp(40.0, 800.0), h.clamp(30.0, 600.0));
                            }
                        });
                    },
                );
            }
        }
    }
}
