/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use dom_struct::dom_struct;
use js::context::JSContext;
use js::rust::HandleObject;
use script_bindings::reflector::reflect_dom_object_with_proto;
use stylo_atoms::Atom;

use crate::dom::bindings::codegen::Bindings::AnimationPlaybackEventBinding::{
    AnimationPlaybackEventInit, AnimationPlaybackEventMethods,
};
use crate::dom::bindings::codegen::Bindings::EventBinding::EventMethods;
use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::num::Finite;
use crate::dom::bindings::root::DomRoot;
use crate::dom::bindings::str::DOMString;
use crate::dom::event::Event;
use crate::dom::eventtarget::EventTarget;
use crate::dom::window::Window;

#[derive(Clone, Copy, PartialEq, JSTraceable, MallocSizeOf)]
pub(crate) enum PlaybackKind {
    Finish,
    Cancel,
    Remove,
}

/// Snapshot both clocks when the event is queued. Its animation can be
/// canceled, restarted or moved to another timeline before dispatch.
#[derive(Clone, Copy, JSTraceable, MallocSizeOf)]
pub(crate) struct PlaybackRecord {
    pub(crate) kind: PlaybackKind,
    pub(crate) current_time: Option<Finite<f64>>,
    pub(crate) timeline_time: Option<Finite<f64>>,
}

impl PlaybackRecord {
    pub(crate) fn fire(self, cx: &mut JSContext, window: &Window, target: &EventTarget) {
        let name = match self.kind {
            PlaybackKind::Finish => "finish",
            PlaybackKind::Cancel => "cancel",
            PlaybackKind::Remove => "remove",
        };
        let ty = Atom::from(name);
        if !target.has_listeners_for(&ty) {
            return;
        }
        let init = AnimationPlaybackEventInit {
            parent: Default::default(),
            currentTime: self.current_time,
            timelineTime: self.timeline_time,
        };
        AnimationPlaybackEvent::new(cx, window, None, ty, &init)
            .upcast::<Event>()
            .fire(cx, target);
    }
}

/// <https://drafts.csswg.org/web-animations-1/#the-animationplaybackevent-interface>
#[dom_struct]
pub(crate) struct AnimationPlaybackEvent {
    event: Event,
    current_time: Option<Finite<f64>>,
    timeline_time: Option<Finite<f64>>,
}

impl AnimationPlaybackEvent {
    fn new(
        cx: &mut JSContext,
        window: &Window,
        proto: Option<HandleObject>,
        ty: Atom,
        init: &AnimationPlaybackEventInit,
    ) -> DomRoot<Self> {
        let event = reflect_dom_object_with_proto(
            cx,
            Box::new(Self {
                event: Event::new_inherited(),
                current_time: init.currentTime,
                timeline_time: init.timelineTime,
            }),
            window,
            proto,
        );
        let base = event.upcast::<Event>();
        base.init_event(ty, init.parent.bubbles, init.parent.cancelable);
        base.set_composed(init.parent.composed);
        event
    }
}

impl AnimationPlaybackEventMethods<crate::DomTypeHolder> for AnimationPlaybackEvent {
    fn Constructor(
        cx: &mut JSContext,
        window: &Window,
        proto: Option<HandleObject>,
        type_: DOMString,
        init: &AnimationPlaybackEventInit,
    ) -> DomRoot<Self> {
        Self::new(cx, window, proto, Atom::from(type_), init)
    }

    fn GetCurrentTime(&self) -> Option<Finite<f64>> {
        self.current_time
    }

    fn GetTimelineTime(&self) -> Option<Finite<f64>> {
        self.timeline_time
    }

    fn IsTrusted(&self) -> bool {
        self.upcast::<Event>().IsTrusted()
    }
}
