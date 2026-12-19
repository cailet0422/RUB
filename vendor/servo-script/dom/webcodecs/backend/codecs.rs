/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! RFC 6381 codec identifiers and explicit access-unit caps. Keep raw URLs,
//! container demuxers, source discovery and launch-string parsing out of this API.
use gst::prelude::*;
use gstreamer as gst;

use super::MAX_DIMENSION;

pub(crate) const MAX_DESCRIPTION: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Preference {
    Auto,
    Software,
    Hardware,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Codec {
    Vp8,
    Vp9,
    Av1,
    Avc,
    Hevc,
    Vvc,
}

#[derive(Clone)]
pub(crate) struct Config {
    pub(super) parser: Option<&'static str>,
    pub(super) decoder: &'static str,
    backup: Option<&'static str>,
    packet_format: &'static str,
    codec: Codec,
    description: Vec<u8>,
}

#[derive(Clone, Copy)]
pub(crate) struct Key {
    codec: Codec,
    length: Option<usize>,
}

fn decimal(s: &str, length: usize) -> bool {
    s.len() == length && s.bytes().all(|x| x.is_ascii_digit())
}

impl Codec {
    fn parse(id: &str) -> Option<Self> {
        use Codec::*;
        if id.len() > 100 || !id.is_ascii() {
            return None;
        }
        let parts = id.split('.').collect::<Vec<_>>();
        match parts.as_slice() {
            ["vp8"] => Some(Vp8),
            ["vp09", "00", level, "08"]
                if matches!(
                    *level,
                    "10" | "11"
                        | "20"
                        | "21"
                        | "30"
                        | "31"
                        | "40"
                        | "41"
                        | "50"
                        | "51"
                        | "52"
                        | "60"
                        | "61"
                        | "62"
                ) =>
            {
                Some(Vp9)
            }
            ["av01", "0", tier, "08" | "10"]
                if tier.len() == 3
                    && matches!(tier.as_bytes()[2], b'M' | b'H')
                    && decimal(&tier[..2], 2)
                    && &tier[..2] <= "23" =>
            {
                Some(Av1)
            }
            ["avc1" | "avc3", hex]
                if hex.len() == 6
                    && hex.bytes().all(|c| c.is_ascii_hexdigit())
                    && matches!(
                        &hex[..2].to_ascii_lowercase()[..],
                        "42" | "4d" | "58" | "64"
                    )
                    && matches!(u8::from_str_radix(&hex[4..], 16), Ok(9..=62)) =>
            {
                Some(Avc)
            }
            ["hev1" | "hvc1", "1" | "2", compatibility, level, rest @ ..]
                if (1..=8).contains(&compatibility.len())
                    && compatibility.bytes().all(|x| x.is_ascii_hexdigit())
                    && level.len() >= 2
                    && matches!(level.as_bytes()[0], b'L' | b'H')
                    && matches!(level[1..].parse::<u8>(), Ok(30..=186))
                    && rest.len() <= 6
                    && rest
                        .iter()
                        .all(|r| r.len() == 2 && r.bytes().all(|x| x.is_ascii_hexdigit())) =>
            {
                Some(Hevc)
            }
            ["vvc1" | "vvi1"] => Some(Vvc),
            ["vvc1" | "vvi1", "1", level]
                if level.len() >= 2
                    && matches!(level.as_bytes()[0], b'L' | b'H')
                    && matches!(level[1..].parse::<u8>(), Ok(16..=255)) =>
            {
                Some(Vvc)
            }
            _ => None,
        }
    }

    fn parser(self) -> Option<&'static str> {
        match self {
            Self::Vp8 => None,
            Self::Vp9 => Some("vp9parse"),
            Self::Av1 => Some("av1parse"),
            Self::Avc => Some("h264parse"),
            Self::Hevc => Some("h265parse"),
            Self::Vvc => Some("h266parse"),
        }
    }

    fn factories(self) -> &'static [&'static str] {
        match self {
            Self::Vp8 => &[
                "d3d12vp8dec",
                "d3d11vp8dec",
                "nvvp8dec",
                "vavp8dec",
                "vp8dec",
                "avdec_vp8",
            ],
            Self::Vp9 => &[
                "d3d12vp9dec",
                "d3d11vp9dec",
                "nvvp9dec",
                "vavp9dec",
                "vp9dec",
                "avdec_vp9",
            ],
            Self::Av1 => &[
                "d3d12av1dec",
                "d3d11av1dec",
                "nvav1dec",
                "vaav1dec",
                "dav1ddec",
                "av1dec",
                "avdec_av1",
            ],
            Self::Avc => &[
                "d3d12h264dec",
                "d3d11h264dec",
                "nvh264dec",
                "vah264dec",
                "avdec_h264",
                "openh264dec",
            ],
            Self::Hevc => &[
                "d3d12h265dec",
                "d3d11h265dec",
                "nvh265dec",
                "vah265dec",
                "avdec_h265",
            ],
            Self::Vvc => &["vvdec", "avdec_h266"],
        }
    }
}

