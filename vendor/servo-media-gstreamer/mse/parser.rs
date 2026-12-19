/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! A push-mode demuxer. Feeding a pad directly keeps append boundaries
//! synchronous on the parsing worker and preserves partial boxes between calls.
//! The only upstream endpoint is an in-memory pad. No URI is ever accepted.

use std::sync::{Arc, Mutex};

use gst::prelude::*;
use gstreamer as gst;

use super::{Error, MAX_APPEND, MAX_FRAMES};

#[derive(Clone, Copy)]
pub(super) struct Format {
    pub webm: bool,
    pub audio_only: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Kind {
    Audio,
    Video,
}

pub(super) struct CodedFrame {
    pub kind: Kind,
    pub caps: gst::Caps,
    pub buffer: gst::Buffer,
    pub pts: u64,
    pub dts: Option<u64>,
    pub duration: u64,
}

pub(super) struct Batch {
    pub frames: Vec<CodedFrame>,
    pub tracks: Vec<(Kind, gst::Caps)>,
}

#[derive(Default)]
struct Output {
    sinks: Vec<gst::Pad>,
    frames: Vec<CodedFrame>,
    bytes: usize,
    failed: bool,
}

fn kind(caps: &gst::CapsRef, format: Format) -> Option<Kind> {
    let structure = caps.structure(0)?;
    let kind = match structure.name().as_str() {
        "video/x-vp8" | "video/x-vp9" | "video/x-av1" => Kind::Video,
        "audio/x-opus" | "audio/x-vorbis" => Kind::Audio,
        "video/x-h264" | "video/x-h265" | "video/x-h266" if !format.webm => Kind::Video,
        "audio/mpeg" if !format.webm && structure.get::<i32>("mpegversion") == Ok(4) => Kind::Audio,
        _ => return None,
    };
    (!format.audio_only || kind == Kind::Audio).then_some(kind)
}

fn collect(
    pad: &gst::Pad,
    buffer: gst::Buffer,
    format: Format,
    output: &mut Output,
) -> Result<(), gst::FlowError> {
    let caps = pad.current_caps().ok_or(gst::FlowError::NotNegotiated)?;
    let kind = kind(&caps, format).ok_or(gst::FlowError::NotNegotiated)?;
    let Some(pts) = buffer.pts() else {
        if buffer.flags().contains(gst::BufferFlags::HEADER) {
            return Ok(());
        }
        return Err(gst::FlowError::Error);
    };
    if buffer.size() > MAX_APPEND - output.bytes || output.frames.len() >= MAX_FRAMES {
        return Err(gst::FlowError::Error);
    }
    let event = pad.sticky_event::<gst::event::Segment>(0);
    let seg = event
        .as_ref()
        .and_then(|e| e.segment().downcast_ref::<gst::ClockTime>());
    let map_time = |time: gst::ClockTime| {
        seg.and_then(|s| s.to_stream_time(time))
            .unwrap_or(time)
            .nseconds()
    };
    let duration = buffer
        .duration()
        .map(|v| v.nseconds())
        .filter(|n| *n > 0)
        .unwrap_or_else(|| {
            // WebM often omits block durations. Derive a video frame period from
            // its caps and use the usual Opus packet duration for audio.
            if kind == Kind::Video {
                if let Some(rate) = caps
                    .structure(0)
                    .and_then(|s| s.get::<gst::Fraction>("framerate").ok())
                    && rate.numer() > 0
                    && rate.denom() > 0
                {
                    return 1_000_000_000u64 * rate.denom() as u64 / rate.numer() as u64;
                }
                33_333_333
            } else {
                20_000_000
            }
        });
    output.bytes += buffer.size();
    output.frames.push(CodedFrame {
        kind,
        caps,
        pts: map_time(pts),
        dts: buffer.dts().map(map_time),
        duration,
        // A demuxed buffer may retain the backing store of a whole fragment.
        // Own just the compressed sample so eviction releases real memory.
        buffer: buffer.copy_deep().map_err(|_| gst::FlowError::Error)?,
    });
    Ok(())
}

pub(super) struct Parser {
    demux: gst::Element,
    input: gst::Pad,
    output: Arc<Mutex<Output>>,
    format: Format,
    pending: usize,
}

impl Parser {
    pub fn new(format: Format) -> Result<Self, Error> {
        let demux = gst::ElementFactory::make(if format.webm {
            "matroskademux"
        } else {
            "qtdemux"
        })
        .build()
        .map_err(|_| Error::NotSupported)?;
        let output = Arc::new(Mutex::new(Output::default()));
        let state = output.clone();
        demux.connect_pad_added(move |_, pad| {
            let mut output = state.lock().unwrap();
            if output.sinks.len() >= 2 {
                output.failed = true;
                return;
            }
            let weak = Arc::downgrade(&state);
            let sink = gst::Pad::builder(gst::PadDirection::Sink)
                .chain_function(move |pad, _, buffer| {
                    let state = weak.upgrade().ok_or(gst::FlowError::Flushing)?;
                    let mut output = state.lock().unwrap();
                    let result = collect(pad, buffer, format, &mut output);
                    if result.is_err() {
                        output.failed = true;
                    }
                    result.map(|_| gst::FlowSuccess::Ok)
                })
                .build();
            if sink.set_active(true).is_err() || pad.link(&sink).is_err() {
                output.failed = true;
            }
            output.sinks.push(sink);
        });
        let input = gst::Pad::builder(gst::PadDirection::Src).build();
        let sink = demux.static_pad("sink").ok_or(Error::Decode)?;
        let parser = Self {
            demux,
            input,
            output,
            format,
            pending: 0,
        };
        parser.input.set_active(true).map_err(|_| Error::Decode)?;
        parser.input.link(&sink).map_err(|_| Error::Decode)?;
        parser
            .demux
            .set_state(gst::State::Playing)
            .map_err(|_| Error::Decode)?;
        let caps = gst::Caps::builder(if format.webm {
            "video/webm"
        } else {
            "video/quicktime"
        })
        .build();
        let segment = gst::FormattedSegment::<gst::format::Bytes>::new();
        if !parser.input.push_event(gst::event::StreamStart::new("mse"))
            || !parser.input.push_event(gst::event::Caps::new(&caps))
            || !parser.input.push_event(gst::event::Segment::new(&segment))
        {
            return Err(Error::Decode);
        }
        Ok(parser)
    }

