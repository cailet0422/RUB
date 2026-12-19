/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use super::audiodata::AudioData;
use super::backend::AudioConfig;
use super::backend::{Reply, Settings};
use super::decoder::{Decoder, Queue, copy_description};
use super::encodedaudiochunk::EncodedAudioChunk;
use crate::dom::bindings::codegen::Bindings::WebCodecsBinding::{
    AudioDataOutputCallback, AudioDecoderConfig, AudioDecoderInit, AudioDecoderMethods,
    AudioDecoderSupport, CodecState,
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

fn probe(c: &AudioDecoderConfig, token: &NoGC) -> Fallible<Option<AudioConfig>> {
    if c.codec.str().trim().is_empty() || c.sampleRate == 0 || c.numberOfChannels == 0 {
        return Err(Error::Type(
            c"Expected a codec, sample rate and channel count".to_owned(),
        ));
    }
    let desc = c
        .description
        .as_ref()
        .map(|src| super::read(src, token))
        .transpose()?
        .unwrap_or_default();
    Ok(AudioConfig::probe(
        &c.codec.str(),
        c.sampleRate,
        c.numberOfChannels,
        desc,
    ))
}
fn support(cx: &mut JSContext, config: &AudioDecoderConfig) -> Fallible<AudioDecoderSupport> {
    let supported = probe(config, cx.no_gc())?.is_some();
    let config = AudioDecoderConfig {
        codec: config.codec.clone(),
        description: copy_description(cx, config.description.as_ref())?,
        numberOfChannels: config.numberOfChannels,
        sampleRate: config.sampleRate,
    };
    Ok(AudioDecoderSupport {
        supported: Some(supported),
        config: Some(config),
    })
}
#[dom_struct]
pub(crate) struct AudioDecoder {
    eventtarget: EventTarget,
    queue: Queue,
    output: TracedCallback<AudioDataOutputCallback>,
}

impl Decoder for AudioDecoder {
    type Metadata = ();
    fn queue(&self) -> &Queue {
        &self.queue
    }
    fn target(&self) -> &EventTarget {
        &self.eventtarget
    }
    fn metadata(&self) {}
    fn output(&self, cx: &mut JSContext, reply: Reply, _: ()) -> ErrorResult {
        let Reply::Audio(frame) = reply else {
            return Err(Error::Encoding(None));
        };
        let frame = AudioData::decoded(cx, &self.global(), frame)?;
        let _ = self.output.Call__(cx, &frame, ExceptionHandling::Report);
        Ok(())
    }
}

impl AudioDecoderMethods<crate::DomTypeHolder> for AudioDecoder {
    fn Constructor(
        cx: &mut JSContext,
        global: &GlobalScope,
        proto: Option<HandleObject>,
        init: &AudioDecoderInit,
    ) -> Fallible<DomRoot<Self>> {
        Ok(reflect_dom_object_with_proto(
            cx,
            Box::new(Self {
                eventtarget: EventTarget::new_inherited(),
                queue: Queue::new(init.error.clone()),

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
        config: &AudioDecoderConfig,
    ) -> RootedPromise {
        let promise = Promise::new_in_realm(realm);
        match support(realm, config) {
            Ok(result) => promise.resolve_native(realm, &result),
            Err(err) => promise.reject_error(realm, err),
        }
        promise
    }
    fn Configure(&self, cx: &mut JSContext, config: &AudioDecoderConfig) -> ErrorResult {
        self.configure(probe(config, cx.no_gc())?.map(Settings::Audio))?;

        Ok(())
    }
    fn Decode(&self, _: &mut JSContext, chunk: &EncodedAudioChunk) -> ErrorResult {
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
