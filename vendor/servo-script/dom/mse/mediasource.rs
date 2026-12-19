/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! https://w3c.github.io/media-source/#mediasource

use std::cell::{Cell, RefCell};
use std::ops::Range;

use dom_struct::dom_struct;
use js::context::JSContext;
use js::rust::HandleObject;
use script_bindings::error::{Error, ErrorResult, Fallible};
use script_bindings::reflector::reflect_dom_object_with_proto;
use servo_media_gstreamer::mse as native;

use super::sourcebuffer::SourceBuffer;
use super::sourcebufferlist::SourceBufferList;
use super::{media_error, queue_event};
use crate::dom::bindings::codegen::Bindings::MediaSourceBinding::{
    EndOfStreamError, MediaSourceMethods, ReadyState,
};
use crate::dom::bindings::num::Finite;
use crate::dom::bindings::reflector::DomGlobal;
use crate::dom::bindings::root::{Dom, DomRoot, MutNullableDom};
use crate::dom::bindings::str::DOMString;
use crate::dom::eventtarget::EventTarget;
use crate::dom::html::htmlmediaelement::HTMLMediaElement;
use crate::dom::window::Window;

#[dom_struct]
pub(crate) struct MediaSource {
    eventtarget: EventTarget,
    buffers: Dom<SourceBufferList>,
    active: Dom<SourceBufferList>,
    state: Cell<ReadyState>,
    element: MutNullableDom<HTMLMediaElement>,
    live_range: Cell<Option<(f64, f64)>>,
    #[no_trace]
    #[ignore_malloc_size_of = "Bounded native media queues"]
    native: RefCell<Option<native::MediaSource>>,
}

impl MediaSource {
    pub(crate) fn attach(&self, element: &HTMLMediaElement) -> Fallible<u64> {
        if self.global() != element.global() || self.element.get().is_some() {
            return Err(Error::InvalidState(None));
        }
        let source = native::MediaSource::new().map_err(media_error)?;
        let id = source.id();
        self.native.replace(Some(source));
        self.element.set(Some(element));
        Ok(id)
    }

    pub(crate) fn open(&self) {
        self.state.set(ReadyState::Open);
        queue_event(&self.eventtarget, "sourceopen");
    }

    pub(crate) fn detach(&self) {
        let Some(native) = self.native.take() else {
            return;
        };
        self.element.set(None);
        self.live_range.set(None);
        self.active.clear(false);
        self.buffers.clear(true);
        native.detach();
        if self.state.replace(ReadyState::Closed) != ReadyState::Closed {
            queue_event(&self.eventtarget, "sourceclose");
        }
    }

    pub(crate) fn buffered(&self) -> Vec<Range<f64>> {
        self.native
            .borrow()
            .as_ref()
            .map(|s| s.buffered())
            .unwrap_or_default()
    }

    pub(crate) fn seekable(&self) -> Vec<Range<f64>> {
        let duration = self.Duration();
        if duration.is_finite() && duration > 0.0 {
            return std::iter::once(0.0..duration).collect();
        }
        let ranges = self.buffered();
        let mut end = ranges.last().map_or(0.0, |r| r.end);
        let mut start = 0.0;
        if let Some((a, b)) = self.live_range.get() {
            start = ranges.first().map_or(a, |r| r.start.min(a));
            end = end.max(b);
        }
        (end > start).then_some(start..end).into_iter().collect()
    }

    pub(super) fn activate(&self, buffer: &SourceBuffer) {
        if !self.active.contains(buffer) {
            self.active.add(buffer);
        }
    }

    pub(super) fn contains(&self, buffer: &SourceBuffer) -> bool {
        self.buffers.contains(buffer)
    }

    pub(super) fn reopen(&self) {
        if self.state.get() == ReadyState::Ended {
            self.open();
        }
    }

    pub(super) fn fail(&self, cx: &mut JSContext, network: bool) {
        if self.state.replace(ReadyState::Ended) != ReadyState::Ended {
            queue_event(&self.eventtarget, "sourceended");
        }
        if let Some(element) = self.element.get() {
            element.media_source_failure(cx, network);
        }
    }

    fn require_open(&self) -> ErrorResult {
        if self.state.get() != ReadyState::Open {
            return Err(Error::InvalidState(None));
        }
        Ok(())
    }

