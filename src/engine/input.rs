//! Winit reports physical window coordinates. Route each event to one Servo
//! view in local device pixels, retaining its target across drags and touches.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use servo::{
    CompositionEvent, CompositionState, Cursor, DeviceIntRect, DevicePoint, EmbedderControlId,
    ImeEvent, InputEvent, InputMethodControl, InputMethodType, Modifiers, MouseButtonAction,
    MouseButtonEvent, MouseLeftViewportEvent, MouseMoveEvent, TouchEvent, TouchEventType, TouchId,
    TouchPointerType, WebViewId, WheelDelta, WheelEvent, WheelMode,
};
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::{
    DeviceId, ElementState, Ime, MouseButton, MouseScrollDelta, Touch, TouchPhase, WindowEvent,
};
use winit::keyboard::{ModifiersState, PhysicalKey};
use winit::window::{CursorIcon, ImePurpose, ResizeDirection, Window};

use super::compositor::{Compositor, Layer};
use crate::hooks::{Src, UserEvent, run};

mod keyboard;

type Position = PhysicalPosition<f64>;

/// A pointer release is a short-lived, single-use native gesture. Events
/// synthesized in a document never enter this path.
#[derive(Default)]
pub(super) struct Activation {
    release: Cell<Option<(Instant, MouseButton)>>,
    generation: Cell<u64>,
}

impl Activation {
    fn record(&self, button: MouseButton, pressed_at: u64) {
        // A navigation can replace the document between down and up, even
        // when it keeps the same WebView. Never transfer a gesture to it.
        if self.generation.get() == pressed_at {
            self.release.set(Some((Instant::now(), button)));
        }
    }

    fn take(&self) -> Option<MouseButton> {
        let (at, button) = self.release.take()?;
        (at.elapsed() < Duration::from_secs(1)).then_some(button)
    }

    pub(super) fn clear(&self) {
        self.generation.set(self.generation.get().wrapping_add(1));
        self.release.set(None);
    }
}

#[derive(Clone, Copy)]
pub(super) struct ImeField {
    id: EmbedderControlId,
    area: DeviceIntRect,
    purpose: ImePurpose,
}

struct Contact {
    device: DeviceId,
    native_id: u64,
    touch_id: TouchId,
    view: WebViewId,
    point: DevicePoint,
    tap: Option<Position>,
    generation: u64,
}

fn is_tap(origin: Position, current: Position, scale: f64) -> bool {
    // Match Servo's TOUCH_PAN_MIN_SCREEN_PX threshold on both axes.
    (origin.x - current.x)
        .abs()
        .max((origin.y - current.y).abs())
        <= 10. * scale
}

#[derive(Default)]
pub(super) struct Input {
    active: bool,
    focused: Option<WebViewId>,
    // A picker receives keyboard events while its owning DOM field retains
    // system focus. Blurring the field causes Servo to destroy the picker.
    retained: Option<WebViewId>,
    hovered: Option<WebViewId>,
    cursor: Option<Position>,
    capture: Option<WebViewId>,
    buttons: Vec<(MouseButton, u64)>,
    contacts: Vec<Contact>,
    next_touch_id: i32,
    modifiers: Modifiers,
    shortcuts: Vec<PhysicalKey>,
    ime: Option<EmbedderControlId>,
    ime_session: bool,
    composition: Composition,
}

impl Input {
    pub(super) fn new(active: bool) -> Self {
        Self {
            active,
            ..Self::default()
        }
    }

