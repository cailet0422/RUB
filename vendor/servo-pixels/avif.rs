/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Static AVIF only. Bound container parsing separately from the AV1 decoder:
// a small ispe box must not exempt the coded AV1 frame from the pixel budget.
use dav1d::PlanarImageComponent::{U, V, Y};
use dav1d::pixel::{MatrixCoefficients, YUVRange};
use dav1d::{Decoder, Picture, PixelLayout, Settings};
use yuv::{YuvGrayImage, YuvPlanarImage, YuvRange, YuvStandardMatrix as Matrix};
use zenavif_parse::{
    ColorInformation, DecodeConfig, ExtentSource, ItemLocation, SparseAvifMeta, Unstoppable,
    parse_box_header,
};

const MAX_ENCODED: usize = 32 * 1024 * 1024;
const MAX_PIXELS: u32 = 16_777_216;

pub(super) struct Still {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub alpha: bool,
    pub premultiplied: bool,
    pub rotation: u16,
    pub mirror: Option<u8>,
}

pub(super) fn matches(data: &[u8]) -> bool {
    data.get(4..12) == Some(b"ftypavif")
}

fn picture(data: &[u8]) -> Option<Picture> {
    if data.is_empty() || data.len() > MAX_ENCODED {
        return None;
    }
    let mut settings = Settings::new();
    settings.set_n_threads(1);
    settings.set_max_frame_delay(1);
    settings.set_all_layers(false);
    settings.set_frame_size_limit(MAX_PIXELS);
    let mut decoder = Decoder::with_settings(&settings).ok()?;
    // One complete image item with a single-frame decoder. No retry on EAGAIN:
    // no further input is coming, even for a malformed or truncated item.
    decoder.send_data(data.to_vec(), None, None, None).ok()?;
    let picture = decoder.get_picture().ok()?;
    let pixels = picture.width().checked_mul(picture.height())?;
    (pixels > 0 && pixels <= MAX_PIXELS).then_some(picture)
}

// The container's nclx overrides AV1 sequence metadata. Use BT.601 for
// unspecified YCbCr, as recommended for still images in MIAF.
fn color(pic: &Picture, info: Option<&ColorInformation>) -> Option<(YuvRange, Option<Matrix>)> {
    let (full, coefficients) = match info {
        Some(ColorInformation::Nclx {
            full_range,
            matrix_coefficients,
            ..
        }) => (*full_range, *matrix_coefficients),
        _ => {
            let coefficients = match pic.matrix_coefficients() {
                MatrixCoefficients::Identity => 0,
                MatrixCoefficients::BT709 => 1,
                MatrixCoefficients::Unspecified | MatrixCoefficients::BT470BG => 6,
                MatrixCoefficients::BT470M => 4,
                MatrixCoefficients::ST240M => 7,
                MatrixCoefficients::BT2020NonConstantLuminance => 9,
                _ => return None,
            };
            (matches!(pic.color_range(), YUVRange::Full), coefficients)
        }
    };
    let matrix = match coefficients {
        0 => None,
        1 => Some(Matrix::Bt709),
        2 | 5 | 6 => Some(Matrix::Bt601),
        4 => Some(Matrix::Fcc),
        7 => Some(Matrix::Smpte240),
        9 => Some(Matrix::Bt2020),
        _ => return None,
    };
    Some((
        if full {
            YuvRange::Full
        } else {
            YuvRange::Limited
        },
        matrix,
    ))
}

fn convert(pic: &Picture, rgba: &mut [u8], info: Option<&ColorInformation>) -> Option<()> {
    use PixelLayout::{I400, I420, I422, I444};
    let (width, height) = (pic.width(), pic.height());
    let bits = pic.bits_per_component()?.0;
    let (range, matrix) = color(pic, info)?;
    let y = pic.plane(Y);
    if pic.pixel_layout() == I400 {
        if bits != 8 {
            return None;
        }
        let gray = YuvGrayImage {
            y_plane: &y,
            y_stride: pic.stride(Y),
            width,
            height,
        };
        return yuv::yuv400_to_rgba(&gray, rgba, width * 4, range, Matrix::Bt601).ok();
    }
    let (u, v) = (pic.plane(U), pic.plane(V));
    let stride = width * 4;
    if bits == 8 {
        let planes = YuvPlanarImage {
            y_plane: &y,
            y_stride: pic.stride(Y),
            u_plane: &u,
            u_stride: pic.stride(U),
            v_plane: &v,
            v_stride: pic.stride(V),
            width,
            height,
        };
        let convert = match pic.pixel_layout() {
            I420 => yuv::yuv420_to_rgba,
            I422 => yuv::yuv422_to_rgba,
            I444 if matrix.is_none() => return yuv::gbr_to_rgba(&planes, rgba, stride, range).ok(),
            I444 => yuv::yuv444_to_rgba,
            _ => return None,
        };
        return convert(&planes, rgba, stride, range, matrix?).ok();
    }
    let convert = match (pic.pixel_layout(), bits) {
        (I420, 10) => yuv::i010_to_rgba,
        (I422, 10) => yuv::i210_to_rgba,
        (I444, 10) => yuv::i410_to_rgba,
        (I420, 12) => yuv::i012_to_rgba,
        (I422, 12) => yuv::i212_to_rgba,
        (I444, 12) => yuv::i412_to_rgba,
        _ => return None,
    };
    // dav1d's high-depth planes are native-endian u16 with byte strides.
    let planes = YuvPlanarImage {
        y_plane: bytemuck::try_cast_slice(&y).ok()?,
        y_stride: pic.stride(Y) / 2,
        u_plane: bytemuck::try_cast_slice(&u).ok()?,
        u_stride: pic.stride(U) / 2,
        v_plane: bytemuck::try_cast_slice(&v).ok()?,
        v_stride: pic.stride(V) / 2,
        width,
        height,
    };
    convert(&planes, rgba, stride, range, matrix?).ok()
}

