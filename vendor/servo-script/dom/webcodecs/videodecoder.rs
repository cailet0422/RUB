/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! https://w3c.github.io/webcodecs/#videodecoder-interface
//! Control operations are FIFO. Reset and close invalidate the generation
//! synchronously so an already queued output cannot leak into the next decode.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;

use dom_struct::dom_struct;
use js::context::{JSContext, NoGC};
use js::realm::CurrentRealm;
use js::rust::HandleObject;
use js::typedarray::ArrayBufferU8;
use script_bindings::buffer_source::create_buffer_source;
use script_bindings::callback::{ExceptionHandling, TracedCallback};
use script_bindings::cell::DomRefCell;
use script_bindings::error::{Error, ErrorResult, Fallible};
use script_bindings::reflector::reflect_dom_object_with_proto;
use script_bindings::root::DomRoot;

use super::BufferSource;
use super::backend::{
    Command, Config, Failure, Key, MAX_QUEUE, Preference, Reply, Worker, valid_size,
};
use super::encodedvideochunk::EncodedVideoChunk;
use super::videoframe::VideoFrame;
use crate::dom::bindings::codegen::Bindings::WebCodecsBinding::{
    CodecState, HardwareAcceleration, VideoColorSpaceInit, VideoDecoderConfig, VideoDecoderInit,
    VideoDecoderMethods, VideoDecoderSupport, VideoFrameOutputCallback, WebCodecsErrorCallback,
};
use crate::dom::bindings::refcounted::Trusted;
use crate::dom::bindings::reflector::DomGlobal;
use crate::dom::domexception::{DOMErrorName, DOMException};
use crate::dom::eventtarget::EventTarget;
use crate::dom::globalscope::GlobalScope;
use crate::dom::promise::{Promise, RootedPromise, TracedPromise};

fn probe(config: &VideoDecoderConfig, token: &NoGC) -> Fallible<Option<Config>> {
    let codec = config.codec.str();
    if codec.trim().is_empty() {
        return Err(Error::Type(c"Missing video codec".to_owned()));
    }
    for pair in [
        (config.codedWidth, config.codedHeight),
        (config.displayAspectWidth, config.displayAspectHeight),
    ] {
        match pair {
            (None, None) => (),
            (Some(w), Some(h)) if w > 0 && h > 0 => {
                if !valid_size(w, h) {
                    return Ok(None);
                }
            }
            _ => {
                return Err(Error::Type(
                    c"Expected nonzero paired video dimensions".to_owned(),
                ));
            }
        }
    }
    let description = config
        .description
        .as_ref()
        .map(|src| super::read(src, token))
        .transpose()?
        .unwrap_or_default();
    let preference = match config.hardwareAcceleration {
        HardwareAcceleration::Prefer_hardware => Preference::Hardware,
        HardwareAcceleration::Prefer_software => Preference::Software,
        HardwareAcceleration::No_preference => Preference::Auto,
    };
    Ok(Config::probe(&codec, description, preference))
}

fn support(cx: &mut JSContext, config: &VideoDecoderConfig) -> Fallible<VideoDecoderSupport> {
    let supported = probe(config, cx.no_gc())?.is_some();
    let mut description = None;
    if let Some(source) = config.description.as_ref() {
        let bytes = super::read(source, cx.no_gc())?;
        if bytes.len() <= 1024 * 1024 {
            let bytes = bytes.to_vec();
            rooted!(&in(cx) let mut obj = std::ptr::null_mut::<js::jsapi::JSObject>());
            let copy = create_buffer_source::<ArrayBufferU8>(cx, &bytes, obj.handle_mut())
                .map_err(|_| Error::JSFailed)?;
            description = Some(BufferSource::ArrayBuffer(copy));
        }
    }
    let config = VideoDecoderConfig {
        codec: config.codec.clone(),
        codedWidth: config.codedWidth,
        codedHeight: config.codedHeight,
        displayAspectWidth: config.displayAspectWidth,
        displayAspectHeight: config.displayAspectHeight,
        description,
        hardwareAcceleration: config.hardwareAcceleration,
        optimizeForLatency: config.optimizeForLatency,
        colorSpace: config.colorSpace.as_ref().map(|c| VideoColorSpaceInit {
            primaries: c.primaries,
            transfer: c.transfer,
            matrix: c.matrix,
            fullRange: c.fullRange,
        }),
    };
    Ok(VideoDecoderSupport {
        supported: Some(supported),
        config: Some(config),
    })
}

