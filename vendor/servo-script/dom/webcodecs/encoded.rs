/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::sync::Arc;

use dom_struct::dom_struct;
use js::context::{JSContext, NoGC};
use js::rust::HandleObject;
use script_bindings::error::{Error, ErrorResult, Fallible};
use script_bindings::reflector::{Reflector, reflect_dom_object_with_proto};
use script_bindings::root::DomRoot;

use super::BufferSource;
use super::backend::{Chunk, MAX_CHUNK, Storage, Timing};
use crate::dom::bindings::codegen::Bindings::WebCodecsBinding::{
    EncodedAudioChunkInit, EncodedAudioChunkMethods, EncodedAudioChunkType, EncodedVideoChunkInit,
    EncodedVideoChunkMethods, EncodedVideoChunkType,
};
use crate::dom::globalscope::GlobalScope;

macro_rules! encoded_chunk {
    ($name:ident,$methods:ident,$init:ident,$kind:ident) => {
        #[dom_struct]
        pub(crate) struct $name {
            reflector_: Reflector,
            #[no_trace]
            #[ignore_malloc_size_of = "Shared storage is charged once by the codec backend"]
            chunk: Chunk,
        }

        impl $name {
            pub(super) fn chunk(&self) -> &Chunk {
                &self.chunk
            }
        }

        impl $methods<crate::DomTypeHolder> for $name {
            fn Constructor(
                cx: &mut JSContext,
                global: &GlobalScope,
                proto: Option<HandleObject>,
                init: &$init,
            ) -> Fallible<DomRoot<Self>> {
                let data = super::read(&init.data, cx.no_gc())?;
                if data.len() > MAX_CHUNK {
                    return Err(Error::Range(
                        c"Encoded chunk exceeds storage limit".to_owned(),
                    ));
                }
                let mut storage = Storage::zeroed(data.len()).ok_or_else(super::quota)?;
                storage.bytes_mut().copy_from_slice(data);
                super::transfer(cx, &init.transfer)?;
                let chunk = Chunk {
                    key: init.type_ == $kind::Key,
                    timing: Timing {
                        timestamp: init.timestamp,
                        duration: init.duration,
                    },
                    data: Arc::new(storage),
                };
                Ok(reflect_dom_object_with_proto(
                    cx,
                    Box::new(Self {
                        reflector_: Reflector::new(),
                        chunk,
                    }),
                    global,
                    proto,
                ))
            }
            fn Type(&self) -> $kind {
                if self.chunk.key {
                    $kind::Key
                } else {
                    $kind::Delta
                }
            }
            fn Timestamp(&self) -> i64 {
                self.chunk.timing.timestamp
            }
            fn GetDuration(&self) -> Option<u64> {
                self.chunk.timing.duration
            }
            fn ByteLength(&self) -> u32 {
                self.chunk.as_ref().len() as u32
            }
            fn CopyTo(&self, no_gc: &NoGC, mut destination: BufferSource) -> ErrorResult {
                let bytes = self.chunk.as_ref();
                super::write(&mut destination, no_gc, bytes.len())?.copy_from_slice(bytes);
                Ok(())
            }
        }
    };
}
encoded_chunk!(
    EncodedAudioChunk,
    EncodedAudioChunkMethods,
    EncodedAudioChunkInit,
    EncodedAudioChunkType
);
encoded_chunk!(
    EncodedVideoChunk,
    EncodedVideoChunkMethods,
    EncodedVideoChunkInit,
    EncodedVideoChunkType
);
