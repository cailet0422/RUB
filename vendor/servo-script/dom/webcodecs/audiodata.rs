/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! https://w3c.github.io/webcodecs/#audiodata-interface
//! Store the input's exact bytes. Native output is interleaved F32LE. Planar
//! access and sample conversion happen only on an explicit copyTo.

use std::cell::RefCell;
use std::sync::Arc;

use dom_struct::dom_struct;
use js::context::{JSContext, NoGC};
use js::rust::HandleObject;
use script_bindings::error::{Error, ErrorResult, Fallible};
use script_bindings::reflector::{Reflector, reflect_dom_object_with_proto};
use script_bindings::root::DomRoot;

use super::BufferSource;
use super::backend::{AudioFrame, MAX_CHANNELS, MAX_CHUNK, MAX_RATE, Storage};
use crate::dom::bindings::codegen::Bindings::WebCodecsBinding::{
    AudioDataCopyToOptions, AudioDataInit, AudioDataMethods, AudioSampleFormat as Format,
};
use crate::dom::bindings::num::Finite;
use crate::dom::bindings::reflector::DomGlobal;
use crate::dom::globalscope::GlobalScope;

fn bounds() -> Error {
    Error::Range(c"Audio plane or frame out of range".to_owned())
}

fn planar(format: Format) -> bool {
    use Format::*;
    matches!(format, U8_planar | S16_planar | S32_planar | F32_planar)
}

fn width(format: Format) -> usize {
    use Format::*;
    match format {
        U8 | U8_planar => 1,
        S16 | S16_planar => 2,
        _ => 4,
    }
}

fn unpack(format: Format, src: &[u8]) -> Fallible<f64> {
    use Format::*;
    Ok(match format {
        U8 | U8_planar => (f64::from(src[0]) - 128.) / 128.,
        S16 | S16_planar => {
            f64::from(i16::from_le_bytes(src.try_into().map_err(|_| bounds())?)) / 32768.
        }
        S32 | S32_planar => {
            f64::from(i32::from_le_bytes(src.try_into().map_err(|_| bounds())?)) / 2147483648.
        }
        F32 | F32_planar => f64::from(f32::from_le_bytes(src.try_into().map_err(|_| bounds())?)),
    })
}

fn pack(format: Format, dst: &mut [u8], sample: f64) {
    use Format::*;
    // Rust's float-to-integer casts saturate outside the destination range.
    match format {
        U8 | U8_planar => dst[0] = (sample * 128. + 128.).round() as u8,
        S16 | S16_planar => dst.copy_from_slice(&((sample * 32768.).round() as i16).to_le_bytes()),
        S32 | S32_planar => {
            dst.copy_from_slice(&((sample * 2147483648.).round() as i32).to_le_bytes())
        }
        F32 | F32_planar => dst.copy_from_slice(&(sample as f32).to_le_bytes()),
    }
}

#[derive(Clone)]
struct Samples {
    format: Format,
    rate: Finite<f32>,
    channels: u32,
    frames: u32,
    bytes: Arc<Storage>,
}
impl Samples {
    fn layout(&self, options: &AudioDataCopyToOptions) -> Fallible<(Format, u32)> {
        let format = options.format.unwrap_or(self.format);
        let planes = if planar(format) { self.channels } else { 1 };
        if options.planeIndex >= planes || options.frameOffset >= self.frames {
            return Err(bounds());
        }
        let available = self.frames - options.frameOffset;
        let frames = options.frameCount.unwrap_or(available);
        if frames > available {
            return Err(bounds());
        }
        let samples = if planar(format) {
            frames
        } else {
            frames.checked_mul(self.channels).ok_or_else(bounds)?
        };
        Ok((
            format,
            samples
                .checked_mul(width(format) as u32)
                .ok_or_else(bounds)?,
        ))
    }
    fn copy(
        &self,
        dst: &mut [u8],
        format: Format,
        options: &AudioDataCopyToOptions,
    ) -> ErrorResult {
        let bytes = self.bytes.as_ref().as_ref();
        let from = width(self.format);
        let channels = self.channels as usize;
        let offset = options.frameOffset as usize;
        if format == self.format {
            let index = if planar(format) {
                options.planeIndex as usize * self.frames as usize + offset
            } else {
                offset * channels
            };
            let start = index * from;
            dst.copy_from_slice(bytes.get(start..start + dst.len()).ok_or_else(bounds)?);
            return Ok(());
        }
        for (n, out) in dst.chunks_exact_mut(width(format)).enumerate() {
            let (frame, channel) = if planar(format) {
                (offset + n, options.planeIndex as usize)
            } else {
                (offset + n / channels, n % channels)
            };
            let index = if planar(self.format) {
                channel * self.frames as usize + frame
            } else {
                frame * channels + channel
            };
            let start = index * from;
            let input = bytes.get(start..start + from).ok_or_else(bounds)?;
            pack(format, out, unpack(self.format, input)?);
        }
        Ok(())
    }
}

