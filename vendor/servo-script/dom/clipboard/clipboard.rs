/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use dom_struct::dom_struct;
use embedder_traits::{EmbedderMsg, MouseButton};
use js::context::JSContext;
use js::realm::CurrentRealm;
use script_bindings::reflector::reflect_dom_object;

use crate::dom::bindings::codegen::Bindings::ClipboardBinding::ClipboardMethods;
use crate::dom::bindings::codegen::Bindings::DocumentBinding::DocumentMethods;
use crate::dom::bindings::codegen::Bindings::EventBinding::EventMethods;
use crate::dom::bindings::codegen::Bindings::KeyboardEventBinding::KeyboardEventMethods;
use crate::dom::bindings::codegen::Bindings::WindowBinding::WindowMethods;
use crate::dom::bindings::error::Error;
use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::refcounted::TrustedPromise;
use crate::dom::bindings::reflector::DomGlobal;
use crate::dom::bindings::root::DomRoot;
use crate::dom::bindings::settings_stack::maybe_entry_global;
use crate::dom::bindings::str::DOMString;
use crate::dom::eventtarget::EventTarget;
use crate::dom::globalscope::GlobalScope;
use crate::dom::promise::{Promise, RootedPromise};
use crate::dom::types::{KeyboardEvent, MouseEvent};

const MAX_TEXT_BYTES: usize = 1024 * 1024;

#[dom_struct]
pub(crate) struct Clipboard {
    event_target: EventTarget,
}

impl Clipboard {
    fn new_inherited() -> Clipboard {
        Clipboard {
            event_target: EventTarget::new_inherited(),
        }
    }

    pub(crate) fn new(cx: &mut JSContext, global: &GlobalScope) -> DomRoot<Clipboard> {
        reflect_dom_object(cx, Box::new(Clipboard::new_inherited()), global)
    }

    fn write_allowed(global: &DomRoot<GlobalScope>) -> bool {
        // Require the caller, entry script and Clipboard receiver to belong to
        // this exact global. A same-origin frame can borrow its parent's API.
        if !global.is_secure_context() ||
            !global.origin().is_tuple() ||
            maybe_entry_global().as_ref() != Some(global) ||
            GlobalScope::incumbent().as_ref() != Some(global)
        {
            return false;
        }
        let window = global.as_window();
        if !window.is_alive() || !window.is_top_level() || !window.has_transient_activation() {
            return false;
        }
        let document = window.Document();
        if !matches!(document.url().scheme(), "http" | "https") ||
            !document.is_fully_active() ||
            document.Hidden() ||
            !document.HasFocus()
        {
            return false;
        }

        // Transient activation also propagates between frames and outlives
        // dispatch. Limit this permission to the native event handler itself.
        let Some(event) = window.current_event() else {
            return false;
        };
        if !event.dispatching() || !event.IsTrusted() || event.global() != *global {
            return false;
        }
        if event.type_() == atom!("click") {
            return event.downcast::<MouseEvent>()
                .is_some_and(|mouse| mouse.button() == MouseButton::Primary);
        }
        event.type_() == atom!("keydown") &&
            event.downcast::<KeyboardEvent>().is_some_and(|key| {
                !key.Repeat() && !key.IsComposing() &&
                    !key.AltKey() && !key.CtrlKey() && !key.MetaKey() && !key.ShiftKey() &&
                    matches!(&*key.Key().str(), "Enter" | " ")
            })
    }
}

impl ClipboardMethods<crate::DomTypeHolder> for Clipboard {
    /// <https://w3c.github.io/clipboard-apis/#dom-clipboard-readtext>
    fn ReadText(&self, realm: &mut CurrentRealm) -> RootedPromise {
        // RUB has no per-origin, user-mediated OS read prompt. Never request
        // system clipboard contents here, even during a trusted gesture.
        let promise = Promise::new_in_realm(realm);
        promise.reject_error(realm, Error::NotAllowed(None));
        promise
    }

    /// <https://w3c.github.io/clipboard-apis/#dom-clipboard-writetext>
    fn WriteText(&self, realm: &mut CurrentRealm, data: DOMString) -> RootedPromise {
        let promise = Promise::new_in_realm(realm);
        let global = self.global();
        if !Self::write_allowed(&global) ||
            data.is_empty() ||
            data.len_utf8_or_latin1() > MAX_TEXT_BYTES
        {
            promise.reject_error(realm, Error::NotAllowed(None));
            return promise;
        }

        // Latin-1 may expand during conversion. Embedded NUL truncates native
        // clipboard text on some platforms, including Windows.
        let text = String::from(data);
        if text.len() > MAX_TEXT_BYTES || text.contains('\0') {
            promise.reject_error(realm, Error::NotAllowed(None));
            return promise;
        }

        // Spend the gesture and enqueue the plain text before yielding to any
        // page script. The embedder's existing text-only channel is one-way.
        let window = global.as_window();
        window.consume_user_activation();
        if window.has_transient_activation() {
            promise.reject_error(realm, Error::NotAllowed(None));
        } else if global.script_to_embedder_chan()
            .send(EmbedderMsg::SetClipboardText(window.webview_id(), text))
            .is_err()
        {
            promise.reject_error(realm, Error::Abort(None));
        } else {
            let completion = TrustedPromise::from(&promise);
            global.task_manager().clipboard_task_source().queue(
                task!(finish_clipboard_write: move |cx| {
                    completion.root(cx).resolve_native(cx, &());
                }),
            );
        }
        promise
    }
}
