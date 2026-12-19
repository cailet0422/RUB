//! Toolbar actions are unprivileged Servo overlays. No shell IPC or shared
//! document is involved in opening a popup or its settings.
use super::runtime;
use crate::app::{App, rect};
use crate::engine::{ViewSpec, WebView};
use crate::hooks::{Src, ctx, run};

fn bounds((width, height): (f64, f64), anchor: [f64; 4], size: [f64; 2]) -> [f64; 4] {
    let w = size[0].clamp(180.0, 680.0).min((width - 12.0).max(1.0));
    let y = (anchor[3] + 4.0).clamp(0.0, (height - 48.0).max(0.0));
    let h = size[1].clamp(48.0, 600.0).min((height - y - 6.0).max(1.0));
    let x = (anchor[2] - w).clamp(6.0, (width - w - 6.0).max(6.0));
    [x, y, w, h]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn action_stays_inside_the_owner_and_limits_large_documents() {
        let anchor = [996., 40., 1024., 76.];
        assert_eq!(bounds((1024., 768.), anchor, [4800., 900.]), [338., 80., 680., 600.]);
        assert_eq!(bounds((288., 216.), anchor, [4800., 900.]), [6., 80., 276., 130.]);
    }
}

impl App {
    pub(crate) fn open_extension_options(&mut self, id: &str) {
        if self.env.private {
            return;
        }
        let Some(e) = self.store.exts.items.iter().find(|e| e.id == id && e.enabled) else { return };
        if let Some(url) = runtime::page(e, &e.options) {
            self.new_tab(Some(&url), true, Some(self.active()));
        }
    }

    pub(crate) fn open_extension_action(&mut self, id: &str, anchor: [f64; 4]) {
        if self.env.private || !anchor.iter().all(|x| x.is_finite()) {
            return;
        }
        let Some(e) = self.store.exts.items.iter().find(|e| e.id == id && e.enabled) else { return };
        if e.popup.is_empty() {
            if e.options.is_empty() {
                self.open_page("extensions");
            } else {
                self.open_extension_options(id);
            }
            return;
        }
        let Some(url) = runtime::page(e, &e.popup) else { return };
        let repeat = self.ext_popup.visible && self.ext_popup.kind == id && self.popup_win == self.cur_id();
        self.hide_popups();
        if repeat {
            return;
        }
        self.popup_win = self.cur_id();
        let parent = self.cw().hwnd;
        self.popup.set_owner(parent);
        self.ext_popup.set_owner(parent);
        let [x, y, w, h] = bounds(self.size(), anchor, [360.0, 320.0]);
        let spec = ViewSpec {
            src: Src::ExtPopup,
            url: &url,
            bounds: rect(x, y, w, h),
            visible: true,
            parent,
            kind: self.cw().kind,
            scope: None,
            theme: ctx().map_or(0, |c| c.dark.get()),
        };
        let Ok(view) = WebView::new(&self.env, &self.proto, spec) else { return };
        self.ext_popup.kind = id.to_owned();
        self.ext_popup.anchor = anchor;
        self.ext_popup.visible = true;
        view.focus();
        self.ext_popup.wv = Some(view);
    }

    pub(crate) fn resize_extension_popup(&mut self) {
        let Some(view) = self.ext_popup.wv.as_ref() else { return };
        let proxy = self.proxy.clone();
        let (id, epoch) = (view.inner().id(), view.document_epoch());
        let measure = r#"(() => {
            const body = document.body;
            if (!body) return null;
            const r = body.getBoundingClientRect();
            const style = getComputedStyle(body);
            const margin = name => parseFloat(style[name]) || 0;
            return [Math.ceil(Math.max(r.width, body.scrollWidth) + margin('marginLeft') + margin('marginRight')),
                    Math.ceil(Math.max(r.height, body.scrollHeight) + margin('marginTop') + margin('marginBottom'))];
        })()"#;
        view.evaluate_script_with_callback(measure, move |value| {
            let Ok(size) = serde_json::from_str::<[f64; 2]>(&value) else { return };
            run(&proxy, move |app| {
                if !app.ext_popup.visible || app.wins.is_empty() || app.popup_win != app.cur_id() {
                    return;
                }
                let Some(view) = app.ext_popup.wv.as_ref().filter(|v| v.matches_document(id, epoch)) else { return };
                let [x, y, w, h] = bounds(app.size(), app.ext_popup.anchor, size);
                view.set_bounds(rect(x, y, w, h));
            });
        });
    }
}