    pub(super) fn window_event(
        &mut self,
        owner: &Compositor,
        event: &WindowEvent,
    ) -> Option<(Src, &'static str)> {
        match event {
            WindowEvent::Focused(active) => self.window_focus(owner, *active),
            WindowEvent::ModifiersChanged(modifiers) => {
                self.modifiers = key_modifiers(modifiers.state())
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic,
                ..
            } => {
                if !is_synthetic
                    && self.active
                    && let Some(view) = self.keyboard_target(owner)
                {
                    return self.key(&view, event).map(|action| (view.src, action));
                }
            }
            WindowEvent::Ime(event) => {
                if self.active
                    && self.ime.is_some()
                    && let Some(view) = self.focused.and_then(|id| owner.layer(id))
                {
                    match event {
                        Ime::Enabled => self.ime_session = true,
                        Ime::Disabled => self.ime_session = false,
                        _ => {}
                    }
                    self.composition
                        .handle(event, |event| view.send(InputEvent::Ime(event)));
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = Some(*position);
                self.motion(owner, *position);
            }
            WindowEvent::CursorLeft { .. } if self.capture.is_none() => {
                self.cursor = None;
                self.hover(owner, None);
            }
            WindowEvent::MouseInput { state, button, .. } => self.mouse(owner, *state, *button),
            WindowEvent::MouseWheel { delta, .. } => {
                if let Some(position) = self.cursor
                    && let Some(view) = owner.hit_test(position)
                {
                    let delta = wheel_delta(*delta, owner.scale.get());
                    if self.modifiers.ctrl() && !self.modifiers.alt() && delta.y != 0.0 {
                        view.action(if delta.y > 0.0 { "zoom_in" } else { "zoom_out" });
                    } else {
                        let point = local(view.rect(), position);
                        // Servo performs the default scroll after JS has had a
                        // chance to cancel this wheel event.
                        view.send(InputEvent::Wheel(WheelEvent::new(
                            delta,
                            point.into(),
                            self.modifiers,
                        )));
                    }
                }
            }
            WindowEvent::PinchGesture { delta, .. } => {
                if let Some(position) = self.cursor
                    && let Some(view) = owner.hit_test(position)
                    && matches!(view.src, Src::Tab(_))
                    && delta.is_finite()
                {
                    view.view.adjust_pinch_zoom(
                        (1.0 + delta).clamp(0.1, 10.0) as f32,
                        local(view.rect(), position),
                    );
                }
            }
            WindowEvent::Touch(touch) => self.touch(owner, touch),
            _ => {}
        }
        None
    }

    fn keyboard_target(&mut self, owner: &Compositor) -> Option<Rc<Layer>> {
        if let Some(layer) = self.focused.and_then(|id| owner.layer(id)) {
            return Some(layer);
        }
        let layer = owner
            .find(|layer| matches!(layer.src, Src::Tab(_)))
            .or_else(|| owner.find(|layer| matches!(layer.src, Src::Ui(_))))?;
        self.focus(&layer);
        Some(layer)
    }

    fn window_focus(&mut self, owner: &Compositor, active: bool) {
        self.active = active;
        if active {
            if let Some(layer) = self.keyboard_target(owner) {
                layer.view.set_focused(true);
                self.sync_ime(&layer);
            }
        } else {
            if let Some(layer) = self.focused.and_then(|id| owner.layer(id)) {
                self.blur(&layer);
            }
            if let Some(layer) = self.retained.take().and_then(|id| owner.layer(id)) {
                layer.view.set_focused(false);
            }
            self.modifiers = Modifiers::empty();
            self.shortcuts.clear();
            self.buttons.clear();
            self.capture = None;
            self.hover(owner, None);
            for contact in self.contacts.drain(..) {
                if let Some(layer) = owner.layer(contact.view) {
                    layer.send_touch(TouchEventType::Cancel, &contact);
                }
            }
            dismiss_overlay(owner, None);
        }
    }

    pub(super) fn focus(&mut self, layer: &Layer) {
        if self.focused != Some(layer.view.id()) {
            if let Some(owner) = self.retained.take().and_then(|id| layer.owner.layer(id))
                && owner.view.id() != layer.view.id()
            {
                owner.view.set_focused(false);
            }
            if let Some(previous) = self.focused.and_then(|id| layer.owner.layer(id)) {
                if layer.control_owner.get() == Some(previous.view.id()) {
                    self.end_composition(&previous);
                    previous.activation.clear();
                    self.retained = Some(previous.view.id());
                } else {
                    self.blur(&previous);
                }
            }
            self.focused = Some(layer.view.id());
            layer.view.set_focused(self.active);
            self.sync_ime(layer);
        }
    }

    fn blur(&mut self, layer: &Layer) {
        layer.activation.clear();
        self.end_composition(layer);
        if self.ime.take().is_some() {
            layer.owner.window.set_ime_allowed(false);
        }
        layer.view.set_focused(false);
    }

    pub(super) fn detach(&mut self, layer: &Layer) {
        layer.activation.clear();
        let id = layer.view.id();
        if self.retained == Some(id) {
            self.retained = None;
            layer.view.set_focused(false);
        }
        if self.focused == Some(id) {
            self.blur(layer);
            self.focused = self.retained.take();
            if let Some(owner) = self.focused.and_then(|id| layer.owner.layer(id)) {
                self.sync_ime(&owner);
            }
        }
        if self.hovered == Some(id) {
            self.hovered = None;
            layer.mouse_leave();
            apply_cursor(&layer.owner.window, Cursor::Default);
        }
        if self.capture == Some(id) {
            self.buttons.clear();
            self.capture = None;
        }
        self.contacts.retain(|contact| {
            if contact.view == id {
                layer.send_touch(TouchEventType::Cancel, contact);
                false
            } else {
                true
            }
        });
    }

    fn hover(&mut self, owner: &Compositor, layer: Option<&Layer>) {
        let next = layer.map(|layer| layer.view.id());
        if self.hovered == next {
            return;
        }
        if let Some(old) = self.hovered.and_then(|id| owner.layer(id)) {
            old.mouse_leave();
        }
        self.hovered = next;
        apply_cursor(
            &owner.window,
            layer.map_or(Cursor::Default, |layer| layer.view.cursor()),
        );
    }

    fn target(&self, owner: &Compositor, position: Position) -> Option<Rc<Layer>> {
        match self.capture {
            Some(id) => owner.layer(id),
            None => owner.hit_test(position),
        }
    }

    fn resize_edge(&self, owner: &Compositor, position: Position) -> Option<ResizeDirection> {
        // The Win32 client covers the entire undecorated window. Test the
        // cached dimensions first to avoid native queries over page content.
        if !cfg!(windows) || self.capture.is_some() || !self.contacts.is_empty() {
            return None;
        }
        let edge = frame_edge(position, owner.size.get(), owner.scale.get())?;
        let window = &owner.window;
        (!window.is_decorated()
            && window.is_resizable()
            && !window.is_maximized()
            && window.fullscreen().is_none())
        .then_some(edge)
    }

    fn motion(&mut self, owner: &Compositor, position: Position) {
        if let Some(edge) = self.resize_edge(owner, position) {
            self.hover(owner, None);
            owner.window.set_cursor_visible(true);
            owner.window.set_cursor(CursorIcon::from(edge));
            return;
        }
        let layer = self.target(owner, position);
        self.hover(owner, layer.as_deref());
        if let Some(layer) = layer {
            let point = local(layer.rect(), position);
            layer.send(InputEvent::MouseMove(MouseMoveEvent::new(point.into())));
        }
    }

    fn mouse(&mut self, owner: &Compositor, state: ElementState, button: MouseButton) {
        let Some(position) = self.cursor else { return };
        if state.is_pressed()
            && button == MouseButton::Left
            && let Some(edge) = self.resize_edge(owner, position)
            && owner.window.drag_resize_window(edge).is_ok()
        {
            // Native window operations never create content activations.
            dismiss_overlay(owner, None);
            return;
        }
        let target = self.target(owner, position);
        if state.is_pressed() {
            dismiss_overlay(owner, target.as_ref().map(|layer| layer.src));
        }
        let Some(layer) = target else { return };
        if matches!(button, MouseButton::Back | MouseButton::Forward) {
            if state.is_pressed() {
                layer.action(if button == MouseButton::Back {
                    "back"
                } else {
                    "forward"
                });
            }
            return;
        }
        let action = match state {
            ElementState::Pressed => {
                if !self.buttons.iter().any(|(b, _)| *b == button) {
                    self.buttons
                        .push((button, layer.activation.generation.get()));
                }
                self.capture = Some(layer.view.id());
                self.hover(owner, Some(&layer));
                // The popup controller explicitly focuses interactive popups.
                // Suggestions and toasts must leave the address field active.
                if !matches!(layer.src, Src::Popup) {
                    self.focus(&layer);
                }
                MouseButtonAction::Down
            }
            ElementState::Released => {
                // The original target may have closed while handling mousedown.
                let Some(index) = self.buttons.iter().position(|(b, _)| *b == button) else {
                    return;
                };
                let (_, generation) = self.buttons.swap_remove(index);
                layer.activation.record(button, generation);
                MouseButtonAction::Up
            }
        };
        let point = local(layer.rect(), position);
        layer.send(InputEvent::MouseButton(MouseButtonEvent::new(
            action,
            mouse_button(button),
            point.into(),
        )));
        if self.buttons.is_empty() {
            self.capture = None;
            if owner
                .hit_test(position)
                .is_none_or(|hit| hit.view.id() != layer.view.id())
            {
                self.motion(owner, position);
            }
        }
    }

    fn touch(&mut self, owner: &Compositor, touch: &Touch) {
        let existing = self
            .contacts
            .iter()
            .position(|contact| contact.device == touch.device_id && contact.native_id == touch.id);
        if touch.phase == TouchPhase::Started {
            if let Some(i) = existing {
                // Some backends can recycle a pointer id after a lost cancel.
                let stale = self.contacts.swap_remove(i);
                if let Some(layer) = owner.layer(stale.view) {
                    layer.send_touch(TouchEventType::Cancel, &stale);
                }
            }
            for contact in &mut self.contacts {
                contact.tap = None;
            }
            let layer = owner.hit_test(touch.location);
            dismiss_overlay(owner, layer.as_ref().map(|layer| layer.src));
            let Some(layer) = layer else { return };
            if !matches!(layer.src, Src::Popup) {
                self.focus(&layer);
            }
            let contact = Contact {
                device: touch.device_id,
                native_id: touch.id,
                touch_id: TouchId(self.next_touch_id),
                view: layer.view.id(),
                point: local(layer.rect(), touch.location),
                tap: self.contacts.is_empty().then_some(touch.location),
                generation: layer.activation.generation.get(),
            };
            self.next_touch_id = self.next_touch_id.wrapping_add(1);
            layer.send_touch(TouchEventType::Down, &contact);
            self.contacts.push(contact);
            return;
        }
        let Some(i) = existing else { return };
        let contact = &mut self.contacts[i];
        if let Some(layer) = owner.layer(contact.view) {
            if contact
                .tap
                .is_some_and(|start| !is_tap(start, touch.location, owner.scale.get()))
            {
                contact.tap = None;
            }
            contact.point = local(layer.rect(), touch.location);
            let event = match touch.phase {
                TouchPhase::Moved => TouchEventType::Move,
                TouchPhase::Ended => {
                    if contact.tap.is_some() {
                        layer
                            .activation
                            .record(MouseButton::Left, contact.generation);
                    }
                    TouchEventType::Up
                }
                _ => TouchEventType::Cancel,
            };
            layer.send_touch(event, contact);
        }
        if touch.phase != TouchPhase::Moved {
            self.contacts.swap_remove(i);
        }
    }

    pub(super) fn sync_ime(&mut self, layer: &Layer) {
        if !self.active || self.focused != Some(layer.view.id()) {
            return;
        }
        let window = &layer.owner.window;
        let field = layer.ime.get();
        if self.ime != field.map(|field| field.id) {
            self.end_composition(layer);
            self.ime = field.map(|field| field.id);
            window.set_ime_allowed(field.is_some());
        }
        if let Some(field) = field {
            let origin = layer.rect().min;
            let position = PhysicalPosition::new(
                origin.x.saturating_add(field.area.min.x),
                origin.y.saturating_add(field.area.min.y),
            );
            let size = PhysicalSize::new(
                field.area.width().max(1) as u32,
                field.area.height().max(1) as u32,
            );
            window.set_ime_purpose(field.purpose);
            window.set_ime_cursor_area(position, size);
        }
    }

    fn end_composition(&mut self, layer: &Layer) {
        self.ime_session = false;
        self.composition
            .handle(&Ime::Disabled, |event| layer.send(InputEvent::Ime(event)));
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Composition {
    #[default]
    Idle,
    Active,
    Cleared,
}

impl Composition {
    fn handle(&mut self, event: &Ime, mut send: impl FnMut(ImeEvent)) {
        let composition = |state, text: &str| {
            ImeEvent::Composition(CompositionEvent {
                state,
                data: text.to_owned(),
            })
        };
        match event {
            Ime::Preedit(text, _) => {
                if *self == Self::Idle {
                    if text.is_empty() {
                        return;
                    }
                    send(composition(CompositionState::Start, ""));
                }
                // Winit sends empty preedit immediately before a commit. Leave
                // the session open so the committed text replaces the preedit.
                *self = if text.is_empty() {
                    Self::Cleared
                } else {
                    Self::Active
                };
                send(composition(CompositionState::Update, text));
            }
            Ime::Commit(text) if *self != Self::Idle => {
                // Servo's TextInput inserts composition text on Update and
                // only clears the selection on End. End alone loses Hangul.
                send(composition(CompositionState::Update, text));
                send(composition(CompositionState::End, text));
                *self = Self::Idle;
            }
            Ime::Commit(text) => send(ImeEvent::Commit(text.clone())),
            Ime::Disabled if *self != Self::Idle => {
                send(composition(CompositionState::End, ""));
                *self = Self::Idle;
            }
            Ime::Enabled | Ime::Disabled => {}
        }
    }
}

impl Layer {
    pub(super) fn take_activation(&self) -> Option<MouseButton> {
        self.activation.take()
    }

    fn send(&self, event: InputEvent) {
        self.view.notify_input_event(event);
    }

    fn action(&self, action: &'static str) {
        let _ = self.owner.proxy.send_event(UserEvent::Accel {
            src: self.src,
            action,
        });
    }

    fn mouse_leave(&self) {
        self.send(InputEvent::MouseLeftViewport(
            MouseLeftViewportEvent::default(),
        ));
    }

    fn send_touch(&self, event: TouchEventType, contact: &Contact) {
        self.send(InputEvent::Touch(TouchEvent::new(
            event,
            contact.touch_id,
            contact.point.into(),
            TouchPointerType::Touch,
        )));
    }

    pub(super) fn show_ime(&self, control: &InputMethodControl) {
        self.ime.set(Some(ImeField {
            id: control.id(),
            area: control.position(),
            purpose: if control.input_method_type() == InputMethodType::Password {
                ImePurpose::Password
            } else {
                ImePurpose::Normal
            },
        }));
        self.owner.input.borrow_mut().sync_ime(self);
    }

    pub(super) fn hide_ime(&self, id: EmbedderControlId) {
        if self.ime.get().is_some_and(|field| field.id == id) {
            self.ime.set(None);
            self.owner.input.borrow_mut().sync_ime(self);
        }
    }

    pub(super) fn cursor_changed(&self, cursor: Cursor) {
        if self.owner.input.borrow().hovered == Some(self.view.id()) {
            apply_cursor(&self.owner.window, cursor);
        }
    }
}

fn dismiss_overlay(owner: &Compositor, target: Option<Src>) {
    if matches!(target, Some(Src::Popup | Src::ExtPopup)) {
        return;
    }
    if let Some(overlay) = owner.find(|layer| matches!(layer.src, Src::Popup | Src::ExtPopup)) {
        let src = overlay.src;
        run(&owner.proxy, move |app| match src {
            Src::Popup => app.on_popup_blur(),
            Src::ExtPopup => app.hide_ext_popup(),
            _ => {}
        });
    }
}

fn local(rect: DeviceIntRect, pos: Position) -> DevicePoint {
    // Servo hit tests every mouse event, including mouseup. Keep a captured
    // drag on the nearest in-bounds pixel when crossing a layer boundary.
    DevicePoint::new(
        (pos.x - rect.min.x as f64).clamp(0.0, (rect.width() - 1).max(0) as f64) as f32,
        (pos.y - rect.min.y as f64).clamp(0.0, (rect.height() - 1).max(0) as f64) as f32,
    )
}

fn frame_edge(pos: Position, size: PhysicalSize<u32>, scale: f64) -> Option<ResizeDirection> {
    use ResizeDirection::*;
    let left = pos.x;
    let top = pos.y;
    let right = f64::from(size.width) - pos.x;
    let bottom = f64::from(size.height) - pos.y;
    if left < 0. || top < 0. || right <= 0. || bottom <= 0. {
        return None;
    }
    let edge = (4. * scale).round();
    let corner = (8. * scale).round();
    Some(if left < corner && top < corner {
        NorthWest
    } else if right <= corner && top < corner {
        NorthEast
    } else if left < corner && bottom <= corner {
        SouthWest
    } else if right <= corner && bottom <= corner {
        SouthEast
    } else if left < edge {
        West
    } else if right <= edge {
        East
    } else if top < edge {
        North
    } else if bottom <= edge {
        South
    } else {
        return None;
    })
}

fn key_modifiers(state: ModifiersState) -> Modifiers {
    let mut modifiers = Modifiers::empty();
    modifiers.set(Modifiers::SHIFT, state.shift_key());
    modifiers.set(Modifiers::CONTROL, state.control_key());
    modifiers.set(Modifiers::ALT, state.alt_key());
    modifiers.set(Modifiers::META, state.super_key());
    modifiers
}

fn wheel_delta(delta: MouseScrollDelta, scale: f64) -> WheelDelta {
    // Servo 0.9 applies the numeric delta as device pixels, even for DeltaLine.
    // Normalize wheel detents as in servoshell and keep trackpad precision.
    let (x, y) = match delta {
        MouseScrollDelta::LineDelta(x, y) => (x as f64 * 76.0 * scale, y as f64 * 76.0 * scale),
        MouseScrollDelta::PixelDelta(position) => (position.x, position.y),
    };
    WheelDelta {
        x,
        y,
        z: 0.0,
        mode: WheelMode::DeltaPixel,
    }
}

fn mouse_button(button: MouseButton) -> servo::MouseButton {
    match button {
        MouseButton::Left => servo::MouseButton::Primary,
        MouseButton::Middle => servo::MouseButton::Auxiliary,
        MouseButton::Right => servo::MouseButton::Secondary,
        MouseButton::Back => servo::MouseButton::Back,
        MouseButton::Forward => servo::MouseButton::Forward,
        MouseButton::Other(number) => servo::MouseButton::Other(number),
    }
}

fn apply_cursor(window: &Window, cursor: Cursor) {
    macro_rules! cursor_icon {
        ($($name:ident),* $(,)?) => {
            match cursor {
                Cursor::None => {
                    window.set_cursor_visible(false);
                    return;
                }
                $(Cursor::$name => CursorIcon::$name,)*
            }
        }
    }
    let icon = cursor_icon!(
        Default,
        Pointer,
        ContextMenu,
        Help,
        Progress,
        Wait,
        Cell,
        Crosshair,
        Text,
        VerticalText,
        Alias,
        Copy,
        Move,
        NoDrop,
        NotAllowed,
        Grab,
        Grabbing,
        EResize,
        NResize,
        NeResize,
        NwResize,
        SResize,
        SeResize,
        SwResize,
        WResize,
        EwResize,
        NsResize,
        NeswResize,
        NwseResize,
        ColResize,
        RowResize,
        AllScroll,
        ZoomIn,
        ZoomOut,
    );
    window.set_cursor_visible(true);
    window.set_cursor(icon);
}

#[cfg(test)]
mod tests {
    use super::*;
    use servo::{DeviceIntPoint, DeviceIntSize};

    #[test]
    fn frameless_resize_edges_follow_dpi_and_exclude_content() {
        use ResizeDirection::*;
        let at = |x, y| frame_edge(Position::new(x, y), PhysicalSize::new(1200, 720), 1.5);
        assert_eq!(at(0., 0.), Some(NorthWest));
        assert_eq!(at(1190., 9.), Some(NorthEast));
        assert_eq!(at(11., 711.), Some(SouthWest));
        assert_eq!(at(1194., 714.), Some(SouthEast));
        assert_eq!(at(600., 5.), Some(North));
        assert_eq!(at(600., 714.), Some(South));
        assert_eq!(at(1194., 400.), Some(East));
        assert_eq!(at(5., 400.), Some(West));
        assert_eq!(at(6., 400.), None);
        assert_eq!(at(-1., 400.), None);
        assert_eq!(at(400., 720.), None);
    }

    #[test]
    fn native_activation_is_one_use_and_expires() {
        let activation = Activation::default();
        assert_eq!(activation.take(), None);
        activation.record(MouseButton::Right, activation.generation.get());
        assert_eq!(activation.take(), Some(MouseButton::Right));
        assert_eq!(activation.take(), None);
        let before_navigation = activation.generation.get();
        activation.record(MouseButton::Left, before_navigation);
        activation.clear();
        assert_eq!(activation.take(), None);
        activation.record(MouseButton::Left, before_navigation);
        assert_eq!(activation.take(), None);
        activation.release.set(Some((
            Instant::now() - Duration::from_secs(2),
            MouseButton::Middle,
        )));
        assert_eq!(activation.take(), None);
    }

    #[test]
    fn scrolling_is_not_a_tap_at_fractional_dpi() {
        let start = Position::new(0., 0.);
        assert!(is_tap(start, Position::new(15., -15.), 1.5));
        assert!(!is_tap(start, Position::new(15.5, 0.), 1.5));
        assert!(!is_tap(start, Position::new(0., -11.), 1.));
    }

    #[test]
    fn dragging_over_the_toolbar_keeps_local_coordinates_inside_the_page() {
        let page = DeviceIntRect::from_origin_and_size(
            DeviceIntPoint::new(50, 120),
            DeviceIntSize::new(600, 400),
        );
        assert_eq!(
            local(page, Position::new(100.5, 130.)),
            DevicePoint::new(50.5, 10.)
        );
        assert_eq!(
            local(page, Position::new(75., 16.)),
            DevicePoint::new(25., 0.)
        );
        assert_eq!(
            local(page, Position::new(800., 700.)),
            DevicePoint::new(599., 399.)
        );
    }

    #[test]
    fn wheel_preserves_trackpad_pixels_and_rotates_only_vertical_shift_scroll() {
        let delta = wheel_delta(MouseScrollDelta::PixelDelta(Position::new(3.25, -0.5)), 2.);
        assert_eq!((delta.x, delta.y), (3.25, -0.5));
        let scroll = WheelEvent::new(delta, DevicePoint::zero().into(), Modifiers::SHIFT);
        assert_eq!((scroll.delta.x, scroll.delta.y), (3.25, -0.5));
        let delta = wheel_delta(MouseScrollDelta::LineDelta(0., -1.), 1.5);
        assert_eq!(delta.mode, WheelMode::DeltaPixel);
        let scroll = WheelEvent::new(delta, DevicePoint::zero().into(), Modifiers::SHIFT);
        assert_eq!((scroll.delta.x, scroll.delta.y), (-114., 0.));
    }

    #[test]
    fn hangul_preedit_replaces_the_selection_before_ending_composition() {
        let mut session = Composition::default();
        let mut events = Vec::new();
        for event in [
            Ime::Enabled,
            Ime::Preedit("ㅎ".into(), None),
            Ime::Preedit("하".into(), None),
            Ime::Preedit(String::new(), None),
            Ime::Commit("한".into()),
            Ime::Disabled,
        ] {
            session.handle(&event, |event| {
                let ImeEvent::Composition(event) = event else {
                    panic!("unexpected IME event")
                };
                events.push((event.state, event.data));
            });
        }
        use CompositionState::*;
        assert_eq!(
            events,
            [
                (Start, "".into()),
                (Update, "ㅎ".into()),
                (Update, "하".into()),
                (Update, "".into()),
                (Update, "한".into()),
                (End, "한".into()),
            ]
        );
        assert!(session == Composition::Idle);
    }

    #[test]
    fn direct_ime_commit_does_not_create_phantom_composition_events() {
        let mut session = Composition::default();
        let mut events = Vec::new();
        session.handle(&Ime::Preedit(String::new(), None), |event| {
            events.push(event)
        });
        session.handle(&Ime::Commit("☺".into()), |event| events.push(event));
        assert!(matches!(&events[..], [ImeEvent::Commit(text)] if text == "☺"));
    }
}
