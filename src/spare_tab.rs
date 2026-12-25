//! Creating a webview holds the UI thread for a good part of a second. One hidden
//! webview is prepared while RUB is idle, so opening a tab only has to load the page.

use wry::WebView;

use crate::app::App;
use crate::hooks::{self, WinKind, ctx, next_tab_id};

/// Quiet seconds before a spare is built.
const DELAY: u8 = 3;

pub struct SpareTab {
    ready: Option<(u64, isize, WebView)>,
    wait: u8,
}

impl Default for SpareTab {
    fn default() -> Self {
        SpareTab { ready: None, wait: DELAY }
    }
}

impl App {
    /// A prepared webview for a new tab of a normal window, with the tab id it was built for.
    pub(crate) fn take_spare(&mut self, kind: WinKind, hwnd: isize) -> Option<(u64, WebView)> {
        self.spare_tab.wait = DELAY;
        if kind != WinKind::Normal {
            return None;
        }
        let (id, parent, wv) = self.spare_tab.ready.take()?;
        if parent != hwnd && !hooks::reparent_tab(&wv, id, hwnd) {
            forget(id);
            return None;
        }
        Some((id, wv))
    }

    pub(crate) fn spare_view(&self) -> Option<&WebView> {
        self.spare_tab.ready.as_ref().map(|(_, _, wv)| wv)
    }

    /// Settings are baked into a webview when it is built, and it dies with its parent window.
    pub(crate) fn drop_spare(&mut self) {
        self.spare_tab.wait = DELAY;
        if let Some((id, _, wv)) = self.spare_tab.ready.take() {
            forget(id);
            drop(wv);
        }
    }

    pub(crate) fn tick_spare(&mut self) {
        if crate::tab_sleep::system_under_pressure() {
            self.drop_spare();
            return;
        }
        if self.spare_tab.ready.is_some() {
            return;
        }
        let win = self.cw();
        let (kind, hwnd) = (win.kind, win.hwnd);
        let busy = win.window.is_minimized() || self.tab(win.active).is_none_or(|t| t.loading);
        if kind != WinKind::Normal || busy {
            return;
        }
        if self.spare_tab.wait > 0 {
            self.spare_tab.wait -= 1;
            return;
        }
        let id = next_tab_id();
        let bounds = self.content_rect_of(self.cur_id());
        match ctx().map(|c| hooks::build_tab(&c, id, None, bounds, false, hwnd, kind, None)) {
            Some(Ok(wv)) => self.spare_tab.ready = Some((id, hwnd, wv)),
            _ => {
                forget(id);
                self.spare_tab.wait = u8::MAX;
            }
        }
    }
}

fn forget(id: u64) {
    crate::passwords::forget(id);
    hooks::forget_tab(id);
}
