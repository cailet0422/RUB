/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::cell::Cell;

use dom_struct::dom_struct;
use script_bindings::num::Finite;
use script_bindings::reflector::Reflector;
use script_bindings::root::Dom;
use time::Duration;

use crate::dom::bindings::codegen::Bindings::AnimationTimelineBinding::AnimationTimelineMethods;
use crate::dom::performance::performance::ToDOMHighResTimeStamp;

/// <https://drafts.csswg.org/web-animations-1/#animationtimeline>
#[dom_struct]
pub(crate) struct AnimationTimeline {
    reflector_: Reflector,
    /// <https://drafts.csswg.org/web-animations-1/#dom-animationtimeline-currenttime>
    ///
    /// The current time of this [`AnimationTimeline`] expressed as a [`time::Duration`] since the
    /// Document's "time origin." Note that this Duration may be negative.
    #[no_trace]
    current_time: Cell<Duration>,
    /// Custom document timelines share the default timeline's sampled
    /// frame time. No extra ticks or global list of observers are needed.
    document_clock: Option<Dom<AnimationTimeline>>,
    origin_ms: f64,
}

impl AnimationTimeline {
    pub(crate) fn new_inherited(current_time: Duration) -> Self {
        Self {
            reflector_: Reflector::new(),
            current_time: Cell::new(current_time),
            document_clock: None,
            origin_ms: 0.0,
        }
    }

    pub(crate) fn from_document_clock(clock: &Self, origin_ms: f64) -> Self {
        debug_assert!(clock.document_clock.is_none());
        Self {
            reflector_: Reflector::new(),
            current_time: Cell::new(Duration::ZERO),
            document_clock: Some(Dom::from_ref(clock)),
            origin_ms,
        }
    }

    fn frame_time(&self) -> Duration {
        self.document_clock
            .as_deref()
            .unwrap_or(self)
            .current_time
            .get()
    }

    pub(crate) fn current_time_in_seconds(&self) -> f64 {
        self.frame_time().as_seconds_f64() - self.origin_ms / 1000.0
    }

    pub(crate) fn current_time_ms(&self) -> f64 {
        // Use the same clock resolution as performance.now(). Apply the
        // origin in milliseconds to preserve fractional or large offsets.
        *self.frame_time().to_dom_high_res_time_stamp() - self.origin_ms
    }

    pub(crate) fn set_current_time(&self, duration: Duration) {
        self.current_time.set(duration);
    }

    pub(crate) fn advance_specific(&self, by: Duration) {
        self.current_time.set(self.current_time.get() + by);
    }
}

impl AnimationTimelineMethods<crate::DomTypeHolder> for AnimationTimeline {
    /// <https://drafts.csswg.org/web-animations-1/#dom-animationtimeline-currenttime>
    fn GetCurrentTime(&self) -> Option<Finite<f64>> {
        Finite::new(self.current_time_ms())
    }
}
