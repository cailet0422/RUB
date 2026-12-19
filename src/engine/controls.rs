//! Servo owns each form control or dialog until we resolve or drop it. Keep the
//! responder in its originating delegate and send only inert data to RUB's UI.
//! The popup sequence protects against delayed replies from a previous menu.

use std::collections::HashSet;
use std::rc::Weak;

use serde_json::{Value, json};
use servo::{
    ContextMenu, ContextMenuAction, ContextMenuItem, DeviceIntRect, EmbedderControl,
    EmbedderControlId, RgbColor, SelectElementOptionOrOptgroup, SimpleDialog,
};

use super::WebView;
use super::delegate::Delegate;
use crate::app::App;
use crate::hooks::{self, Src};
use crate::protocol;

// Servo 0.9 opens the picker on mousedown, then dismisses it on the
// resulting focus event (HTMLSelectElement::handle_event). Complete the
// normal focus change before the default action opens the picker.
pub(super) const SELECT_FOCUS_SCRIPT: &str = r#"
window.addEventListener("mousedown", event => {
    const field = event.target;
    if (event.isTrusted && event.button === 0 && !event.defaultPrevented &&
        field instanceof HTMLSelectElement && !field.disabled && document.activeElement !== field) {
        field.focus({preventScroll: true});
    }
});
"#;

#[derive(Clone, Copy)]
pub(crate) struct ControlOwner {
    src: Src,
    id: EmbedderControlId,
    document: u64,
    visibility: u64,
}

impl ControlOwner {
    fn active(self, app: &App) -> Option<&WebView> {
        let view = app.src_wv(self.src)?;
        let win = app.wins.iter().find(|w| w.id == app.cur)?;
        let current = match self.src {
            Src::Tab(tab) => tab == win.active,
            Src::Ui(id) => id == win.id,
            _ => false,
        };
        (current
            && view.matches_document(self.id.webview_id, self.document)
            && view.layer.visible()
            && view.layer.visibility_epoch() == self.visibility)
            .then_some(view)
    }

    fn take(self, app: &App) -> Option<EmbedderControl> {
        let view = app.src_wv(self.src)?;
        let mut pending = view.delegate.pending_control.borrow_mut();
        pending.take_if(|control| control.id() == self.id)
    }
}

impl Delegate {
    pub(super) fn show_control(&self, view: servo::WebView, control: EmbedderControl) {
        // The popup's own menus are rendered inline, without nesting webviews.
        if !matches!(self.src, Src::Tab(_) | Src::Ui(_))
            || matches!(control, EmbedderControl::Tooltip(_))
            || control.id().webview_id != view.id()
        {
            return;
        }
        let Some(layer) = self.layer.get().and_then(Weak::upgrade) else {
            return;
        };
        let owner = ControlOwner {
            src: self.src,
            id: control.id(),
            document: self.epoch.get(),
            visibility: layer.visibility_epoch(),
        };
        self.pending_control.replace(Some(control));
        hooks::run(&self.proxy, move |app| app.open_control(owner));
    }

    pub(super) fn cancel_control(&self) {
        let Some(control) = self.pending_control.take() else {
            return;
        };
        let id = control.id();
        hooks::run(&self.proxy, move |app| {
            if app.popup.control.is_some_and(|owner| owner.id == id) {
                app.hide_popup();
            }
        });
        // Servo sends the original value (pickers) or Cancel (dialogs) on drop.
    }
}

impl App {
    fn open_control(&mut self, owner: ControlOwner) {
        let Some(view) = owner.active(self) else {
            owner.take(self);
            return;
        };
        let (data, anchor, align) = {
            let pending = view.delegate.pending_control.borrow();
            let Some(control) = pending.as_ref().filter(|c| c.id() == owner.id) else {
                return;
            };
            describe(view, control)
        };
        self.open_popup("engine_control", data, anchor, align, false);
        if self.popup.kind == "engine_control"
            && let Some(popup) = &self.popup.wv
        {
            popup.layer.control_owner.set(Some(owner.id.webview_id));
            self.popup.control = Some(owner);
        } else {
            // A failed overlay allocation must not leave a script blocked in alert().
            owner.take(self);
            if self.popup.kind == "engine_control" {
                self.hide_popup();
            }
        }
    }