#[dom_struct]
pub(crate) struct VideoDecoder {
    eventtarget: EventTarget,
    state: Cell<CodecState>,
    generation: Cell<u64>,
    key_required: Cell<bool>,
    #[no_trace]
    #[ignore_malloc_size_of = "Fixed-size parser state"]
    key: Cell<Option<Key>>,
    queue_size: Cell<u32>,
    queued_bytes: Cell<usize>,
    flushes: DomRefCell<VecDeque<TracedPromise>>,
    output: TracedCallback<VideoFrameOutputCallback>,
    error: TracedCallback<WebCodecsErrorCallback>,
    #[no_trace]
    #[ignore_malloc_size_of = "Native pipeline owned and bounded by the codec worker"]
    worker: RefCell<Option<Worker>>,
}

impl VideoDecoder {
    fn reply(&self, cx: &mut JSContext, generation: u64, reply: Reply) {
        if generation != self.generation.get() || self.state.get() != CodecState::Configured {
            return;
        }
        match reply {
            Reply::Dequeued(bytes) => {
                self.queued_bytes
                    .set(self.queued_bytes.get().saturating_sub(bytes));
                self.queue_size.set(self.queue_size.get().saturating_sub(1));
                self.eventtarget.fire_event(cx, "dequeue".into());
            }
            Reply::Frame(frame) => match VideoFrame::decoded(cx, &self.global(), frame) {
                Ok(frame) => {
                    let _ = self.output.Call__(cx, &frame, ExceptionHandling::Report);
                }
                Err(_) => self.fail(cx, Failure::Encoding),
            },
            Reply::Flushed => {
                let promise = self
                    .flushes
                    .safe_borrow_mut(cx.no_gc())
                    .pop_front()
                    .map(|p| p.root(cx));
                if let Some(promise) = promise {
                    promise.resolve_native(cx, &());
                }
            }
            Reply::Failed(error) => self.fail(cx, error),
        }
    }

    fn enqueue(&self, command: Command) -> Result<(), Failure> {
        let generation = self.generation.get();
        let this = Trusted::new(self);
        let tasks = self
            .global()
            .task_manager()
            .dom_manipulation_task_source()
            .to_sendable();
        let mut slot = self.worker.borrow_mut();
        if slot.is_none() {
            *slot = Some(Worker::start()?);
        }
        slot.as_ref().ok_or(Failure::Limit)?.send(
            command,
            Box::new(move |reply| {
                let this = this.clone();
                tasks.queue(task!(codec_reply: move |cx| {
                    this.root().reply(cx, generation, reply);
                }));
            }),
        )
    }

    fn stop(&self, cx: &mut JSContext, state: CodecState, cause: Option<Failure>) {
        self.state.set(state);
        self.generation.set(self.generation.get().wrapping_add(1));
        self.worker.take();
        self.key.set(None);
        self.key_required.set(true);
        self.queued_bytes.set(0);
        let previous = self.queue_size.replace(0);
        let pending: Vec<_> = self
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
                .queue_simple_event(&self.eventtarget, "dequeue".into());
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
        let _ = self.error.Call__(cx, &error, ExceptionHandling::Report);
    }

    fn require_open(&self) -> ErrorResult {
        if self.state.get() == CodecState::Closed {
            Err(Error::InvalidState(None))
        } else {
            Ok(())
        }
    }
}

