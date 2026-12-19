/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use dom_struct::dom_struct;
use js::context::JSContext;
use js::rust::HandleObject;
use script_bindings::reflector::reflect_dom_object_with_proto;
use stylo_atoms::Atom;

use crate::dom::bindings::codegen::Bindings::ContentVisibilityAutoStateChangeEventBinding::{
    ContentVisibilityAutoStateChangeEventInit, ContentVisibilityAutoStateChangeEventMethods,
};
use crate::dom::bindings::codegen::Bindings::EventBinding::EventMethods;
use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::root::DomRoot;
use crate::dom::bindings::str::DOMString;
use crate::dom::event::Event;
use crate::dom::eventtarget::EventTarget;
use crate::dom::window::Window;

#[dom_struct]
pub(crate) struct ContentVisibilityAutoStateChangeEvent {
    event: Event,
    skipped: bool,
}

impl ContentVisibilityAutoStateChangeEvent {
    pub(crate) fn notify(cx: &mut JSContext, window: &Window, target: &EventTarget, skipped: bool) {
        let mut init = ContentVisibilityAutoStateChangeEventInit {
            skipped,
            parent: Default::default(),
        };
        init.parent.bubbles = true;
        Self::Constructor(
            cx,
            window,
            None,
            DOMString::from_static("contentvisibilityautostatechange"),
            &init,
        )
        .upcast::<Event>()
        .fire(cx, target);
    }
}

impl ContentVisibilityAutoStateChangeEventMethods<crate::DomTypeHolder>
    for ContentVisibilityAutoStateChangeEvent
{
    fn Constructor(
        cx: &mut JSContext,
        window: &Window,
        proto: Option<HandleObject>,
        type_: DOMString,
        init: &ContentVisibilityAutoStateChangeEventInit,
    ) -> DomRoot<Self> {
        let event = reflect_dom_object_with_proto(
            cx,
            Box::new(Self {
                event: Event::new_inherited(),
                skipped: init.skipped,
            }),
            window,
            proto,
        );
        let base = event.upcast::<Event>();
        base.init_event(
            Atom::from(type_),
            init.parent.bubbles,
            init.parent.cancelable,
        );
        base.set_composed(init.parent.composed);
        event
    }
    fn Skipped(&self) -> bool {
        self.skipped
    }
    fn IsTrusted(&self) -> bool {
        self.upcast::<Event>().IsTrusted()
    }
}
