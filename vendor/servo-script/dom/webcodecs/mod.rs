/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! WebCodecs audio and video decoding. Each codec job owns a copy of its input before
//! control returns to JS. No JS heap pointers cross into native media code.

use crate::dom::bindings::codegen::UnionTypes::ArrayBufferViewOrArrayBuffer as BufferSource;
use js::context::{JSContext, NoGC};
use js::jsapi::{Heap, JSObject};
use js::typedarray::{ArrayBuffer, ArrayBufferU8};
use script_bindings::buffer_source::HeapBufferSource;
use script_bindings::error::{Error, ErrorResult, Fallible};
use std::collections::HashSet;

mod backend;
mod decoder;
mod encoded;
pub(crate) mod encodedvideochunk {
    pub(crate) use super::encoded::EncodedVideoChunk;
}
pub(crate) mod encodedaudiochunk {
    pub(crate) use super::encoded::EncodedAudioChunk;
}
pub(crate) mod audiodata;
pub(crate) mod audiodecoder;
pub(crate) mod videocolorspace;
pub(crate) mod videodecoder;
pub(crate) mod videoframe;

fn quota() -> Error {
    Error::QuotaExceeded {
        quota: None,
        requested: None,
    }
}

fn read<'a>(source: &'a BufferSource, token: &'a NoGC) -> Fallible<&'a [u8]> {
    match source {
        BufferSource::ArrayBufferView(view) => view.as_slice_safe(token),
        BufferSource::ArrayBuffer(buffer) => buffer.as_slice_safe(token),
    }
    .ok_or_else(|| Error::Type(c"Detached buffer".to_owned()))
}

fn write<'a>(
    destination: &'a mut BufferSource,
    token: &'a NoGC,
    size: usize,
) -> Fallible<&'a mut [u8]> {
    match destination {
        BufferSource::ArrayBufferView(view) => view.as_mut_slice_safe(token),
        BufferSource::ArrayBuffer(buffer) => buffer.as_mut_slice_safe(token),
    }
    .and_then(|slice| slice.get_mut(..size))
    .ok_or_else(|| Error::Type(c"Detached or undersized buffer".to_owned()))
}

// The IDL generator supports object sequences for transfer lists (as used for
// postMessage). Restrict entries to detachable ArrayBuffers and validate the
// entire list before transferring any of them.
fn transfer(cx: &mut JSContext, list: &[Box<Heap<*mut JSObject>>]) -> ErrorResult {
    let mut seen = HashSet::new();
    for object in list {
        let ptr = object.get();
        if ArrayBuffer::from(ptr).is_err() {
            return Err(Error::Type(c"Expected an ArrayBuffer".to_owned()));
        }
        rooted!(&in(cx) let buffer = ptr);
        if !seen.insert(ptr)
            || !HeapBufferSource::<ArrayBufferU8>::new(buffer.handle())
                .can_transfer_array_buffer(cx)
        {
            return Err(Error::DataClone(None));
        }
    }
    for object in list {
        rooted!(&in(cx) let buffer = object.get());
        if !HeapBufferSource::<ArrayBufferU8>::new(buffer.handle()).detach_buffer(cx) {
            return Err(Error::DataClone(None));
        }
    }
    Ok(())
}