impl Config {
    pub(crate) fn probe(id: &str, description: &[u8], preference: Preference) -> Option<Self> {
        let codec = Codec::parse(id)?;
        if description.len() > MAX_DESCRIPTION {
            return None;
        }
        // AV1 WebCodecs registration §3 ignores description. An av1C record
        // may accompany demuxed data but the key chunk must carry its own
        // sequence header. Do not treat it as a length-prefixed NAL record.
        let description = match codec {
            Codec::Av1 => &[][..],
            // Some demuxers return the FullBox body with its version and
            // flags. Only version zero with reserved flags clear is defined.
            Codec::Vvc if description.starts_with(&[0; 4]) && description.len() > 4 => {
                &description[4..]
            }
            _ => description,
        };
        if !description.is_empty() && !valid_record(codec, description) {
            return None;
        }
        gst::init().ok()?;
        let parser = codec.parser();
        let packet_format = match id.split('.').next()? {
            "vvc1" => "vvc1",
            "vvi1" => "vvi1",
            "hev1" => "hev1",
            "hvc1" => "hvc1",
            "avc3" => "avc3",
            "avc1" => "avc",
            _ => "byte-stream",
        };
        let hevc_main10 = codec == Codec::Hevc
            && (id.split('.').nth(1) == Some("2")
                || description.get(1).is_some_and(|profile| profile & 31 == 2)
                || description.get(17).is_some_and(|depth| depth & 7 == 2));
        let ten_bit = hevc_main10 || (codec == Codec::Av1 && id.ends_with(".10"));
        for required in [
            Some("appsrc"),
            Some("appsink"),
            Some("videoconvert"),
            parser,
        ]
        .into_iter()
        .flatten()
        {
            gst::ElementFactory::find(required)?;
        }
        // The destination is a CPU-readable RGBA sample. A decoder exposing
        // only GPU-specific surfaces cannot link to this conversion chain.
        let raw = if ten_bit {
            gst::Caps::builder("video/x-raw")
                .field(
                    "format",
                    gst::List::new(["P010_10LE", "P010_10BE", "I420_10LE", "P016_LE"]),
                )
                .build()
        } else {
            gst::Caps::new_empty_simple("video/x-raw")
        };
        let main10 = hevc_main10.then(|| {
            gst::Caps::builder("video/x-h265")
                .field("profile", "main-10")
                .build()
        });
        let mut best = None;
        let mut software = None;
        let mut software_rank = gst::Rank::NONE;
        let mut rank = gst::Rank::NONE;
        for &name in codec.factories() {
            let Some(factory) = gst::ElementFactory::find(name) else {
                continue;
            };
            let hw = factory.has_type(gst::ElementFactoryType::HARDWARE);
            if (preference == Preference::Software && hw)
                || (preference == Preference::Hardware && !hw)
                || factory.rank() == gst::Rank::NONE
                || (hw && !factory.can_src_any_caps(&raw))
                || main10
                    .as_ref()
                    .is_some_and(|caps| !factory.can_sink_any_caps(caps))
            {
                continue;
            }
            if !hw && factory.rank() > software_rank {
                software_rank = factory.rank();
                software = Some(name);
            }
            if factory.rank() > rank {
                rank = factory.rank();
                best = Some(name);
            }
        }
        Some(Self {
            parser,
            decoder: best?,
            packet_format,
            backup: software.filter(|&name| Some(name) != best),
            codec,
            description: description.into(),
        })
    }

    pub(super) fn fallback(&self) -> Option<Self> {
        Some(Self {
            decoder: self.backup?,
            backup: None,
            ..self.clone()
        })
    }

    pub(crate) fn key(&self) -> Key {
        let field = match self.codec {
            Codec::Avc => self.description.get(4).copied(),
            Codec::Hevc => self.description.get(21).copied(),
            Codec::Vvc => self.description.first().map(|b| b >> 1),
            _ => None,
        };
        Key {
            codec: self.codec,
            length: field.map(|b| usize::from(b & 3) + 1),
        }
    }

