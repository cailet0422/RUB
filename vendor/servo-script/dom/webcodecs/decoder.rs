/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Shared WebCodecs control queue. Only the owning script thread sees JS
//! objects. Replies carry a generation so reset and close are synchronous
//! barriers even if decoded output is already queued on that script thread.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;

use js::context::JSContext;
use js::realm::CurrentRealm;
use js::typedarray::ArrayBufferU8;
use script_bindings::buffer_source::create_buffer_source;
use script_bindings::callback::{ExceptionHandling, TracedCallback};
use script_bindings::cell::DomRefCell;
use script_bindings::error::{Error, ErrorResult, Fallible};
use script_bindings::reflector::DomObject;

use super::BufferSource;
use super::backend::{
    Chunk, Command, Failure, Key, MAX_DESCRIPTION, MAX_PENDING, MAX_QUEUE, Reply, Settings, Worker,
};
use crate::dom::bindings::codegen::Bindings::WebCodecsBinding::{
    CodecState, WebCodecsErrorCallback,
};
use crate::dom::bindings::refcounted::Trusted;
use crate::dom::bindings::reflector::DomGlobal;
use crate::dom::domexception::{DOMErrorName, DOMException};
use crate::dom::eventtarget::EventTarget;
use crate::dom::promise::{Promise, RootedPromise, TracedPromise};

pub(super) fn copy_description(
    cx: &mut JSContext,
    source: Option<&BufferSource>,
) -> Fallible<Option<BufferSource>> {
    let Some(source) = source else {
        return Ok(None);
    };
    let data = super::read(source, cx.no_gc())?;
    if data.len() > MAX_DESCRIPTION {
        return Ok(None);
    }
    let bytes = data.to_vec();
    rooted!(&in(cx) let mut obj=std::ptr::null_mut::<js::jsapi::JSObject>());
    let copy = create_buffer_source::<ArrayBufferU8>(cx, &bytes, obj.handle_mut())
        .map_err(|_| Error::JSFailed)?;
    Ok(Some(BufferSource::ArrayBuffer(copy)))
}

#[derive(JSTraceable, MallocSizeOf)]
pub(super) struct Queue {
    pub state: Cell<CodecState>,
    pub size: Cell<u32>,
    generation: Cell<u64>,
    key_required: Cell<bool>,
    #[no_trace]
    #[ignore_malloc_size_of = "Fixed-size parser state"]
    key: Cell<Option<Key>>,
    bytes: Cell<usize>,
    flushes: DomRefCell<VecDeque<TracedPromise>>,
    error: TracedCallback<WebCodecsErrorCallback>,
    #[no_trace]
    #[ignore_malloc_size_of = "Native pipeline bounded by the codec worker"]
    worker: RefCell<Option<Worker>>,
}

impl Queue {
    pub(super) fn new(error: TracedCallback<WebCodecsErrorCallback>) -> Self {
        Self {
            state: Cell::new(CodecState::Unconfigured),
            size: Cell::new(0),
            generation: Cell::new(0),
            key_required: Cell::new(true),
            key: Cell::new(None),
            bytes: Cell::new(0),
            flushes: Default::default(),
            error,
            worker: Default::default(),
        }
    }
}

pub(super) trait Decoder: DomObject + DomGlobal + Sized {
    type Metadata: Copy + Send + 'static;
    fn queue(&self) -> &Queue;
    fn metadata(&self) -> Self::Metadata;
    fn target(&self) -> &EventTarget;
    fn output(&self, cx: &mut JSContext, reply: Reply, metadata: Self::Metadata) -> ErrorResult;

    fn reply(&self, cx: &mut JSContext, generation: u64, reply: Reply, metadata: Self::Metadata) {
        let q = self.queue();
        if generation != q.generation.get() || q.state.get() != CodecState::Configured {
            return;
        }
        match reply {
            Reply::Dequeued(bytes) => {
                q.bytes.set(q.bytes.get().saturating_sub(bytes));
                q.size.set(q.size.get().saturating_sub(1));
                self.target().fire_event(cx, "dequeue".into());
            }
            Reply::Flushed => {
                let promise = q
                    .flushes
                    .safe_borrow_mut(cx.no_gc())
                    .pop_front()
                    .map(|p| p.root(cx));
                if let Some(promise) = promise {
                    promise.resolve_native(cx, &());
                }
            }
            Reply::Failed(error) => self.fail(cx, error),
            output => {
                if self.output(cx, output, metadata).is_err() {
                    self.fail(cx, Failure::Encoding);
                }
            }
        }
    }