    pub(crate) fn dismiss_control(&mut self) {
        if let Some(popup) = &self.popup.wv {
            popup.layer.control_owner.set(None);
        }
        if let Some(owner) = self.popup.control.take() {
            owner.take(self);
        }
    }

    pub(crate) fn engine_control(&mut self, m: &Value) {
        if !self.popup.visible
            || self.popup.kind != "engine_control"
            || m["seq"].as_u64() != Some(self.popup.seq)
        {
            return;
        }
        let Some(owner) = self.popup.control.take() else {
            return;
        };
        let control = owner.take(self);
        // Restore page focus before dispatching input, change or clipboard events.
        self.hide_popup();
        if m["accept"] != true || owner.active(self).is_none() {
            return;
        }
        match control {
            Some(EmbedderControl::SelectElement(mut picker)) => {
                let Some(ids) = selection(
                    picker.options(),
                    picker.allow_select_multiple(),
                    &picker.selected_options(),
                    &m["selected"],
                ) else {
                    return;
                };
                picker.select(ids);
                picker.submit();
            }
            Some(EmbedderControl::ColorPicker(mut picker)) => {
                if let Some(rgb) = m["color"].as_str().and_then(parse_color) {
                    let changed = picker.current_color().is_none_or(|old| {
                        (old.red, old.green, old.blue) != (rgb.red, rgb.green, rgb.blue)
                    });
                    picker.select(Some(rgb));
                    picker.submit();
                    if changed && let Some(view) = owner.active(self) {
                        notify_color_change(view, rgb);
                    }
                }
            }
            Some(EmbedderControl::SimpleDialog(mut dialog)) => {
                if let SimpleDialog::Prompt(prompt) = &mut dialog {
                    let Some(value) = m["value"].as_str() else {
                        return;
                    };
                    prompt.set_current_value(value);
                }
                dialog.confirm();
            }
            Some(EmbedderControl::ContextMenu(menu)) => {
                let Some(index) = m["item"].as_u64().and_then(|n| usize::try_from(n).ok()) else {
                    return;
                };
                self.context_action(owner, menu, index);
            }
            _ => {}
        }
    }

    fn context_action(&mut self, owner: ControlOwner, menu: ContextMenu, index: usize) {
        let Some(view) = owner.active(self) else {
            return;
        };
        let Some(ContextMenuItem::Item {
            action,
            enabled: true,
            ..
        }) = menu.items().get(index)
        else {
            return;
        };
        let action = *action;
        if !allowed(view, &menu, action) {
            return;
        }
        use ContextMenuAction::*;
        match action {
            OpenLinkInNewWebView | OpenImageInNewView => {
                // Use the URL captured at right-click, never a URL supplied by
                // the UI or a replacement href assigned while the menu was up.
                let Some(url) = menu_url(&menu, action) else {
                    return;
                };
                let Src::Tab(tab) = owner.src else { return };
                self.new_tab(Some(url.as_str()), false, Some(tab));
            }
            CopyLink | CopyImageLink => {
                if let Some(url) = menu_url(&menu, action) {
                    view.inner()
                        .clipboard_delegate()
                        .set_text(view.inner().clone(), url.to_string());
                }
            }
            GoBack => hooks::go_back(view),
            GoForward => hooks::go_forward(view),
            Reload => view.reload(),
            Cut | Copy | Paste | SelectAll => menu.select(action),
        }
    }
}

fn menu_url(menu: &ContextMenu, action: ContextMenuAction) -> Option<&url::Url> {
    use ContextMenuAction::*;
    match action {
        OpenLinkInNewWebView | CopyLink => menu.element_info().link_url.as_ref(),
        OpenImageInNewView | CopyImageLink => menu.element_info().image_url.as_ref(),
        _ => None,
    }
}

fn openable(url: &url::Url) -> bool {
    matches!(url.scheme(), "http" | "https") && !protocol::is_reserved(url)
}