    pub(super) fn caps(&self) -> gst::Caps {
        let name = match self.codec {
            Codec::Vp8 => "video/x-vp8",
            Codec::Vp9 => "video/x-vp9",
            Codec::Av1 => "video/x-av1",
            Codec::Avc => "video/x-h264",
            Codec::Hevc => "video/x-h265",
            Codec::Vvc => "video/x-h266",
        };
        let mut caps = gst::Caps::builder(name);
        match self.codec {
            Codec::Av1 => {
                caps = caps
                    .field("stream-format", "obu-stream")
                    .field("alignment", "tu")
            }
            Codec::Vp8 | Codec::Vp9 => (),
            _ => {
                let format = if self.description.is_empty() {
                    "byte-stream"
                } else {
                    self.packet_format
                };
                caps = caps.field("alignment", "au").field("stream-format", format);
                if !self.description.is_empty() {
                    caps = caps.field(
                        "codec_data",
                        gst::Buffer::from_slice(self.description.clone()),
                    );
                }
            }
        }
        caps.build()
    }
}

impl Key {
    /// Reject mislabeled delta frames before entering the decoder.
    pub(crate) fn accepts(self, bytes: &[u8]) -> bool {
        match self.codec {
            Codec::Vp8 => {
                if bytes.len() < 10 || bytes[0] & 1 != 0 || bytes[3..6] != [0x9d, 1, 0x2a] {
                    return false;
                }
                let w = u16::from_le_bytes([bytes[6], bytes[7]]) & 0x3fff;
                let h = u16::from_le_bytes([bytes[8], bytes[9]]) & 0x3fff;
                super::valid_size(u32::from(w), u32::from(h))
            }
            Codec::Vp9 => {
                if bytes.len() < 9 || bytes[0] & 0xfc != 0x80 || bytes[1..4] != [0x49, 0x83, 0x42] {
                    return false;
                }
                let size = u32::from_be_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
                let width = ((size >> 12) & 0xffff) + 1;
                let height = ((size & 0xfff) << 4 | u32::from(bytes[8] >> 4)) + 1;
                width <= MAX_DIMENSION && super::valid_size(width, height)
            }
            Codec::Av1 => av1_sequence(bytes),
            _ => self.nal_key(bytes),
        }
    }

    fn nal_key(self, mut bytes: &[u8]) -> bool {
        let mut have_sps = self.length.is_some();
        let mut have_pps = self.length.is_some();
        for _ in 0..256 {
            let nal = if let Some(count) = self.length {
                let Some((len, rest)) = bytes.split_at_checked(count) else {
                    return false;
                };
                let len = len.iter().fold(0usize, |n, &b| (n << 8) | usize::from(b));
                let Some((n, rest)) = rest.split_at_checked(len) else {
                    return false;
                };
                bytes = rest;
                n
            } else {
                let Some(start) = bytes.windows(3).position(|s| s == [0, 0, 1]) else {
                    return false;
                };
                bytes = &bytes[start + 3..];
                bytes
            };
            let Some(&first) = nal.first() else {
                return false;
            };
            if first & 0x80 != 0 {
                return false;
            }
            let (kind, sps, pps, irap) = match self.codec {
                Codec::Avc => (first & 31, 7, 8, 5..=5),
                Codec::Hevc => ((first >> 1) & 63, 33, 34, 16..=21),
                Codec::Vvc if nal.len() >= 3 && first & 0x40 == 0 && nal[1] & 7 != 0 => {
                    (nal[1] >> 3, 15, 16, 7..=10)
                }
                _ => return false,
            };
            have_sps |= kind == sps;
            have_pps |= kind == pps;
            if irap.contains(&kind) {
                return have_sps && have_pps;
            }
        }
        false
    }
}

fn av1_sequence(mut data: &[u8]) -> bool {
    let mut reduced_header = None;
    for _ in 0..256 {
        let Some((&header, mut rest)) = data.split_first() else {
            return false;
        };
        if header & 0x83 != 2 {
            return false;
        }
        if header & 4 != 0 {
            let Some(slice) = rest.get(1..) else {
                return false;
            };
            rest = slice;
        }
        let mut len = 0usize;
        for i in 0..4 {
            let Some((&b, tail)) = rest.split_first() else {
                return false;
            };
            rest = tail;
            len |= usize::from(b & 127) << (7 * i);
            if b & 128 == 0 {
                break;
            }
            if i == 3 {
                return false;
            }
        }
        let Some(tail) = rest.get(len..) else {
            return false;
        };
        match header >> 3 {
            1 if len > 0 => reduced_header = Some(rest[0] & 0x08 != 0),
            // OBU_FRAME_HEADER or OBU_FRAME. A regular key frame begins
            // with show_existing_frame=0, frame_type=0 and show_frame=1.
            3 | 6 => {
                return len > 0
                    && reduced_header.is_some_and(|reduced| reduced || rest[0] >> 4 == 1);
            }
            _ => (),
        }
        data = tail;
    }
    false
}

