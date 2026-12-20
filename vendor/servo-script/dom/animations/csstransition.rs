/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::rc::Rc;

use dom_struct::dom_struct;
use js::context::JSContext;
use script_bindings::codegen::GenericBindings::CSSTransitionBinding::CSSTransitionMethods;
use script_bindings::reflector::reflect_weak_referenceable_dom_object;
use script_bindings::root::DomRoot;
use script_bindings::str::DOMString;

use crate::dom::animation::Animation;
use crate::dom::cssplayback::CssPlayback;
use crate::dom::window::Window;

/// <https://drafts.csswg.org/css-transitions-2/#the-csstransition-interface>
#[dom_struct]
pub(crate) struct CSSTransition {
    animation: Animation,
    playback: CssPlayback,
    name: DOMString,
}

impl CSSTransition {
    pub(crate) fn playback(&self) -> &CssPlayback {
        &self.playback
    }

    pub(crate) fn new(
        cx: &mut JSContext,
        window: &Window,
        playback: CssPlayback,
        name: String,
    ) -> DomRoot<Self> {
        reflect_weak_referenceable_dom_object(
            cx,
            Rc::new(Self {
                animation: Animation::new_inherited(),
                playback,
                name: DOMString::from(name),
            }),
            window,
        )
    }
}

impl CSSTransitionMethods<crate::DomTypeHolder> for CSSTransition {
    fn TransitionProperty(&self) -> DOMString {
        self.name.clone()
    }
}