    fn enqueue(&self, command: Command) -> Result<(), Failure> {
        let q = self.queue();
        let generation = q.generation.get();
        let this = Trusted::new(self);
        // A queued reconfiguration drains the previous pipeline first. Use
        // the metadata active at the time that operation was submitted.
        let metadata = self.metadata();
        let tasks = self
            .global()
            .task_manager()
            .dom_manipulation_task_source()
            .to_sendable();
        let mut slot = q.worker.borrow_mut();
        if slot.is_none() {
            *slot = Some(Worker::start()?);
        }
        slot.as_ref().ok_or(Failure::Limit)?.send(
            command,
            Box::new(move |reply| {
                let this = this.clone();
                tasks.queue(task!(codec_reply: move |cx| {
                    this.root().reply(cx,generation,reply,metadata);
                }));
            }),
        )
    }

    fn stop(&self, cx: &mut JSContext, state: CodecState, cause: Option<Failure>) {
        let q = self.queue();
        q.state.set(state);
        q.generation.set(q.generation.get().wrapping_add(1));
        q.worker.take();
        q.key.set(None);
        q.key_required.set(true);
        q.bytes.set(0);
        let previous = q.size.replace(0);
        let pending: Vec<_> = q
            .flushes
            .safe_borrow_mut(cx.no_gc())
            .drain(..)
            .map(|p| p.root(cx))
            .collect();
        for promise in pending {
            let reason = match cause {
                Some(Failure::Limit) => super::quota(),
                Some(Failure::Unsupported) => Error::NotSupported(None),
                Some(Failure::Encoding) => Error::Encoding(None),
                None => Error::Abort(None),
            };
            promise.reject_error(cx, reason);
        }
        if previous > 0 {
            self.global()
                .task_manager()
                .dom_manipulation_task_source()
                .queue_simple_event(self.target(), "dequeue".into());
        }
    }
    fn fail(&self, cx: &mut JSContext, failure: Failure) {
        let code = match failure {
            Failure::Unsupported => DOMErrorName::NotSupportedError,
            Failure::Limit => DOMErrorName::QuotaExceededError,
            Failure::Encoding => DOMErrorName::EncodingError,
        };
        self.stop(cx, CodecState::Closed, Some(failure));
        let error = DOMException::new(cx, &self.global(), code);
        let _ = self
            .queue()
            .error
            .Call__(cx, &error, ExceptionHandling::Report);
    }
    fn require_open(&self) -> ErrorResult {
        if self.queue().state.get() == CodecState::Closed {
            Err(Error::InvalidState(None))
        } else {
            Ok(())
        }
    }
    fn configure(&self, config: Option<Settings>) -> ErrorResult {
        self.require_open()?;
        let key = match &config {
            Some(Settings::Video(v)) => Some(v.key()),
            _ => None,
        };
        self.enqueue(Command::Configure(config))
            .map_err(|_| super::quota())?;
        let q = self.queue();
        q.state.set(CodecState::Configured);
        q.key.set(key);
        q.key_required.set(true);
        Ok(())
    }
    fn decode(&self, chunk: &Chunk) -> ErrorResult {
        let q = self.queue();
        if q.state.get() != CodecState::Configured {
            return Err(Error::InvalidState(None));
        }
        if q.key_required.get()
            && (!chunk.key || q.key.get().is_some_and(|key| !key.accepts(chunk.as_ref())))
        {
            return Err(Error::Data(Some("A key chunk is required".into())));
        }
        let bytes = q.bytes.get() + chunk.as_ref().len();
        if q.size.get() >= MAX_PENDING as u32 || bytes > MAX_QUEUE {
            return Err(super::quota());
        }
        self.enqueue(Command::Decode(chunk.clone()))
            .map_err(|_| super::quota())?;
        q.key_required.set(false);
        q.size.set(q.size.get() + 1);
        q.bytes.set(bytes);
        Ok(())
    }
    fn flush(&self, realm: &mut CurrentRealm) -> RootedPromise {
        let q = self.queue();
        let promise = Promise::new_in_realm(realm);
        if q.state.get() != CodecState::Configured {
            promise.reject_error(realm, Error::InvalidState(None));
        } else if q.flushes.borrow().len() >= MAX_PENDING || self.enqueue(Command::Flush).is_err() {
            promise.reject_error(realm, super::quota());
        } else {
            q.key_required.set(true);
            q.flushes
                .safe_borrow_mut(realm.no_gc())
                .push_back(promise.to_traced());
        }
        promise
    }
}