fn allowed(view: &WebView, menu: &ContextMenu, action: ContextMenuAction) -> bool {
    use ContextMenuAction::*;
    let tab = matches!(view.delegate.src, Src::Tab(_));
    match action {
        OpenLinkInNewWebView | OpenImageInNewView => {
            tab && menu_url(menu, action).is_some_and(openable)
        }
        CopyLink | CopyImageLink => menu_url(menu, action).is_some(),
        GoBack => tab && view.inner().can_go_back(),
        GoForward => tab && view.inner().can_go_forward(),
        Reload => tab,
        _ => true,
    }
}

fn anchor(layer: DeviceIntRect, point: DeviceIntRect, scale: f64) -> [f64; 4] {
    let x = |dx: i32| (layer.min.x as f64 + dx.clamp(0, layer.width()) as f64) / scale;
    let y = |dy: i32| (layer.min.y as f64 + dy.clamp(0, layer.height()) as f64) / scale;
    [
        x(point.min.x),
        y(point.min.y),
        x(point.max.x),
        y(point.max.y),
    ]
}

fn describe(view: &WebView, control: &EmbedderControl) -> (Value, [f64; 4], &'static str) {
    let rect = view.layer.rect();
    let scale = view.layer.owner.scale_factor();
    let at = |position| anchor(rect, position, scale);
    match control {
        EmbedderControl::SelectElement(picker) => {
            let a = at(picker.position());
            let data = json!({
                "type": "select", "options": picker.options(), "selected": picker.selected_options(),
                "multiple": picker.allow_select_multiple(), "width": a[2] - a[0],
            });
            (data, a, "left")
        }
        EmbedderControl::ColorPicker(picker) => {
            let color = picker
                .current_color()
                .map(|c| format!("#{:02x}{:02x}{:02x}", c.red, c.green, c.blue));
            (
                json!({ "type": "color", "color": color }),
                at(picker.position()),
                "left",
            )
        }
        EmbedderControl::SimpleDialog(dialog) => {
            let (kind, default) = match dialog {
                SimpleDialog::Alert(_) => ("alert", ""),
                SimpleDialog::Confirm(_) => ("confirm", ""),
                SimpleDialog::Prompt(prompt) => ("prompt", prompt.current_value()),
            };
            let site = view
                .inner()
                .url()
                .map(|url| url.origin().ascii_serialization())
                .filter(|origin| origin != "null");
            let data = json!({
                "type": kind, "site": site, "message": dialog.message(), "value": default,
            });
            let y = rect.min.y as f64 / scale + 20.0;
            (
                data,
                [rect.min.x as f64 / scale, y, rect.max.x as f64 / scale, y],
                "center",
            )
        }
        EmbedderControl::ContextMenu(menu) => {
            let items: Vec<_> = menu.items().iter().map(|item| match item {
                ContextMenuItem::Item { action, enabled, .. } =>
                    json!({ "action": action, "enabled": *enabled && allowed(view, menu, *action) }),
                ContextMenuItem::Separator => Value::Null,
            }).collect();
            (
                json!({"type": "menu", "items": items}),
                at(menu.position()),
                "left",
            )
        }
        _ => unreachable!("IME, file pickers and tooltips are handled by the delegate"),
    }
}

// Servo 0.9's ColorInputType::handle_color_picker_response updates the value
// without dispatching input or change. Wait for that native update and only
// notify the field if it still owns focus. These DOM events grant no gesture.
fn notify_color_change(view: &WebView, rgb: RgbColor) {
    let color = format!("#{:02x}{:02x}{:02x}", rgb.red, rgb.green, rgb.blue);
    view.evaluate_script(&format!(
        r#"
        (() => {{
            const field = document.activeElement;
            if (!(field instanceof HTMLInputElement) || field.type !== 'color') return;
            let attempts = 12;
            function notify() {{
                if (document.activeElement !== field || field.type !== 'color') return;
                if (field.value !== '{color}') {{
                    if (--attempts > 0) requestAnimationFrame(notify);
                    return;
                }}
                field.dispatchEvent(new Event('input', {{bubbles: true, composed: true}}));
                field.dispatchEvent(new Event('change', {{bubbles: true}}));
            }}
            notify();
        }})()
    "#
    ));
}