#[dom_struct]
pub(crate) struct AudioData {
    reflector_: Reflector,
    #[no_trace]
    #[ignore_malloc_size_of = "Shared storage is charged once by the codec backend"]
    samples: RefCell<Option<Samples>>,
    timestamp: i64,
}

impl AudioData {
    fn from_samples(
        cx: &mut JSContext,
        global: &GlobalScope,
        proto: Option<HandleObject>,
        samples: Samples,
        timestamp: i64,
    ) -> DomRoot<Self> {
        reflect_dom_object_with_proto(
            cx,
            Box::new(Self {
                reflector_: Reflector::new(),
                samples: RefCell::new(Some(samples)),
                timestamp,
            }),
            global,
            proto,
        )
    }
    pub(super) fn decoded(
        cx: &mut JSContext,
        global: &GlobalScope,
        frame: AudioFrame,
    ) -> Fallible<DomRoot<Self>> {
        let samples = Samples {
            format: Format::F32,
            rate: Finite::wrap(frame.sample_rate as f32),
            channels: frame.channels,
            frames: frame.frames,
            bytes: frame.data,
        };
        Ok(Self::from_samples(
            cx,
            global,
            None,
            samples,
            frame.timestamp,
        ))
    }
    fn samples(&self) -> Fallible<Samples> {
        self.samples
            .borrow()
            .clone()
            .ok_or(Error::InvalidState(None))
    }
}

impl AudioDataMethods<crate::DomTypeHolder> for AudioData {
    fn Constructor(
        cx: &mut JSContext,
        global: &GlobalScope,
        proto: Option<HandleObject>,
        init: &AudioDataInit,
    ) -> Fallible<DomRoot<Self>> {
        let invalid = || Error::Type(c"Invalid audio data".to_owned());
        if *init.sampleRate <= 0. || init.numberOfChannels == 0 || init.numberOfFrames == 0 {
            return Err(invalid());
        }
        if *init.sampleRate > MAX_RATE as f32 || init.numberOfChannels > MAX_CHANNELS {
            return Err(Error::NotSupported(None));
        }
        let size = init
            .numberOfFrames
            .checked_mul(init.numberOfChannels)
            .and_then(|n| n.checked_mul(width(init.format) as u32))
            .ok_or_else(invalid)? as usize;
        let data = super::read(&init.data, cx.no_gc())?
            .get(..size)
            .ok_or_else(invalid)?;
        if size > MAX_CHUNK {
            return Err(super::quota());
        }
        let mut bytes = Storage::zeroed(size).ok_or_else(super::quota)?;
        bytes.bytes_mut().copy_from_slice(data);
        super::transfer(cx, &init.transfer)?;
        let samples = Samples {
            format: init.format,
            rate: init.sampleRate,
            channels: init.numberOfChannels,
            frames: init.numberOfFrames,
            bytes: Arc::new(bytes),
        };
        Ok(Self::from_samples(
            cx,
            global,
            proto,
            samples,
            init.timestamp,
        ))
    }
    fn GetFormat(&self) -> Option<Format> {
        self.samples.borrow().as_ref().map(|s| s.format)
    }
    fn SampleRate(&self) -> Finite<f32> {
        self.samples
            .borrow()
            .as_ref()
            .map(|s| s.rate)
            .unwrap_or_default()
    }
    fn NumberOfFrames(&self) -> u32 {
        self.samples.borrow().as_ref().map_or(0, |s| s.frames)
    }
    fn NumberOfChannels(&self) -> u32 {
        self.samples.borrow().as_ref().map_or(0, |s| s.channels)
    }
    fn Duration(&self) -> u64 {
        self.samples.borrow().as_ref().map_or(0, |s| {
            (f64::from(s.frames) * 1000000. / f64::from(*s.rate)) as u64
        })
    }
    fn Timestamp(&self) -> i64 {
        self.timestamp
    }
    fn AllocationSize(&self, options: &AudioDataCopyToOptions) -> Fallible<u32> {
        Ok(self.samples()?.layout(options)?.1)
    }
    fn CopyTo(
        &self,
        token: &NoGC,
        mut destination: BufferSource,
        options: &AudioDataCopyToOptions,
    ) -> ErrorResult {
        let source = self.samples()?;
        let (format, size) = source.layout(options)?;
        source.copy(
            super::write(&mut destination, token, size as usize)?,
            format,
            options,
        )
    }
    fn Clone(&self, cx: &mut JSContext) -> Fallible<DomRoot<Self>> {
        Ok(Self::from_samples(
            cx,
            &self.global(),
            None,
            self.samples()?,
            self.timestamp,
        ))
    }
    fn Close(&self) {
        self.samples.take();
    }
}
