/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! https://w3c.github.io/media-source/#sourcebuffer

use std::cell::Cell;

use dom_struct::dom_struct;
use js::context::JSContext;
use script_bindings::error::{Error, ErrorResult, Fallible};
use script_bindings::reflector::reflect_dom_object;
use servo_media_gstreamer::mse as native;

use super::mediasource::MediaSource;
use super::{media_error, queue_event};
use crate::dom::bindings::codegen::Bindings::MediaSourceBinding::{MediaSourceMethods, ReadyState};
use crate::dom::bindings::codegen::Bindings::SourceBufferBinding::{
    AppendMode, SourceBufferMethods,
};
use crate::dom::bindings::codegen::UnionTypes::ArrayBufferViewOrArrayBuffer as BufferSource;
use crate::dom::bindings::num::Finite;
use crate::dom::bindings::refcounted::Trusted;
use crate::dom::bindings::reflector::DomGlobal;
use crate::dom::bindings::root::{Dom, DomRoot};
use crate::dom::bindings::str::DOMString;
use crate::dom::eventtarget::EventTarget;
use crate::dom::timeranges::{TimeRanges, TimeRangesContainer};

#[dom_struct]
pub(crate) struct SourceBuffer {
    eventtarget: EventTarget,
    source: Dom<MediaSource>,
    mode: Cell<AppendMode>,
    updating: Cell<bool>,
    removing: Cell<bool>,
    generation: Cell<u64>,
    offset: Cell<f64>,
    start: Cell<f64>,
    end: Cell<f64>,
    #[no_trace]
    #[ignore_malloc_size_of = "Native source buffer handle"]
    native: native::SourceBuffer,
}

impl SourceBuffer {
    pub(super) fn new(
        cx: &mut JSContext,
        source: &MediaSource,
        native: native::SourceBuffer,
    ) -> DomRoot<Self> {
        reflect_dom_object(
            cx,
            Box::new(Self {
                eventtarget: EventTarget::new_inherited(),
                source: Dom::from_ref(source),
                mode: Cell::new(AppendMode::Segments),
                updating: Cell::new(false),
                removing: Cell::new(false),
                generation: Cell::new(0),
                offset: Cell::new(0.0),
                start: Cell::new(0.0),
                end: Cell::new(f64::INFINITY),
                native,
            }),
            source.global().as_window(),
        )
    }

    pub(super) fn native(&self) -> &native::SourceBuffer {
        &self.native
    }

    fn require_idle(&self) -> ErrorResult {
        if self.updating.get() || !self.source.contains(self) {
            return Err(Error::InvalidState(None));
        }
        Ok(())
    }

    pub(super) fn cancel(&self) {
        self.generation.set(self.generation.get().wrapping_add(1));
        self.native.abort();
        self.removing.set(false);
        if self.updating.replace(false) {
            queue_event(&self.eventtarget, "abort");
            queue_event(&self.eventtarget, "updateend");
        }
    }

    fn finish(&self, cx: &mut JSContext, result: Result<f64, native::Error>) {
        self.updating.set(false);
        self.removing.set(false);
        match result {
            Ok(offset) => {
                self.offset.set(offset);
                if self.native.is_active() {
                    self.source.activate(self);
                }
                queue_event(&self.eventtarget, "update");
            }
            Err(_) => {
                queue_event(&self.eventtarget, "error");
                self.source.fail(cx, false);
            }
        }
        queue_event(&self.eventtarget, "updateend");
    }
}

impl SourceBufferMethods<crate::DomTypeHolder> for SourceBuffer {
    fn Mode(&self) -> AppendMode {
        self.mode.get()
    }
    fn SetMode(&self, value: AppendMode) -> ErrorResult {
        self.require_idle()?;
        self.source.reopen();
        if value == AppendMode::Sequence && self.mode.get() != value {
            self.offset
                .set(self.native.buffered().last().map_or(0.0, |r| r.end));
        }
        self.mode.set(value);
        Ok(())
    }

    fn Updating(&self) -> bool {
        self.updating.get()
    }

    fn GetBuffered(&self, cx: &mut JSContext) -> Fallible<DomRoot<TimeRanges>> {
        if !self.source.contains(self) {
            return Err(Error::InvalidState(None));
        }
        let mut ranges = TimeRangesContainer::default();
        for range in self.native.buffered() {
            let _ = ranges.add(range.start, range.end);
        }
        Ok(TimeRanges::new(cx, self.global().as_window(), ranges))
    }

    fn TimestampOffset(&self) -> Finite<f64> {
        Finite::wrap(self.offset.get())
    }