impl VideoDecoderMethods<crate::DomTypeHolder> for VideoDecoder {
    fn Constructor(
        cx: &mut JSContext,
        global: &GlobalScope,
        proto: Option<HandleObject>,
        init: &VideoDecoderInit,
    ) -> Fallible<DomRoot<Self>> {
        Ok(reflect_dom_object_with_proto(
            cx,
            Box::new(Self {
                eventtarget: EventTarget::new_inherited(),
                state: Cell::new(CodecState::Unconfigured),
                generation: Cell::new(0),
                key_required: Cell::new(true),
                key: Cell::new(None),
                queue_size: Cell::new(0),
                queued_bytes: Cell::new(0),
                flushes: Default::default(),
                worker: Default::default(),
                output: init.output.clone(),
                error: init.error.clone(),
            }),
            global,
            proto,
        ))
    }
    event_handler!(dequeue, GetOndequeue, SetOndequeue);
    fn State(&self) -> CodecState {
        self.state.get()
    }
    fn DecodeQueueSize(&self) -> u32 {
        self.queue_size.get()
    }

    fn IsConfigSupported(
        realm: &mut CurrentRealm,
        _: &GlobalScope,
        config: &VideoDecoderConfig,
    ) -> RootedPromise {
        let promise = Promise::new_in_realm(realm);
        match support(realm, config) {
            Ok(result) => promise.resolve_native(realm, &result),
            Err(error) => promise.reject_error(realm, error),
        }
        promise
    }

    fn Configure(&self, cx: &mut JSContext, config: &VideoDecoderConfig) -> ErrorResult {
        self.require_open()?;
        let config = probe(config, cx.no_gc())?;
        let key = config.as_ref().map(Config::key);
        self.enqueue(Command::Configure(config))
            .map_err(|_| super::quota())?;
        self.state.set(CodecState::Configured);
        self.key.set(key);
        self.key_required.set(true);
        Ok(())
    }

    fn Decode(&self, _: &mut JSContext, chunk: &EncodedVideoChunk) -> ErrorResult {
        if self.state.get() != CodecState::Configured {
            return Err(Error::InvalidState(None));
        }
        let chunk = chunk.chunk();
        if self.key_required.get()
            && (!chunk.key
                || self
                    .key
                    .get()
                    .is_some_and(|key| !key.accepts(chunk.as_ref())))
        {
            return Err(Error::Data(Some("A key frame is required".into())));
        }
        let bytes = self.queued_bytes.get() + chunk.as_ref().len();
        if self.queue_size.get() >= 128 || bytes > MAX_QUEUE {
            return Err(super::quota());
        }
        self.enqueue(Command::Decode(chunk.clone()))
            .map_err(|_| super::quota())?;
        self.key_required.set(false);
        self.queue_size.set(self.queue_size.get() + 1);
        self.queued_bytes.set(bytes);
        Ok(())
    }

    fn Flush(&self, realm: &mut CurrentRealm) -> RootedPromise {
        let promise = Promise::new_in_realm(realm);
        if self.state.get() != CodecState::Configured {
            promise.reject_error(realm, Error::InvalidState(None));
        } else if self.flushes.borrow().len() >= 128 || self.enqueue(Command::Flush).is_err() {
            promise.reject_error(realm, super::quota());
        } else {
            self.key_required.set(true);
            self.flushes
                .safe_borrow_mut(realm.no_gc())
                .push_back(promise.to_traced());
        }
        promise
    }
    fn Reset(&self, cx: &mut JSContext) -> ErrorResult {
        self.require_open()?;
        self.stop(cx, CodecState::Unconfigured, None);
        Ok(())
    }
    fn Close(&self, cx: &mut JSContext) -> ErrorResult {
        self.require_open()?;
        self.stop(cx, CodecState::Closed, None);
        Ok(())
    }
}
