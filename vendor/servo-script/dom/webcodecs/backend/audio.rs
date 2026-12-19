/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! One complete audio access unit per chunk. No containers or URI handling.
use std::sync::Arc;

use super::{Failure, MAX_CHUNK, Storage, Timing};
use gst::prelude::*;
use gstreamer as gst;

pub(crate) const MAX_CHANNELS: u32 = 8;
pub(crate) const MAX_RATE: u32 = 192_000;

// ISO 14496-3 samplingFrequencyIndex. This subset uses the indexed rates
// and channelConfiguration directly, without a program_config_element.
const MPEG_RATES: &[u32] = &[
    96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025, 8_000,
];

fn aac_lc(rate: u32, channels: u32, description: &[u8]) -> bool {
    if !MPEG_RATES.contains(&rate) || !matches!(channels, 1..=6 | 8) {
        return false;
    }
    // Without an AudioSpecificConfig, the access unit carries an ADTS header.
    if description.is_empty() {
        return true;
    }
    let [first, second, ..] = description else {
        return false;
    };
    let bits = u16::from_be_bytes([*first, *second]);
    let index = usize::from((bits >> 7) & 15);
    let layout = u32::from((bits >> 3) & 15);
    bits >> 11 == 2
        && MPEG_RATES.get(index) == Some(&rate)
        && layout == if channels == 8 { 7 } else { channels }
        && bits & 3 == 0 // no core coder dependency or GA-specific extension
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Codec {
    Opus,
    Aac,
    Mp3,
}

pub(crate) struct AudioConfig {
    pub(super) parser: Option<&'static str>,
    pub(super) decoder: &'static str,
    codec: Codec,
    rate: u32,
    channels: u32,
    description: Vec<u8>,
}

pub(crate) struct AudioFrame {
    pub timestamp: i64,
    pub channels: u32,
    pub sample_rate: u32,
    pub frames: u32,
    pub data: Arc<Storage>,
}

impl AudioConfig {
    pub(crate) fn probe(codec: &str, rate: u32, channels: u32, description: &[u8]) -> Option<Self> {
        if !(8_000..=MAX_RATE).contains(&rate)
            || !(1..=MAX_CHANNELS).contains(&channels)
            || description.len() > 4096
        {
            return None;
        }
        let (codec, parser, decoders): (_, _, &[&str]) = match codec {
            // RFC 6716, raw Opus packets using mapping family 0.
            "opus"
                if channels <= 2
                    && matches!(rate, 8_000 | 12_000 | 16_000 | 24_000 | 48_000)
                    && (description.is_empty()
                        || description.len() == 19
                            && description.starts_with(b"OpusHead")
                            && description[8] == 1
                            && u32::from(description[9]) == channels
                            && description[18] == 0) =>
            {
                (Codec::Opus, None, &["opusdec"])
            }
            "mp4a.40.2" if aac_lc(rate, channels, description) => {
                (Codec::Aac, Some("aacparse"), &["avdec_aac", "faad"])
            }
            "mp3"
                if channels <= 2
                    && rate <= 48_000
                    && MPEG_RATES.contains(&rate)
                    && description.is_empty() =>
            {
                (
                    Codec::Mp3,
                    Some("mpegaudioparse"),
                    &["mpg123audiodec", "avdec_mp3"],
                )
            }
            _ => return None,
        };
        gst::init().ok()?;
        for name in [
            parser,
            Some("audioconvert"),
            Some("appsrc"),
            Some("appsink"),
        ]
        .into_iter()
        .flatten()
        {
            gst::ElementFactory::find(name)?;
        }
        let decoder = decoders
            .iter()
            .copied()
            .filter_map(|name| {
                let rank = gst::ElementFactory::find(name)?.rank();
                (rank > gst::Rank::NONE).then_some((name, rank))
            })
            .max_by_key(|(_, rank)| *rank)?
            .0;
        Some(Self {
            parser,
            decoder,
            codec,
            rate,
            channels,
            description: description.into(),
        })
    }

    pub(super) fn caps(&self) -> gst::Caps {
        let mut builder = match self.codec {
            Codec::Opus => {
                let mut b =
                    gst::Caps::builder("audio/x-opus").field("channel-mapping-family", 0i32);
                if !self.description.is_empty() {
                    let head = gst::Buffer::from_slice(self.description.clone());
                    b = b.field("streamheader", gst::Array::new([head]));
                }
                b
            }
            Codec::Aac => {
                let b = gst::Caps::builder("audio/mpeg").field("mpegversion", 4i32);
                if self.description.is_empty() {
                    b.field("stream-format", "adts")
                } else {
                    b.field("stream-format", "raw").field(
                        "codec_data",
                        gst::Buffer::from_slice(self.description.clone()),
                    )
                }
            }
            Codec::Mp3 => gst::Caps::builder("audio/mpeg")
                .field("mpegversion", 1i32)
                .field("layer", 3i32),
        };
        builder = builder
            .field("rate", self.rate as i32)
            .field("channels", self.channels as i32);
        builder.build()
    }
}

pub(super) fn raw_caps() -> gst::Caps {
    gst::Caps::builder("audio/x-raw")
        .field("format", "F32LE")
        .field("layout", "interleaved")
        .field(
            "channels",
            gst::IntRange::<i32>::new(1, MAX_CHANNELS as i32),
        )
        .field("rate", gst::IntRange::<i32>::new(1, MAX_RATE as i32))
        .build()
}

pub(super) fn copy_audio(sample: &gst::Sample, timing: Timing) -> Result<AudioFrame, Failure> {
    let caps = sample
        .caps()
        .and_then(|caps| caps.structure(0))
        .ok_or(Failure::Encoding)?;
    let field = |name: &str| {
        caps.get::<i32>(name)
            .ok()
            .and_then(|n| u32::try_from(n).ok())
            .ok_or(Failure::Encoding)
    };
    let (channels, rate) = (field("channels")?, field("rate")?);
    if !(1..=MAX_CHANNELS).contains(&channels)
        || !(1..=MAX_RATE).contains(&rate)
        || caps.get::<&str>("format").ok() != Some("F32LE")
        || caps.get::<&str>("layout").ok() != Some("interleaved")
    {
        return Err(Failure::Encoding);
    }
    let data = sample
        .buffer()
        .ok_or(Failure::Encoding)?
        .map_readable()
        .map_err(|_| Failure::Encoding)?;
    let stride = channels as usize * 4;
    if data.is_empty() || data.len() > MAX_CHUNK || !data.len().is_multiple_of(stride) {
        return Err(Failure::Encoding);
    }
    let mut storage = Storage::zeroed(data.len()).ok_or(Failure::Limit)?;
    storage.bytes_mut().copy_from_slice(&data);
    Ok(AudioFrame {
        timestamp: timing.timestamp,
        channels,
        sample_rate: rate,
        frames: (data.len() / stride) as u32,
        data: Arc::new(storage),
    })
}