// Check each length before the decoder sees an avcC or hvcC configuration.
// Require at least one sequence and picture parameter set for this subset.
fn valid_record(codec: Codec, record: &[u8]) -> bool {
    if codec == Codec::Vvc {
        return vvc_record(record).is_some();
    }
    if record.first() != Some(&1) {
        return false;
    }
    fn next_nal<'a>(bytes: &mut &'a [u8]) -> Option<&'a [u8]> {
        let (n, tail) = bytes.split_at_checked(2)?;
        let len = usize::from(u16::from_be_bytes([n[0], n[1]]));
        let (nal, tail) = tail.split_at_checked(len)?;
        *bytes = tail;
        (!nal.is_empty()).then_some(nal)
    }
    match codec {
        Codec::Avc if record.len() >= 7 && record[4] & 3 != 2 => {
            let mut bytes = &record[6..];
            let sps = record[5] & 31;
            if sps == 0 {
                return false;
            }
            for _ in 0..sps {
                if !next_nal(&mut bytes).is_some_and(|nal| nal.len() >= 4 && nal[0] & 31 == 7) {
                    return false;
                }
            }
            let Some((&pps, mut bytes)) = bytes.split_first() else {
                return false;
            };
            pps > 0
                && (0..pps).all(|_| {
                    next_nal(&mut bytes).is_some_and(|nal| nal.len() >= 2 && nal[0] & 31 == 8)
                })
        }
        Codec::Hevc if record.len() >= 23 && record[21] & 3 != 2 => {
            let mut bytes = &record[23..];
            let (mut sps, mut pps) = (false, false);
            for _ in 0..record[22] {
                let Some((h, tail)) = bytes.split_at_checked(3) else {
                    return false;
                };
                bytes = tail;
                let kind = h[0] & 63;
                let n = u16::from_be_bytes([h[1], h[2]]);
                for _ in 0..n {
                    if !next_nal(&mut bytes)
                        .is_some_and(|nal| nal.len() >= 3 && (nal[0] >> 1) & 63 == kind)
                    {
                        return false;
                    }
                    sps |= kind == 33;
                    pps |= kind == 34;
                }
            }
            sps && pps && bytes.is_empty()
        }
        _ => false,
    }
}

