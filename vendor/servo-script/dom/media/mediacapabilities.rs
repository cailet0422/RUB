/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! https://w3c.github.io/media-capabilities/#decodinginfo
//! Query the actual playback backend with the whole container/codec pair.
//! Plugin availability does not measure smoothness or power consumption.

use dom_struct::dom_struct;
use js::context::JSContext;
use js::realm::CurrentRealm;
use script_bindings::error::{Error, Fallible};
use script_bindings::reflector::{Reflector, reflect_dom_object};
use script_bindings::root::DomRoot;
use servo_media::{ServoMedia, SupportsMediaType};

use crate::dom::bindings::codegen::Bindings::MediaCapabilitiesBinding::{
    MediaCapabilitiesDecodingInfo, MediaCapabilitiesMethods, MediaDecodingConfiguration,
    MediaDecodingType,
};
use crate::dom::bindings::refcounted::TrustedPromise;
use crate::dom::bindings::reflector::DomGlobal;
use crate::dom::globalscope::GlobalScope;
use crate::dom::promise::{Promise, RootedPromise};

#[dom_struct]
pub(crate) struct MediaCapabilities {
    reflector_: Reflector,
}

impl MediaCapabilities {
    pub(crate) fn new(cx: &mut JSContext, global: &GlobalScope) -> DomRoot<Self> {
        reflect_dom_object(
            cx,
            Box::new(Self {
                reflector_: Reflector::new(),
            }),
            global,
        )
    }
}

fn invalid() -> Error {
    Error::Type(c"Invalid media decoding configuration".to_owned())
}

fn content_type(value: &str, kind: &str) -> Fallible<mime::Mime> {
    let media = value.parse::<mime::Mime>().map_err(|_| invalid())?;
    if media.type_() != kind && media.type_() != mime::APPLICATION
        || media.params().count() > 1
        || media.params().any(|(name, value)| {
            name != "codecs" || value.as_str().trim().is_empty() || value.as_str().contains(',')
        })
    {
        return Err(invalid());
    }
    Ok(media)
}

struct Query {
    kind: MediaDecodingType,
    streams: Vec<mime::Mime>,
    encrypted: bool,
}

impl Query {
    fn new(c: &MediaDecodingConfiguration) -> Fallible<Self> {
        let mut streams = vec![];
        if let Some(v) = &c.video {
            if *v.framerate <= 0. || v.width == 0 || v.height == 0 {
                return Err(invalid());
            }
            streams.push(content_type(&v.contentType.str(), "video")?);
        }
        if let Some(a) = &c.audio {
            if a.samplerate == Some(0) {
                return Err(invalid());
            }
            streams.push(content_type(&a.contentType.str(), "audio")?);
        }
        if streams.is_empty() {
            return Err(invalid());
        }
        Ok(Self {
            kind: c.type_,
            streams,
            encrypted: c.keySystemConfiguration.is_some(),
        })
    }

    fn supported(&self) -> bool {
        !self.encrypted
            && self.streams.iter().all(|media| match self.kind {
                MediaDecodingType::File => match ServoMedia::get().can_play_type(media.as_ref()) {
                    SupportsMediaType::No => false,
                    SupportsMediaType::Probably => true,
                    // A bare MP4/WebM container does not identify any decoder.
                    SupportsMediaType::Maybe => matches!(
                        media.essence_str(),
                        "audio/mpeg" | "audio/mp3" | "audio/opus" | "audio/aac" | "audio/flac"
                    ),
                },
                #[cfg(feature = "mse")]
                MediaDecodingType::Media_source => {
                    servo_media_gstreamer::mse::is_type_supported(media.as_ref())
                }
                #[cfg(not(feature = "mse"))]
                MediaDecodingType::Media_source => false,
                MediaDecodingType::Webrtc => false,
            })
    }
}

impl MediaCapabilitiesMethods<crate::DomTypeHolder> for MediaCapabilities {
    fn DecodingInfo(
        &self,
        realm: &mut CurrentRealm,
        config: &MediaDecodingConfiguration,
    ) -> RootedPromise {
        let promise = Promise::new_in_realm(realm);
        let query = match Query::new(config) {
            Ok(query) => query,
            Err(err) => {
                promise.reject_error(realm, err);
                return promise;
            }
        };
        let pending = TrustedPromise::new(&promise);
        self.global()
            .task_manager()
            .dom_manipulation_task_source()
            .queue(task!(media_decoding_info: move |cx| {
                let info = MediaCapabilitiesDecodingInfo {
                    supported: Some(query.supported()),
                    smooth: Some(false),
                    powerEfficient: Some(false),
                    ..Default::default()
                };
                pending.root(cx).resolve_native(cx, &info);
            }));
        promise
    }
}
