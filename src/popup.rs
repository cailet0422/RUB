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
    tao::dpi::{LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize},
    tao::platform::windows::{WindowBuilderExtWindows, WindowExtWindows},
    tao::window::{Window, WindowBuilder},
    windows::Win32::Foundation::HWND,
    windows::Win32::Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute},
    windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST},
    windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook},
    windows::Win32::UI::WindowsAndMessaging::{
        EVENT_SYSTEM_FOREGROUND, GA_ROOT, GetAncestor, GetForegroundWindow, SW_HIDE, SW_SHOW, SW_SHOWNOACTIVATE,
        SetForegroundWindow, SetWindowPos, ShowWindow, SWP_NOACTIVATE, SWP_NOZORDER, WINEVENT_OUTOFCONTEXT,
    },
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
    #[cfg(windows)]
    focused_seq: Option<u64>,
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
            #[cfg(windows)]
            focused_seq: None,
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
            if let Some(wv) = &self.wv {
                let _ = wv.set_visible(false);
            }
            self.visible = false;
            #[cfg(windows)]
            { self.focused_seq = None; }
            self.closed = Some((self.kind.clone(), Instant::now()));
        }
    }
}

#[cfg(windows)]
thread_local! {
    static FG_PROXY: RefCell<Option<Proxy>> = const { RefCell::new(None) };
}

#[cfg(windows)]
unsafe extern "system" fn fg_proc(_h: HWINEVENTHOOK, _ev: u32, _hwnd: HWND, _o: i32, _c: i32, _t: u32, _time: u32) {
    FG_PROXY.with(|p| {
        if let Some(p) = &*p.borrow() {
            run(p, |app| {
                // A queued foreground notification can predate the popup it would dismiss.
                let h = unsafe { GetAncestor(GetForegroundWindow(), GA_ROOT) }.0 as isize;
                app.on_foreground(h);
            });
        }
    });
}