    fn native(&self) -> Fallible<native::MediaSource> {
        self.native
            .borrow()
            .clone()
            .ok_or(Error::InvalidState(None))
    }
}

impl MediaSourceMethods<crate::DomTypeHolder> for MediaSource {
    fn Constructor(
        cx: &mut JSContext,
        window: &Window,
        proto: Option<HandleObject>,
    ) -> DomRoot<Self> {
        let buffers = SourceBufferList::new(cx, window);
        let active = SourceBufferList::new(cx, window);
        reflect_dom_object_with_proto(
            cx,
            Box::new(Self {
                eventtarget: EventTarget::new_inherited(),
                buffers: Dom::from_ref(&*buffers),
                active: Dom::from_ref(&*active),
                state: Cell::new(ReadyState::Closed),
                element: Default::default(),
                live_range: Default::default(),
                native: Default::default(),
            }),
            window,
            proto,
        )
    }

    fn IsTypeSupported(_: &Window, mime: DOMString) -> bool {
        native::is_type_supported(&mime.str())
    }
    fn CanConstructInDedicatedWorker(_: &Window) -> bool {
        false
    }
    fn SourceBuffers(&self) -> DomRoot<SourceBufferList> {
        DomRoot::from_ref(&*self.buffers)
    }
    fn ActiveSourceBuffers(&self) -> DomRoot<SourceBufferList> {
        DomRoot::from_ref(&*self.active)
    }
    fn ReadyState(&self) -> ReadyState {
        self.state.get()
    }

    fn Duration(&self) -> f64 {
        self.native
            .borrow()
            .as_ref()
            .map_or(f64::NAN, |s| s.duration())
    }

    fn SetDuration(&self, duration: f64) -> ErrorResult {
        if duration.is_nan() || duration < 0.0 {
            return Err(Error::Type(c"Invalid duration".to_owned()));
        }
        self.require_open()?;
        if self.buffers.updating() {
            return Err(Error::InvalidState(None));
        }
        self.native()?.set_duration(duration).map_err(media_error)
    }

    fn AddSourceBuffer(
        &self,
        cx: &mut JSContext,
        mime: DOMString,
    ) -> Fallible<DomRoot<SourceBuffer>> {
        if mime.is_empty() {
            return Err(Error::Type(c"Empty media type".to_owned()));
        }
        if !native::is_type_supported(&mime.str()) {
            return Err(Error::NotSupported(None));
        }
        self.require_open()?;
        let buffer = self
            .native()?
            .add_source_buffer(&mime.str())
            .map_err(media_error)?;
        let source = SourceBuffer::new(cx, self, buffer);
        self.buffers.add(&source);
        Ok(source)
    }

    fn RemoveSourceBuffer(&self, buffer: &SourceBuffer) -> ErrorResult {
        if !self.contains(buffer) {
            return Err(Error::NotFound(None));
        }
        buffer.cancel();
        self.native()?
            .remove_source_buffer(buffer.native())
            .map_err(media_error)?;
        self.active.remove(buffer);
        self.buffers.remove(buffer);
        Ok(())
    }

    fn EndOfStream(&self, cx: &mut JSContext, error: Option<EndOfStreamError>) -> ErrorResult {
        self.require_open()?;
        if self.buffers.updating() {
            return Err(Error::InvalidState(None));
        }
        if let Some(error) = error {
            self.fail(cx, error == EndOfStreamError::Network);
        } else {
            self.native()?.end_of_stream().map_err(media_error)?;
            self.state.set(ReadyState::Ended);
            queue_event(&self.eventtarget, "sourceended");
        }
        Ok(())
    }

    fn SetLiveSeekableRange(&self, start: Finite<f64>, end: Finite<f64>) -> ErrorResult {
        self.require_open()?;
        if *start < 0.0 || *end < *start {
            return Err(Error::Type(c"Invalid seekable range".to_owned()));
        }
        self.live_range.set(Some((*start, *end)));
        Ok(())
    }

    fn ClearLiveSeekableRange(&self) -> ErrorResult {
        self.require_open()?;
        self.live_range.set(None);
        Ok(())
    }

    event_handler!(sourceopen, GetOnsourceopen, SetOnsourceopen);
    event_handler!(sourceended, GetOnsourceended, SetOnsourceended);
    event_handler!(sourceclose, GetOnsourceclose, SetOnsourceclose);
}
