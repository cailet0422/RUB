//! A popup is an on-demand overlay in its owning window's compositor.
use std::time::Instant;

use serde_json::{Value, json};
use crate::engine::{WebView, ViewSpec};
use crate::app::App;
use crate::hooks::{self, Src, WinKind};
use crate::protocol::ORIGIN;
pub struct PopupWin {
    pub(crate) review: Option<crate::extensions::Review>,
    pub(crate) control: Option<crate::engine::controls::ControlOwner>,
    pub hwnd: isize,
    pub wv: Option<WebView>,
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
    pub fn new(hwnd: isize) -> Self {
        PopupWin {
            review: None,
            control: None,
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

    /// Recreate an overlay when switching between rendering contexts.
    pub fn set_owner(&mut self, owner: isize) {
        if self.hwnd != owner {
            self.hide();
            self.wv.take();
            self.queue.clear();
            self.ready = false;
            self.hwnd = owner;
        }
    }
    pub fn hide(&mut self) {
        if self.visible {
            if let Some(wv) = &self.wv {
                let _ = wv.set_visible(false);
            }
            self.visible = false;
            self.closed = Some((self.kind.clone(), Instant::now()));
        }
    }
}

/// Kinds that toggle closed when their button is clicked again.
fn toggles(kind: &str) -> bool {
    !matches!(kind, "omni" | "toast" | "capture_region" | "find" | "engine_control" | "ext_review")
}

pub struct Origin {
    pub x: f64,
    pub y: f64,
}

impl App {
    pub fn client_origin(&self) -> Origin {
        Origin { x: 0.0, y: 0.0 }
    }

    fn popup_area(&self) -> Option<(f64, f64, f64, f64)> {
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
        let owner = self.win(self.popup_win).map(|w| w.hwnd).unwrap_or(self.popup.hwnd);
        self.popup.hwnd = owner;
        self.popup.wv = WebView::new(&self.env, &self.proto, ViewSpec {
            src: Src::Popup,
            url: &format!("{ORIGIN}/popup?os={}", std::env::consts::OS),
            bounds: crate::app::rect(0.0, 0.0, 900.0, 760.0),
            visible: false, parent: owner, kind: WinKind::Normal, scope: None, theme: code,
        }).inspect_err(|e| crate::util::log(|| format!("popup: {e}"))).ok();
        if let Some(wv) = &self.popup.wv { wv.set_background_color(bg); }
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

    pub fn release_idle_popup(&mut self) {
        if self.popup.kind.is_empty() && !self.popup.visible
            && self.popup.closed.as_ref().is_some_and(|(_, t)| t.elapsed().as_secs() > 45) {
            self.popup.wv.take();
            self.popup.queue.clear();
            self.popup.closed = None;
            self.popup.ready = false;
        }
    }

    pub fn popup_eval(&mut self, js: &str) {
        if self.popup.wv.is_none() { return; }
        if self.popup.ready {
            if let Some(wv) = &self.popup.wv {
                let _ = wv.evaluate_script(js);
            }
        } else {
            // Only the latest layout of a menu can be displayed. In particular,
            // avoid laying out every intermediate keystroke in the address bar.
            if js.starts_with("P.show(") || self.popup.queue.len() >= 32 {
                self.popup.queue.clear();
            }
            self.popup.queue.push(js.to_string());
        }
    }

    /// anchor: [left, top, right, bottom] in main-window logical coordinates.
    pub fn open_popup(&mut self, kind: &str, data: Value, anchor: [f64; 4], align: &str, noactivate: bool) {
        if matches!(self.popup.kind.as_str(), "engine_control" | "ext_review") { self.hide_popup(); }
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
        if self.cw().window.is_minimized().unwrap_or(false) {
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
                let is_ctx = matches!(self.popup.kind.as_str(), "tab_menu" | "bm_menu" | "tabbar_menu" | "addr_menu" | "engine_control");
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

    fn show_popup_at(&mut self, x: f64, y: f64, w: f64, h: f64) {
        let Some(wv) = &self.popup.wv else { return };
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
        self.popup.queue.clear();
        let had_focus = !self.popup.noactivate;
        let was_visible = self.popup.visible;
        let was_kind = std::mem::take(&mut self.popup.kind);
        if was_visible {
            self.popup.kind = was_kind.clone();
            self.popup.hide();
            self.popup.kind.clear();
        }
        if !was_visible { self.popup.closed = Some((was_kind.clone(), Instant::now())); }
        if was_kind == "engine_control" { self.dismiss_control(); }
        if was_kind == "ext_review" { self.cancel_extension_review(); }
        if was_kind == "find" {
            self.stop_find_highlight();
        }
        if was_kind == "addr_menu" {
            self.ui_send("addr_edit", json!({ "action": "cancel" }));
        }
        // Return keyboard focus to the page when the popup itself was active.
        if had_focus && was_visible {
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

    /// A click outside the overlay takes focus away from it.
    pub fn on_popup_blur(&mut self) {
        if self.popup.visible && !self.popup.noactivate && self.popup.kind != "capture_region" {
            self.hide_popup();
        }
    }

    pub fn show_toast(&mut self, data: Value) {
        if (self.popup.visible && !self.popup.noactivate) || self.ext_popup.visible || self.cw().window.is_minimized().unwrap_or(false) {
            return;
        }
        if self.popup.visible && self.popup.kind == "omni" {
            return;
        }
        let (w, _) = self.size();
        let top = self.top_h();
        self.open_popup("toast", data, [w - 12.0, top, w - 12.0, top + 4.0], "right", true);
    }

    pub fn open_ext_popup(&mut self, id: &str, anchor: [f64; 4]) {
        self.open_extension_action(id, anchor);
    }
}