    fn SetTimestampOffset(&self, value: Finite<f64>) -> ErrorResult {
        self.require_idle()?;
        self.source.reopen();
        self.offset.set(*value);
        Ok(())
    }

    fn AppendWindowStart(&self) -> Finite<f64> {
        Finite::wrap(self.start.get())
    }

    fn SetAppendWindowStart(&self, value: Finite<f64>) -> ErrorResult {
        self.require_idle()?;
        if *value < 0.0 || *value >= self.end.get() {
            return Err(Error::Type(c"Invalid append window start".to_owned()));
        }
        self.start.set(*value);
        Ok(())
    }

    fn AppendWindowEnd(&self) -> f64 {
        self.end.get()
    }

    fn SetAppendWindowEnd(&self, value: f64) -> ErrorResult {
        self.require_idle()?;
        if value.is_nan() || value <= self.start.get() {
            return Err(Error::Type(c"Invalid append window end".to_owned()));
        }
        self.end.set(value);
        Ok(())
    }

    fn AppendBuffer(&self, cx: &mut JSContext, data: BufferSource) -> ErrorResult {
        self.require_idle()?;
        let bytes = match &data {
            BufferSource::ArrayBufferView(view) => view.as_slice_safe(cx.no_gc()),
            BufferSource::ArrayBuffer(buffer) => buffer.as_slice_safe(cx.no_gc()),
        }
        .ok_or_else(|| Error::Type(c"Detached buffer".to_owned()))?;
        if bytes.len() > native::MAX_APPEND {
            return Err(media_error(native::Error::QuotaExceeded));
        }
        let bytes = bytes.to_vec();
        let options = native::AppendOptions {
            timestamp_offset: self.offset.get(),
            window_start: self.start.get(),
            window_end: self.end.get(),
            sequence: self.mode.get() == AppendMode::Sequence,
        };
        let generation = self.generation.get();
        let this = Trusted::new(self);
        let start = this.clone();
        let tasks = self
            .global()
            .task_manager()
            .media_element_task_source()
            .to_sendable();
        self.updating.set(true);
        tasks.queue(task!(mse_update_start: move |cx| {
            let buffer = start.root();
            if buffer.generation.get() == generation {
                buffer.eventtarget.fire_event(cx, "updatestart".into());
            }
        }));
        let result = self.native.append(bytes, options, move |result| {
            tasks.queue(task!(mse_update_complete: move |cx| {
                let buffer = this.root();
                if generation == buffer.generation.get() { buffer.finish(cx, result); }
            }));
        });
        if let Err(error) = result {
            self.updating.set(false);
            self.generation.set(generation.wrapping_add(1));
            return Err(media_error(error));
        }
        self.source.reopen();
        Ok(())
    }

    fn Abort(&self) -> ErrorResult {
        if self.removing.get()
            || !self.source.contains(self)
            || self.source.ReadyState() != ReadyState::Open
        {
            return Err(Error::InvalidState(None));
        }
        self.cancel();
        self.start.set(0.0);
        self.end.set(f64::INFINITY);
        Ok(())
    }

    fn ChangeType(&self, mime: DOMString) -> ErrorResult {
        if mime.is_empty() {
            return Err(Error::Type(c"Empty media type".to_owned()));
        }
        self.require_idle()?;
        self.native.change_type(&mime.str()).map_err(media_error)?;
        self.source.reopen();
        Ok(())
    }

    fn Remove(&self, start: Finite<f64>, end: f64) -> ErrorResult {
        self.require_idle()?;
        let duration = self.source.Duration();
        if duration.is_nan() || end.is_nan() || *start < 0.0 || *start > duration || *start >= end {
            return Err(Error::Type(c"Invalid removal range".to_owned()));
        }
        let start = *start;
        self.source.reopen();
        self.updating.set(true);
        self.removing.set(true);
        let this = Trusted::new(self);
        let generation = self.generation.get();
        queue_event(&self.eventtarget, "updatestart");
        self.global()
            .task_manager()
            .media_element_task_source()
            .queue(task!(mse_remove: move |cx| {
                let buffer = this.root();
                if generation == buffer.generation.get() {
                    let result = buffer.native.remove(start, end).map(|_|buffer.offset.get());
                    buffer.finish(cx, result);
                }
            }));
        Ok(())
    }

    event_handler!(updatestart, GetOnupdatestart, SetOnupdatestart);
    event_handler!(update, GetOnupdate, SetOnupdate);
    event_handler!(updateend, GetOnupdateend, SetOnupdateend);
    event_handler!(error, GetOnerror, SetOnerror);
    event_handler!(abort, GetOnabort, SetOnabort);
}
