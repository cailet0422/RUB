/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use super::backend::{Config, Preference, valid_size};
use super::backend::{Reply, Settings};
use super::decoder::{Decoder, Queue, copy_description};
use super::encodedvideochunk::EncodedVideoChunk;
use super::videoframe::{Metadata, VideoFrame};
use crate::dom::bindings::codegen::Bindings::WebCodecsBinding::{
    CodecState, HardwareAcceleration, VideoColorSpaceInit, VideoDecoderConfig, VideoDecoderInit,
    VideoDecoderMethods, VideoDecoderSupport, VideoFrameOutputCallback,
};
use crate::dom::bindings::reflector::DomGlobal;
use crate::dom::eventtarget::EventTarget;
use crate::dom::globalscope::GlobalScope;
use crate::dom::promise::{Promise, RootedPromise};
use dom_struct::dom_struct;
use js::context::{JSContext, NoGC};
use js::realm::CurrentRealm;
use js::rust::HandleObject;
use script_bindings::callback::{ExceptionHandling, TracedCallback};
use script_bindings::error::{Error, ErrorResult, Fallible};
use script_bindings::reflector::reflect_dom_object_with_proto;
use script_bindings::root::DomRoot;
use std::cell::Cell;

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
    let description = copy_description(cx, config.description.as_ref())?;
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
    queue: Queue,
    output: TracedCallback<VideoFrameOutputCallback>,
    metadata: Cell<Metadata>,
}

impl Decoder for VideoDecoder {
    type Metadata = Metadata;
    fn queue(&self) -> &Queue {
        &self.queue
    }
    fn target(&self) -> &EventTarget {
        &self.eventtarget
    }
    fn metadata(&self) -> Self::Metadata {
        self.metadata.get()
    }
    fn output(&self, cx: &mut JSContext, reply: Reply, metadata: Metadata) -> ErrorResult {
        let Reply::Frame(frame) = reply else {
            return Err(Error::Encoding(None));
        };
        let frame = VideoFrame::decoded(cx, &self.global(), frame, metadata)?;
        let _ = self.output.Call__(cx, &frame, ExceptionHandling::Report);
        Ok(())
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
                queue: Queue::new(init.error.clone()),
                metadata: Default::default(),
                output: init.output.clone(),
            }),
            global,
            proto,
        ))
    }
    event_handler!(dequeue, GetOndequeue, SetOndequeue);
    fn State(&self) -> CodecState {
        self.queue.state.get()
    }
    fn DecodeQueueSize(&self) -> u32 {
        self.queue.size.get()
    }
    fn IsConfigSupported(
        realm: &mut CurrentRealm,
        _: &GlobalScope,
        config: &VideoDecoderConfig,
    ) -> RootedPromise {
        let promise = Promise::new_in_realm(realm);
        match support(realm, config) {
            Ok(result) => promise.resolve_native(realm, &result),
            Err(err) => promise.reject_error(realm, err),
        }
        promise
    }
    fn Configure(&self, cx: &mut JSContext, config: &VideoDecoderConfig) -> ErrorResult {
        self.configure(probe(config, cx.no_gc())?.map(Settings::Video))?;
        self.metadata.set(Metadata::new(config));
        Ok(())
    }
    fn Decode(&self, _: &mut JSContext, chunk: &EncodedVideoChunk) -> ErrorResult {
        self.decode(chunk.chunk())
    }
    fn Flush(&self, realm: &mut CurrentRealm) -> RootedPromise {
        self.flush(realm)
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
