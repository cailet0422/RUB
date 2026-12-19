/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Window-only Media Source Extensions. Script owns the DOM state and event
//! ordering. The demuxer and playback callbacks receive only copied bytes,
//! coded frames and thread-safe handles, never JavaScript heap pointers.

use script_bindings::error::Error;
use servo_media_gstreamer::mse as native;

use crate::dom::bindings::refcounted::Trusted;
use crate::dom::bindings::reflector::DomGlobal;
use crate::dom::eventtarget::EventTarget;

pub(crate) mod mediasource;
pub(crate) mod sourcebuffer;
pub(crate) mod sourcebufferlist;

fn media_error(error: native::Error) -> Error {
    match error {
        native::Error::NotSupported => Error::NotSupported(None),
        native::Error::InvalidState => Error::InvalidState(None),
        native::Error::QuotaExceeded => Error::QuotaExceeded {
            quota: None,
            requested: None,
        },
        native::Error::Decode => Error::Encoding(None),
    }
}

fn queue_event(target: &EventTarget, name: &'static str) {
    let this = Trusted::new(target);
    target
        .global()
        .task_manager()
        .media_element_task_source()
        .queue(task!(media_source_event: move |cx| {
            this.root().fire_event(cx, name.into());
        }));
}