/// The Windows Hello and passkey dialogs belong to the page or popup that asked for them.
#[cfg(windows)]
fn is_security_prompt(h: isize) -> bool {
    let mut name = [0u16; 64];
    let n = unsafe { windows::Win32::UI::WindowsAndMessaging::GetClassNameW(HWND(h as _), &mut name) };
    String::from_utf16_lossy(&name[..n.max(0) as usize]) == "Credential Dialog Xaml Host"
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
    !matches!(kind, "omni" | "toast" | "capture_region" | "find")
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
            let owner = self.win(self.popup_win).unwrap_or(self.cw());
            let scale = owner.window.scale_factor();
            let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            let monitor = unsafe { MonitorFromWindow(HWND(owner.hwnd as _), MONITOR_DEFAULTTONEAREST) };
            if !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
                return None;
            }
            let work = info.rcWork;
            Some((
                f64::from(work.left) / scale, f64::from(work.top) / scale,
                f64::from(work.right - work.left) / scale, f64::from(work.bottom - work.top) / scale,
            ))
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
                .with_bounds(crate::app::rect(0.0, 0.0, 320.0, 200.0))
                .with_url(format!("{ORIGIN}/popup"))
                .with_asynchronous_custom_protocol("rub".into(), move |_id, req, resp| protocol::handle(proto.clone(), req, resp))
                .with_ipc_handler(move |req| {
                    let url = req.uri().to_string();
                    let _ = p.send_event(UserEvent::Ipc { src: Src::Popup, url, body: req.into_body() });
                })
                .build_as_child(&hooks::Parent(self.popup.hwnd));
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
        if !noactivate {
            self.hide_ext_popup();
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
        if self.popup.visible && self.popup.kind == "find" && kind != "find" {
            self.stop_find_highlight();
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
            let area = self.popup_area();
            let max_w = area.map(|(_, _, mw, _)| (mw - 16.0).max(120.0)).unwrap_or(1200.0);
            let max_h = area.map(|(_, _, _, mh)| (mh - 16.0).max(120.0)).unwrap_or(1200.0);
            let w = w.clamp(60.0, max_w);
            let mut h = h.clamp(20.0, max_h);
            let mut x = ip.x
                + match self.popup.align.as_str() {
                    "right" => a[2] - w,
                    "center" => (a[0] + a[2]) / 2.0 - w / 2.0,
                    _ => a[0],
                };
            let gap = if self.popup.kind == "find" { 0.0 } else { 4.0 };
            let y_below = ip.y + a[3] + gap;
            let mut y = y_below;
            if let Some((mx, my, mw, mh)) = area {
                x = x.clamp(mx + 4.0, (mx + mw - w - 4.0).max(mx + 4.0));
                let work_bottom = my + mh - 6.0;
                let work_top = my + 6.0;
                let space_below = (work_bottom - y_below).max(0.0);
                let space_above = (ip.y + a[1] - gap - work_top).max(0.0);
                let is_ctx = matches!(self.popup.kind.as_str(), "tab_menu" | "bm_menu" | "tabbar_menu" | "addr_menu");
                if is_ctx {
                    if h <= space_below {
                        y = y_below.max(work_top);
                    } else if h <= space_above {
                        y = (ip.y + a[1] - gap - h).max(work_top);
                    } else if space_below >= space_above {
                        h = space_below.max(120.0).min(h);
                        y = y_below.max(work_top);
                    } else {
                        h = space_above.max(120.0).min(h);
                        y = (ip.y + a[1] - gap - h).max(work_top);
                    }
                } else if h <= space_below {
                    y = y_below.max(work_top);
                } else if space_below >= 180.0 || space_below >= space_above {
                    // Keep toolbar panels anchored below their button and scroll internally.
                    h = space_below.max(120.0).min(h);
                    y = y_below.max(work_top);
                } else {
                    h = space_above.max(120.0).min(h);
                    y = (ip.y + a[1] - gap - h).max(work_top);
                }
            }
            (x, y, w, h)
        };
        self.show_popup_at(x, y, w, h);
    }

    #[cfg(windows)]
    fn popup_frame_insets(hwnd: HWND) -> (i32, i32, i32, i32) {
        use windows::Win32::Foundation::{POINT, RECT};
        use windows::Win32::Graphics::Gdi::ClientToScreen;
        use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, GetWindowRect};
        let mut wr = RECT::default();
        let mut cr = RECT::default();
        let mut origin = POINT { x: 0, y: 0 };
        unsafe {
            if GetWindowRect(hwnd, &mut wr).is_err() || GetClientRect(hwnd, &mut cr).is_err() {
                return (0, 0, 0, 0);
            }
            let _ = ClientToScreen(hwnd, &mut origin);
        }
        let left = (origin.x - wr.left).max(0);
        let top = (origin.y - wr.top).max(0);
        let extra_w = ((wr.right - wr.left) - (cr.right - cr.left)).max(0);
        let extra_h = ((wr.bottom - wr.top) - (cr.bottom - cr.top)).max(0);
        (left, top, extra_w, extra_h)
    }

    #[cfg(windows)]
    fn set_popup_client_rect(hwnd: HWND, x: i32, y: i32, w: i32, h: i32) -> (i32, i32) {
        use windows::Win32::Foundation::RECT;
        use windows::Win32::UI::WindowsAndMessaging::GetClientRect;
        let (left, top, extra_w, extra_h) = Self::popup_frame_insets(hwnd);
        unsafe {
            let _ = SetWindowPos(hwnd, None, x - left, y - top, w + extra_w, h + extra_h, SWP_NOACTIVATE | SWP_NOZORDER);
        }
        let mut cr = RECT::default();
        if unsafe { GetClientRect(hwnd, &mut cr) }.is_ok() {
            let cw = cr.right - cr.left;
            let ch = cr.bottom - cr.top;
            if cw != w || ch != h {
                // Re-adjust once if moving onto a monitor with a different DPI changed the non-client frame.
                let (left2, top2, extra_w2, extra_h2) = Self::popup_frame_insets(hwnd);
                unsafe {
                    let _ = SetWindowPos(hwnd, None, x - left2, y - top2, w + extra_w2, h + extra_h2, SWP_NOACTIVATE | SWP_NOZORDER);
                    let _ = GetClientRect(hwnd, &mut cr);
                }
            }
            return ((cr.right - cr.left).max(1), (cr.bottom - cr.top).max(1));
        }
        (w.max(1), h.max(1))
    }

    #[cfg(windows)]
    fn show_popup_at(&mut self, x: f64, y: f64, w: f64, h: f64) {
        let owner = self.win(self.popup_win).unwrap_or(self.cw());
        let scale = owner.window.scale_factor();
        let position = LogicalPosition::new(x, y).to_physical::<i32>(scale);
        let size = LogicalSize::new(w, h).to_physical::<i32>(scale);
        let hwnd = HWND(self.popup.hwnd as _);
        let (cw, ch) = Self::set_popup_client_rect(hwnd, position.x, position.y, size.width, size.height);
        if let Some(wv) = &self.popup.wv {
            let _ = wv.set_bounds(wry::Rect {
                position: PhysicalPosition::<i32>::new(0, 0).into(),
                size: PhysicalSize::<i32>::new(cw, ch).into(),
            });
            let _ = wv.set_visible(true);
        }
        if !self.popup.visible {
            let how = if self.popup.noactivate { SW_SHOWNOACTIVATE } else { SW_SHOW };
            unsafe { let _ = ShowWindow(hwnd, how); }
        }
        self.popup.visible = true;
        if !self.popup.noactivate && self.popup.focused_seq != Some(self.popup.seq) {
            self.popup.focused_seq = Some(self.popup.seq);
            unsafe { let _ = SetForegroundWindow(hwnd); }
            if let Some(wv) = &self.popup.wv {
                let _ = wv.focus();
            }
        }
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
        // Always advance seq so an in-flight `popup_size` measurement cannot re-show a dismissed popup.
        self.popup.seq += 1;
        let had_active = self.popup.visible || !self.popup.kind.is_empty();
        if !had_active {
            return;
        }
        let had_focus = !self.popup.noactivate;
        let was_visible = self.popup.visible;
        let was_kind = std::mem::take(&mut self.popup.kind);
        #[cfg(windows)]
        let popup_was_fg = was_visible && unsafe { GetAncestor(GetForegroundWindow(), GA_ROOT).0 as isize == self.popup.hwnd };
        if was_visible {
            self.popup.kind = was_kind.clone();
            self.popup.hide();
            self.popup.kind.clear();
        }
        if was_kind == "find" {
            self.stop_find_highlight();
        }
        if was_kind == "addr_menu" {
            self.ui_send("addr_edit", json!({ "action": "cancel" }));
        }
        // Return keyboard focus to the page when the popup itself was active.
        #[cfg(not(windows))]
        if had_focus && was_visible {
            if let Some(wv) = self.active_wv() {
                let _ = wv.focus();
            }
        }
        #[cfg(windows)]
        if had_focus && popup_was_fg {
            if let Some(w) = self.win(self.popup_win) {
                unsafe { let _ = SetForegroundWindow(HWND(w.hwnd as _)); }
            }
            if let Some(wv) = self.active_wv() {
                let _ = wv.focus();
            }
        }
        self.popup_eval("P.hidden()");
        if was_kind == "capture_region" {
            if let Ok(mut c) = self.proto.capture.lock() {
                *c = None;
            }
        }
    }

    pub fn hide_popups(&mut self) {
        self.hide_popup();
        self.hide_ext_popup();
    }

    pub fn hide_ext_popup(&mut self) {
        if self.ext_popup.wv.is_some() {
            self.ext_popup.hide();
            self.ext_popup.wv = None;
            self.ext_popup.seq += 1;
        }
    }

    pub fn on_foreground(&mut self, h: isize) {
        if h == 0 {
            return;
        }
        let owner = self.win(self.popup_win).map(|w| w.hwnd).unwrap_or(0);
        // Windows can briefly activate the owner on a WebView2 popup click.
        // Owner clicks are dismissed by their own input event instead.
        if self.popup.visible && !self.popup.noactivate && h != self.popup.hwnd && h != owner {
            self.hide_popup();
        }
        #[cfg(windows)]
        if self.ext_popup.visible {
            if h == self.ext_popup.hwnd {
                self.ext_popup.focused_seq = Some(self.ext_popup.seq);
            } else if h != owner && self.ext_popup.focused_seq == Some(self.ext_popup.seq) && !is_security_prompt(h) {
                self.hide_ext_popup();
            }
        }
        if let Some(w) = self.wins.iter().find(|w| w.hwnd == h) {
            self.cur = w.id;
            #[cfg(windows)]
            if self.address_left.take() == Some(w.id) && !hooks::mouse_button_down() {
                // Back from another app: keep typing where the user stopped.
                let _ = w.ui.focus();
            }
        }
        if self.popup.visible && self.popup.noactivate && self.popup.kind == "omni" && h != owner && h != self.popup.hwnd {
            self.hide_popup();
        }
    }

    /// The address bar lost focus. Windows gives it back to the page when the user returns
    /// from another app, so remember that it was the address bar.
    #[cfg(windows)]
    pub fn on_address_blur(&mut self, win: u64) {
        let front = unsafe { GetAncestor(GetForegroundWindow(), GA_ROOT) }.0 as isize;
        let ours = self.wins.iter().any(|w| w.hwnd == front) || front == self.popup.hwnd || front == self.ext_popup.hwnd;
        self.address_left = (!ours).then_some(win);
    }

    pub fn popup_owner_click(&mut self, win: u64) {
        if self.popup_win == win {
            self.hide_ext_popup();
        }
        if self.popup_win == win && (self.popup.visible || !self.popup.kind.is_empty()) && !self.popup.noactivate && self.popup.kind != "find" {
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
        use webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED;
        use webview2_com::{NavigationCompletedEventHandler, WindowCloseRequestedEventHandler};

        let same_popup = self.ext_popup.wv.is_some() && self.ext_popup.kind == ext_id && self.popup_win == self.cur_id();
        self.hide_ext_popup();
        if same_popup || self.cw().window.is_minimized() {
            return;
        }
        self.hide_popup();
        if self.popup_win != self.cur_id() {
            self.popup_win = self.cur_id();
            let owner = self.cw().hwnd;
            self.popup.set_owner(owner);
            self.ext_popup.set_owner(owner);
        }
        let Some(info) = self.store.exts.items.iter().find(|e| e.id == ext_id).cloned() else { return };
        if !self.ext_cache.iter().find(|ext| ext.id == ext_id).map_or(info.enabled, |ext| ext.enabled) {
            return;
        }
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
        self.ext_popup.seq += 1;
        let seq = self.ext_popup.seq;
        self.ext_popup.kind = ext_id.to_string();
        self.ext_popup.anchor = anchor;
        let size_proxy = self.proxy.clone();
        let link_proxy = self.proxy.clone();
        let extension = info.id.clone();
        let wv = WebViewBuilder::new()
            .with_environment(self.env.clone())
            .with_browser_extensions_enabled(true)
            .with_theme(hooks::theme_of(hooks::ctx().map(|c| c.dark.get()).unwrap_or(0)))
            .with_visible(false)
            .with_bounds(crate::app::rect(0.0, 0.0, 360.0, 120.0))
            .with_initialization_script(include_str!("extension_popup.js"))
            .with_ipc_handler(move |req| {
                if req.uri().scheme_str() != Some("chrome-extension") || req.uri().host() != Some(extension.as_str()) {
                    return;
                }
                let Ok([w, h]) = serde_json::from_str::<[f64; 2]>(req.body()) else { return };
                run(&size_proxy, move |app| {
                    if app.ext_popup.seq == seq && app.ext_popup.wv.is_some() {
                        app.place_ext_popup(w.clamp(40.0, 800.0), h.clamp(30.0, 600.0));
                    }
                });
            })
            .with_new_window_req_handler(move |u, features| {
                if crate::extensions::native_extension_popout(&u, features.size.is_some() || features.position.is_some()) {
                    return wry::NewWindowResponse::Allow;
                }
                run(&link_proxy, move |app| {
                    if app.ext_popup.seq != seq { return }
                    app.hide_ext_popup();
                    app.new_tab(Some(&u), true, None);
                });
                wry::NewWindowResponse::Deny
            })
            .build_as_child(&hooks::Parent(self.ext_popup.hwnd));
        let wv = match wv {
            Ok(wv) => wv,
            Err(err) => {
                crate::util::log(|| format!("extension popup WebView creation failed: {err}"));
                self.ext_popup_failed(seq);
                return;
            }
        };
        hooks::attach_accel(&wv, Src::ExtPopup, &self.proxy);
        let core = wv.webview();
        unsafe {
            let p = self.proxy.clone();
            let _ = core.add_WindowCloseRequested(
                &WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
                    run(&p, move |app| {
                        if app.ext_popup.seq == seq { app.hide_ext_popup(); }
                    });
                    Ok(())
                })),
                &mut 0,
            );
            let p = self.proxy.clone();
            let _ = core.add_NavigationCompleted(
                &NavigationCompletedEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else { return Ok(()) };
                    let mut ok = windows::core::BOOL::default();
                    args.IsSuccess(&mut ok)?;
                    if ok.as_bool() {
                        run(&p, move |app| {
                            if app.ext_popup.seq == seq && app.ext_popup.wv.is_some() && !app.ext_popup.visible {
                                app.place_ext_popup(360.0, 120.0);
                            }
                        });
                    } else {
                        let mut status = Default::default();
                        args.WebErrorStatus(&mut status)?;
                        if status != COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED {
                            crate::util::log(|| format!("extension popup navigation failed: {:?}", status));
                            run(&p, move |app| app.ext_popup_failed(seq));
                        }
                    }
                    Ok(())
                })),
                &mut 0,
            );
        }
        let result = wv.load_url(&url);
        self.ext_popup.wv = Some(wv);
        if let Err(err) = result {
            crate::util::log(|| format!("extension popup navigation could not start: {err}"));
            self.ext_popup_failed(seq);
        }
    }

    #[cfg(windows)]
    fn ext_popup_failed(&mut self, seq: u64) {
        if self.ext_popup.seq == seq {
            self.hide_ext_popup();
            self.toast("info", json!({ "text": "ext_popup_failed" }));
        }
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
        let mut y = ip.y + a[3] + 4.0;
        let mut w = w;
        let mut h = h;
        if let Some((mx, my, mw, mh)) = self.popup_area() {
            w = w.min((mw - 16.0).max(120.0));
            let space_below = (my + mh - y - 6.0).max(120.0);
            h = h.min(space_below);
            x = x.clamp(mx + 4.0, (mx + mw - w - 4.0).max(mx + 4.0));
            y = y.clamp(my + 4.0, (my + mh - h - 4.0).max(my + 4.0));
        }
        let owner = self.win(self.popup_win).unwrap_or(self.cw());
        let scale = owner.window.scale_factor();
        let position = LogicalPosition::new(x, y).to_physical::<i32>(scale);
        let size = LogicalSize::new(w, h).to_physical::<i32>(scale);
        let (cw, ch) = Self::set_popup_client_rect(HWND(self.ext_popup.hwnd as _), position.x, position.y, size.width, size.height);
        if let Some(wv) = &self.ext_popup.wv {
            let _ = wv.set_bounds(wry::Rect {
                position: PhysicalPosition::<i32>::new(0, 0).into(),
                size: PhysicalSize::<i32>::new(cw, ch).into(),
            });
            let _ = wv.set_visible(true);
        }
        if !self.ext_popup.visible {
            unsafe {
                let _ = ShowWindow(HWND(self.ext_popup.hwnd as _), SW_SHOW);
            }
            self.ext_popup.visible = true;
            self.ext_popup.win.set_focus();
            if let Some(wv) = &self.ext_popup.wv {
                let _ = wv.focus();
            }
        }
    }
}
