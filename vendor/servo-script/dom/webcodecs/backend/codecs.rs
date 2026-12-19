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

pub(crate) struct Config {
    pub(super) parser: Option<&'static str>,
    pub(super) decoder: &'static str,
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
            ["av01", "0", tier, "08"]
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
            Self::Vp8 => &["d3d11vp8dec", "vavp8dec", "vp8dec", "avdec_vp8"],
            Self::Vp9 => &["d3d11vp9dec", "vavp9dec", "vp9dec", "avdec_vp9"],
            Self::Av1 => &["d3d11av1dec", "vaav1dec", "dav1ddec", "av1dec", "avdec_av1"],
            Self::Avc => &["d3d11h264dec", "vah264dec", "avdec_h264", "openh264dec"],
            Self::Hevc => &["d3d11h265dec", "vah265dec", "avdec_h265"],
            Self::Vvc => &["avdec_h266"],
        }
    }
}

impl Config {
    pub(crate) fn probe(id: &str, description: &[u8], preference: Preference) -> Option<Self> {
        let codec = Codec::parse(id)?;
        if description.len() > MAX_DESCRIPTION {
            return None;
        }
        if !description.is_empty() && !valid_record(codec, description) {
            return None;
        }
        gst::init().ok()?;
        let parser = codec.parser();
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
        let mut best = None;
        let mut rank = gst::Rank::NONE;
        for &name in codec.factories() {
            let Some(factory) = gst::ElementFactory::find(name) else {
                continue;
            };
            let hw = factory.has_type(gst::ElementFactoryType::HARDWARE);
            if (preference == Preference::Software && hw)
                || (preference == Preference::Hardware && !hw)
                || factory.rank() <= rank
            {
                continue;
            }
            rank = factory.rank();
            best = Some(name);
        }
        Some(Self {
            parser,
            decoder: best?,
            codec,
            description: description.into(),
        })
    }

    pub(crate) fn key(&self) -> Key {
        let index = match self.codec {
            Codec::Avc => 4,
            Codec::Hevc => 21,
            _ => 0,
        };
        Key {
            codec: self.codec,
            length: self.description.get(index).map(|b| usize::from(b & 3) + 1),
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
                } else if self.codec == Codec::Avc {
                    "avc"
                } else {
                    "hvc1"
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
                Codec::Vvc if nal.len() >= 2 => (nal[1] >> 3, 15, 16, 7..=10),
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
        if header >> 3 == 1 {
            return len > 0;
        }
        data = tail;
    }
    false
}

// Check each length before the decoder sees an avcC or hvcC configuration.
// Require at least one sequence and picture parameter set for this subset.
fn valid_record(codec: Codec, record: &[u8]) -> bool {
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
