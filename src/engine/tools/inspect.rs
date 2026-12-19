//! A read-only, host-bound DOM inspector. The requesting page cannot choose
//! a target or supply script, selectors, or navigation commands.

use serde_json::Value;

use super::STATE;
use crate::app::App;
use crate::hooks::{Src, run};
use crate::protocol::ORIGIN;

#[derive(Clone, Copy)]
pub(super) struct Target {
    panel: Src,
    source: Src,
    id: servo::WebViewId,
    epoch: u64,
}

impl Target {
    fn page(self, app: &App) -> Option<&super::WebView> {
        app.src_wv(self.source).filter(|v| !v.privileged() && v.matches_document(self.id, self.epoch))
    }
}

// Servo may coalesce visibility events. Drop even a hidden panel's old text
// when its owner closes, navigates or gets discarded.
pub(super) fn expire(app: &App) {
    let mut expired = Vec::new();
    STATE.with_borrow_mut(|views| {
        for (panel_id, state) in views {
            if let Some(target) = state.inspector_target
                && target.page(app).is_none()
            {
                expired.push((target.panel, *panel_id));
                state.inspector_target = None;
            }
        }
    });
    for (panel, id) in expired {
        if let Some(view) = app.src_wv(panel).filter(|v| v.privileged() && v.inner().id() == id) {
            view.evaluate_script("window.BRRR?._recv({type:'inspect_expired'})");
        }
    }
}

impl App {
    pub(crate) fn open_inspector(&mut self) {
        self.hide_popups();
        let opener = self.active();
        // Bind to one document, even when a later navigation reuses the
        // original tab ID or an inspector page is opened from session history.
        let target = self.active_wv().filter(|v| !v.privileged()).map(|v| (v.inner().id(), v.document_epoch()));
        let tab = self.new_tab(Some(&format!("{ORIGIN}/inspect")), true, Some(opener));
        if let Some(view) = self.src_wv(Src::Tab(tab)).filter(|v| v.privileged()) {
            let target = target.map(|(id, epoch)| Target { panel: Src::Tab(tab), source: Src::Tab(opener), id, epoch });
            STATE.with_borrow_mut(|state| state.entry(view.inner().id()).or_default().inspector_target = target);
        }
    }

    pub(crate) fn inspect_read(&self, reply: Option<(Src, u64)>) {
        let Some((src @ Src::Tab(_), rid)) = reply else {
            return;
        };
        let Some(panel) = self
            .src_wv(src)
            .filter(|v| v.privileged() && v.inner().url().is_some_and(|u| u.as_str() == format!("{ORIGIN}/inspect")))
        else {
            return;
        };
        let panel_id = panel.inner().id();
        let panel_epoch = panel.document_epoch();
        let target = STATE.with_borrow(|state| state.get(&panel_id)?.inspector_target);
        let Some(target) = target else {
            self.respond(src, rid, Value::Null);
            return;
        };
        let Some(page) = target.page(self) else {
            self.respond(src, rid, Value::Null);
            return;
        };
        let proxy = self.proxy.clone();
        page.evaluate_script_with_callback(include_str!("../inspect.js"), move |value| {
            let data = if value.len() <= 2 * 1024 * 1024 { Value::String(value) } else { Value::Null };
            run(&proxy, move |app| {
                if app.src_wv(src).is_some_and(|v| v.matches_document(panel_id, panel_epoch)) {
                    let current = target.page(app).is_some();
                    app.respond(src, rid, if current { data } else { Value::Null });
                }
            });
        });
    }
}