// Use the sparse index so the parser never concatenates an untrusted list of
// overlapping extents. Accept just one contiguous mdat extent per AV1 item.
fn item<'a>(
    data: &'a [u8],
    mdat: &std::ops::Range<u64>,
    location: &ItemLocation,
) -> Option<&'a [u8]> {
    let (start, end) = match location.extents() {
        [ExtentSource::FileRange { offset, len }] => (*offset, offset.checked_add(*len)?),
        [ExtentSource::FileRangeToEnd { offset }] => (*offset, mdat.end),
        _ => return None,
    };
    if start < mdat.start || end > mdat.end || start >= end {
        return None;
    }
    data.get(start as usize..end as usize)
}

fn container(data: &[u8]) -> Option<(SparseAvifMeta, std::ops::Range<u64>)> {
    let mut ftyp = None;
    let mut meta = None;
    let mut mdat = None;
    let mut offset = 0;
    let mut boxes = 0;
    let length = data.len() as u64;
    while offset < length {
        boxes += 1;
        if boxes > 64 {
            return None;
        }
        let header = parse_box_header(&data[offset as usize..], offset, Some(length)).ok()?;
        let start = header.checked_payload_offset()?;
        let end = header.end_offset()?;
        if start > end || end > length {
            return None;
        }
        let payload = &data[start as usize..end as usize];
        let kind = header.fourcc();
        if kind == b"ftyp" {
            if offset != 0 || payload.len() > 4096 {
                return None;
            }
            ftyp = Some(payload);
        } else if kind == b"meta" {
            if meta.is_some() || payload.len() > 1024 * 1024 {
                return None;
            }
            meta = Some((start, payload));
        } else if kind == b"mdat" {
            if mdat.is_some() {
                return None;
            }
            mdat = Some(start..end);
        } else if kind == b"moov" {
            return None;
        }
        offset = end;
    }
    let (start, payload) = meta?;
    let config = DecodeConfig::default()
        .with_peak_memory_limit(64 * 1024 * 1024)
        .with_total_megapixels_limit(17)
        .with_max_grid_tiles(0)
        .with_max_animation_frames(0);
    let index = SparseAvifMeta::parse(ftyp?, payload, start, &config, &Unstoppable).ok()?;
    Some((index, mdat?))
}

pub(super) fn decode(data: &[u8]) -> Option<Still> {
    if data.len() > MAX_ENCODED || !matches(data) {
        return None;
    }
    let (parser, mdat) = container(data)?;
    if parser.is_overlay()
        || parser.is_grid()
        || parser.clean_aperture().is_some()
        || parser
            .pixel_aspect_ratio()
            .is_some_and(|p| p.h_spacing != p.v_spacing)
    {
        return None;
    }
    let extents = parser.spatial_extents()?;
    let (width, height) = (extents.width, extents.height);
    let pixels = width.checked_mul(height)?;
    if pixels == 0 || pixels > MAX_PIXELS {
        return None;
    }
    let primary = picture(item(data, &mdat, parser.primary_extents())?)?;
    if (primary.width(), primary.height()) != (width, height) {
        return None;
    }
    let mut rgba = Vec::new();
    let size = pixels as usize * 4;
    rgba.try_reserve_exact(size).ok()?;
    rgba.resize(size, 0);
    convert(&primary, &mut rgba, parser.nclx_color_info())?;
    drop(primary);
    let alpha = parser.alpha_extents();
    let has_alpha = alpha.is_some();
    if let Some(location) = alpha {
        let pic = picture(item(data, &mdat, location)?)?;
        if (pic.width(), pic.height()) != (width, height)
            || pic.pixel_layout() != PixelLayout::I400
            || pic.bits_per_component()?.0 != 8
        {
            return None;
        }
        let y = pic.plane(Y);
        for (row, dst) in y
            .chunks_exact(pic.stride(Y) as usize)
            .zip(rgba.chunks_exact_mut(width as usize * 4))
        {
            for (&alpha, pixel) in row.iter().zip(dst.chunks_exact_mut(4)) {
                pixel[3] = alpha;
            }
        }
    }
    Some(Still {
        width,
        height,
        rgba,
        alpha: has_alpha,
        premultiplied: parser.premultiplied_alpha(),
        rotation: parser.rotation().map_or(0, |r| r.angle),
        mirror: parser.mirror().map(|m| m.axis),
    })
}