fn parse_color(value: &str) -> Option<RgbColor> {
    let value = value.strip_prefix('#')?;
    if value.len() != 6 || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(value, 16).ok()?;
    Some(RgbColor {
        red: (n >> 16) as u8,
        green: (n >> 8) as u8,
        blue: n as u8,
    })
}

fn selection(
    options: &[SelectElementOptionOrOptgroup],
    multiple: bool,
    original: &[usize],
    reply: &Value,
) -> Option<Vec<usize>> {
    let ids = reply.as_array()?;
    if !multiple && ids.len() != 1 {
        return None;
    }
    let mut requested: HashSet<usize> = ids
        .iter()
        .map(|n| usize::try_from(n.as_u64()?).ok())
        .collect::<Option<_>>()?;
    if requested.len() != ids.len() {
        return None;
    }
    let original: HashSet<_> = original.iter().copied().collect();
    let mut result = Vec::new();
    // Servo uses the option id, independent of any surrounding optgroups.
    for option in options.iter().flat_map(|entry| match entry {
        SelectElementOptionOrOptgroup::Option(item) => std::slice::from_ref(item),
        SelectElementOptionOrOptgroup::Optgroup { options, .. } => options.as_slice(),
    }) {
        let selected = requested.remove(&option.id);
        if option.is_disabled && (selected || multiple) && selected != original.contains(&option.id)
        {
            return None;
        }
        if selected {
            result.push(option.id);
        }
    }
    requested.is_empty().then_some(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use servo::{DeviceIntPoint, SelectElementOption};

    #[test]
    fn selectors_validate_grouped_options_and_preserve_disabled_items() {
        let option = |id, disabled| SelectElementOption {
            id,
            label: id.to_string(),
            is_disabled: disabled,
        };
        let options = [
            SelectElementOptionOrOptgroup::Option(option(0, false)),
            SelectElementOptionOrOptgroup::Optgroup {
                label: "group".into(),
                options: vec![option(1, true), option(2, false), option(3, false)],
            },
        ];
        let single = |values| selection(&options, false, &[0], &values);
        assert_eq!(single(json!([2])), Some(vec![2]));
        for invalid in [
            json!([]),
            json!([4]),
            json!([1]),
            json!([2, 3]),
            json!(["2"]),
        ] {
            assert_eq!(single(invalid), None);
        }
        let multi = |values| selection(&options, true, &[1, 2], &values);
        assert_eq!(multi(json!([3, 1, 0])), Some(vec![0, 1, 3]));
        assert_eq!(multi(json!([3, 1, 3])), None);
        assert_eq!(multi(json!([2])), None);
        assert_eq!(selection(&options, true, &[0], &json!([])), Some(vec![]));
    }

    #[test]
    fn color_reply_requires_exact_rgb_hex() {
        let color = parse_color("#00A4fF").unwrap();
        assert_eq!((color.red, color.green, color.blue), (0, 164, 255));
        for value in [
            "#fff",
            "#111111ff",
            "#+fffff",
            "#11é12",
            "abcdef",
            "#ffffff ",
        ] {
            assert!(parse_color(value).is_none());
        }
    }

    #[test]
    fn a_context_menu_cannot_open_privileged_or_script_urls() {
        for value in [
            "javascript:alert(1)",
            "file:///test",
            "data:text/html,x",
            "https://rub.invalid./settings",
            "https://rub.invalid:443/chrome",
        ] {
            assert!(!openable(&url::Url::parse(value).unwrap()));
        }
        assert!(openable(&url::Url::parse("https://example.com/").unwrap()));
    }

    #[test]
    fn control_anchor_uses_local_device_pixels_and_clips_to_the_page() {
        let rect = |x1, y1, x2, y2| {
            DeviceIntRect::new(DeviceIntPoint::new(x1, y1), DeviceIntPoint::new(x2, y2))
        };
        let page = rect(15, 150, 1515, 900);
        assert_eq!(
            anchor(page, rect(15, 30, 45, 60), 1.5),
            [20., 120., 40., 140.]
        );
        assert_eq!(
            anchor(page, rect(-5, -7, 1700, 780), 1.5),
            [10., 100., 1010., 600.]
        );
    }
}