// ISO/IEC 14496-15 VvcDecoderConfigurationRecord. Callers supply the record,
// without the vvcC FullBox header. Require complete SPS/PPS data for the
// supported subset. The native h266parse element consumes the validated record.
fn vvc_record(bytes: &[u8]) -> Option<()> {
    fn take<'a>(bytes: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
        let (data, rest) = bytes.split_at_checked(n)?;
        *bytes = rest;
        Some(data)
    }
    fn word(bytes: &mut &[u8]) -> Option<u16> {
        Some(u16::from_be_bytes(take(bytes, 2)?.try_into().ok()?))
    }
    let (&header, mut bytes) = bytes.split_first()?;
    if header & 0xf8 != 0xf8 || (header >> 1) & 3 == 2 {
        return None;
    }
    if header & 1 != 0 {
        let ptl = take(&mut bytes, 6)?;
        let layers = (ptl[1] >> 4) & 7;
        let constraints = ptl[3] & 63;
        if layers == 0
            || ptl[1] & 3 != 1
            || ptl[2] & 31 != 31
            || ptl[2] >> 5 > 2
            || constraints == 0
            || ptl[3] >> 6 != 0
            || ptl[4] >> 1 != 1
        {
            return None;
        }
        take(&mut bytes, usize::from(constraints))?;
        if layers > 1 {
            let flags = take(&mut bytes, 1)?[0];
            if flags & ((1 << (9 - layers)) - 1) != 0 {
                return None;
            }
            take(&mut bytes, flags.count_ones() as usize)?;
        }
        let profiles = take(&mut bytes, 1)?[0];
        take(&mut bytes, usize::from(profiles) * 4)?;
        let (width, height) = (word(&mut bytes)?, word(&mut bytes)?);
        if !super::valid_size(u32::from(width), u32::from(height)) {
            return None;
        }
        take(&mut bytes, 2)?; // average frame rate
    }

    let arrays = take(&mut bytes, 1)?[0];
    let (mut sps, mut pps) = (false, false);
    for _ in 0..arrays {
        let entry = take(&mut bytes, 1)?[0];
        let kind = entry & 31;
        if entry & 0x60 != 0 || !matches!(kind, 12..=17 | 23 | 24) {
            return None;
        }
        // OPI and DCI consist of one NAL unit without a count field.
        let count = if matches!(kind, 12 | 13) {
            1
        } else {
            word(&mut bytes)?
        };
        if count == 0 || count > 256 {
            return None;
        }
        for _ in 0..count {
            let length = word(&mut bytes)?;
            let unit = take(&mut bytes, usize::from(length))?;
            if unit.len() < 3 || unit[0] & 0xc0 != 0 || unit[1] & 7 == 0 || unit[1] >> 3 != kind {
                return None;
            }
            sps |= kind == 15;
            pps |= kind == 16;
        }
    }
    (sps && pps && bytes.is_empty()).then_some(())
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, mpsc};

    use super::super::{Chunk, Notify, Pipeline, Reply, Settings, Storage, Timing};
    use super::*;

    #[test]
    fn validate_packet_records_and_key_headers() {
        // Structure-only SPS/PPS examples without a profile-tier-level record.
        let record = [
            0xfe, 2, 0x8f, 0, 1, 0, 3, 0, 0x79, 0x80, 0x90, 0, 1, 0, 3, 0, 0x81, 0x80,
        ];
        assert!(valid_record(Codec::Vvc, &record));
        for n in 0..record.len() {
            assert!(!valid_record(Codec::Vvc, &record[..n]));
        }
        for (index, value) in [(0, 0xfc), (1, 3), (2, 0xaf), (6, 9), (8, 0x78), (10, 0x8f)] {
            let mut invalid = record;
            invalid[index] = value;
            assert!(!valid_record(Codec::Vvc, &invalid));
        }
        assert!(av1_sequence(&[0x0a, 1, 0, 0x32, 1, 0x10]));
        assert!(!av1_sequence(&[0x32, 1, 0x10]));
        assert!(!av1_sequence(&[0x0a, 1, 0, 0x32, 1, 0x80]));
        assert!(!av1_sequence(&[0x0a, 1, 0]));
    }

    #[test]
    #[ignore = "requires GStreamer VP8, app, coreelements and videoconvert"]
    fn startup_failure_replays_once() {
        // One synthetic solid red, 64x48 VP8 key frame.
        let frame: &[u8] = &[
            0x90, 0x03, 0x00, 0x9d, 0x01, 0x2a, 0x40, 0x00, 0x30, 0x00, 0x00, 0x47, 0x08, 0x85,
            0x85, 0x88, 0x85, 0x84, 0x88, 0x02, 0x02, 0x02, 0x75, 0xaa, 0x03, 0xf8, 0x03, 0xfa,
            0x02, 0x07, 0x3b, 0x79, 0xe2, 0xcf, 0x33, 0x1e, 0x5e, 0x00, 0xfe, 0xfd, 0x6e, 0xf3,
            0xff, 0xe3, 0x99, 0x37, 0x30, 0xc4, 0xff, 0x8e, 0x6d, 0xff, 0xf1, 0x61, 0x3c, 0x0e,
            0x28, 0xc8, 0xff, 0xf1, 0x51, 0x00,
        ];
        // Missing factory fails synchronously. Identity links, then fails
        // asynchronously when it tries to send VP8 to videoconvert.
        for broken in ["missing-rub-decoder", "identity"] {
            let mut config = Config::probe("vp8", &[], Preference::Software).unwrap();
            assert!(config.fallback().is_none());
            let software = config.decoder;
            config.backup = Some(software);
            config.decoder = broken;
            let mut pipeline = Pipeline::open(&Settings::Video(config)).unwrap();
            assert_eq!(pipeline.retry.is_some(), broken == "identity");
            let (tx, rx) = mpsc::channel();
            let notify: Notify = Box::new(move |msg| tx.send(msg).unwrap());
            let mut data = Storage::zeroed(frame.len()).unwrap();
            data.bytes_mut().copy_from_slice(frame);
            let chunk = Chunk {
                key: true,
                timing: Timing {
                    timestamp: -42,
                    duration: Some(1234),
                },
                data: Arc::new(data),
            };
            let cancelled = AtomicBool::new(false);
            pipeline.push(chunk, &notify, &cancelled).unwrap();
            pipeline.finish(&notify, &cancelled).unwrap();
            assert_eq!(pipeline.decoder, software);
            assert!(pipeline.retry.is_none());
            let Reply::Frame(output) = rx.try_recv().unwrap() else {
                panic!("expected a decoded frame")
            };
            assert_eq!(
                (output.width, output.height, output.timing.timestamp),
                (64, 48, -42)
            );
            assert!(rx.try_recv().is_err());
        }
    }
}