    pub fn append(&mut self, data: Vec<u8>) -> Result<Batch, Error> {
        if data.len() > MAX_APPEND - self.pending {
            return Err(Error::QuotaExceeded);
        }
        self.pending += data.len();
        self.input
            .push(gst::Buffer::from_mut_slice(data))
            .map_err(|_| Error::Decode)?;
        let mut output = self.output.lock().unwrap();
        if output.failed {
            return Err(Error::Decode);
        }
        let mut tracks = Vec::new();
        for sink in &output.sinks {
            if let Some(caps) = sink.current_caps() {
                let kind = kind(&caps, self.format).ok_or(Error::NotSupported)?;
                if tracks.iter().any(|(k, _)| *k == kind) {
                    return Err(Error::NotSupported);
                }
                tracks.push((kind, caps));
            }
        }
        // Demuxers may retain part of the last input for partial samples.
        // Bound consecutive inputs with no progress, including malformed data.
        if !output.frames.is_empty() {
            self.pending = 0;
        }
        output.bytes = 0;
        Ok(Batch {
            frames: std::mem::take(&mut output.frames),
            tracks,
        })
    }
}

impl Drop for Parser {
    fn drop(&mut self) {
        let _ = self.demux.set_state(gst::State::Null);
        let _ = self.input.set_active(false);
    }
}
