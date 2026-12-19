/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use dom_struct::dom_struct;
use js::context::JSContext;
use script_bindings::reflector::{Reflector, reflect_dom_object};

use crate::dom::bindings::codegen::Bindings::PerformanceBinding::DOMHighResTimeStamp;
use crate::dom::bindings::codegen::Bindings::VideoPlaybackQualityBinding::VideoPlaybackQualityMethods;
use crate::dom::bindings::root::DomRoot;
use crate::dom::window::Window;

/// A per-call snapshot. Retaining it in JS cannot keep a player or video alive.
/// <https://w3c.github.io/media-playback-quality/#videoplaybackquality-interface>
#[dom_struct]
pub(crate) struct VideoPlaybackQuality {
    reflector_: Reflector,
    creation_time: DOMHighResTimeStamp,
    total: u32,
    dropped: u32,
}

impl VideoPlaybackQuality {
    pub(crate) fn new(
        cx: &mut JSContext,
        window: &Window,
        creation_time: DOMHighResTimeStamp,
        total: u32,
        dropped: u32,
    ) -> DomRoot<Self> {
        let snapshot = Self {
            reflector_: Reflector::new(),
            creation_time,
            total,
            dropped,
        };
        reflect_dom_object(cx, Box::new(snapshot), window)
    }
}

impl VideoPlaybackQualityMethods<crate::DomTypeHolder> for VideoPlaybackQuality {
    fn CreationTime(&self) -> DOMHighResTimeStamp {
        self.creation_time
    }

    fn TotalVideoFrames(&self) -> u32 {
        self.total
    }

    fn DroppedVideoFrames(&self) -> u32 {
        self.dropped
    }
}
