/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Direct, single-output conversion for 8- and 10-bit 4:2:0 video.
//! GStreamer negotiates BGRA for other inputs. A device-private texture
//! must never be treated as addressable plane data.
use byte_slice_cast::{AsSliceOf, FromByteSlice};
use gstreamer_video::prelude::*;
use gstreamer_video::{
    VideoColorMatrix, VideoColorRange, VideoConverter, VideoFormat, VideoFrame, VideoInfo,
};
use yuv::{YuvBiPlanarImage, YuvConversionMode, YuvPlanarImage, YuvRange, YuvStandardMatrix};

type Input = VideoFrame<gstreamer_video::video_frame::Readable>;

fn plane<T: FromByteSlice>(
    frame: &Input,
    index: u32,
    columns: u32,
    rows: u32,
) -> Option<(&[T], u32)> {
    let bytes = u32::try_from(*frame.plane_stride().get(index as usize)?).ok()?;
    let unit = size_of::<T>() as u32;
    if unit == 0 || bytes % unit != 0 || bytes / unit < columns {
        return None;
    }
    // VideoMeta is authoritative for aligned decoder output. Reject truncated
    // and unaligned planes before passing any data to the SIMD implementation.
    let elements = (bytes / unit).checked_mul(rows)? as usize;
    let data = frame.plane_data(index).ok()?.as_slice_of::<T>().ok()?;
    Some((data.get(..elements)?, bytes / unit))
}

fn planar<T: FromByteSlice + Copy + std::fmt::Debug>(
    frame: &Input,
) -> Option<YuvPlanarImage<'_, T>> {
    let (width, height) = (frame.width(), frame.height());
    let (cw, ch) = (width.div_ceil(2), height.div_ceil(2));
    let (y_plane, y_stride) = plane(frame, 0, width, height)?;
    let (u_plane, u_stride) = plane(frame, 1, cw, ch)?;
    let (v_plane, v_stride) = plane(frame, 2, cw, ch)?;
    Some(YuvPlanarImage {
        y_plane,
        y_stride,
        u_plane,
        u_stride,
        v_plane,
        v_stride,
        width,
        height,
    })
}

fn semiplanar<T: FromByteSlice + Copy + std::fmt::Debug>(
    frame: &Input,
) -> Option<YuvBiPlanarImage<'_, T>> {
    let (width, height) = (frame.width(), frame.height());
    let (y_plane, y_stride) = plane(frame, 0, width, height)?;
    let (uv_plane, uv_stride) = plane(
        frame,
        1,
        width.div_ceil(2).checked_mul(2)?,
        height.div_ceil(2),
    )?;
    Some(YuvBiPlanarImage {
        y_plane,
        y_stride,
        uv_plane,
        uv_stride,
        width,
        height,
    })
}

fn direct(frame: &Input, recycled: Option<Vec<u8>>) -> Option<Vec<u8>> {
    let info = frame.info();
    if cfg!(target_endian = "big") || info.is_interlaced() {
        return None;
    }
    let color = info.colorimetry();
    let matrix = match color.matrix() {
        VideoColorMatrix::Bt601 => YuvStandardMatrix::Bt601,
        VideoColorMatrix::Bt709 => YuvStandardMatrix::Bt709,
        VideoColorMatrix::Bt2020 => YuvStandardMatrix::Bt2020,
        VideoColorMatrix::Smpte240m => YuvStandardMatrix::Smpte240,
        VideoColorMatrix::Fcc => YuvStandardMatrix::Fcc,
        _ => return None,
    };
    let range = match color.range() {
        VideoColorRange::Range16_235 => YuvRange::Limited,
        VideoColorRange::Range0_255 => YuvRange::Full,
        _ => return None,
    };
    let (width, height) = (frame.width(), frame.height());
    if width == 0 || height == 0 {
        return None;
    }
    let stride = width.checked_mul(4)?;
    let len = stride.checked_mul(height)? as usize;
    // All direct converters write every BGRA byte, including opaque alpha.
    let mut dst = match recycled {
        Some(bytes) if bytes.len() == len => bytes,
        _ => {
            let mut bytes = Vec::new();
            bytes.try_reserve_exact(len).ok()?;
            bytes.resize(len, 0);
            bytes
        },
    };
    match frame.format() {
        VideoFormat::I420 => yuv::yuv420_to_bgra(&planar(frame)?, &mut dst, stride, range, matrix),
        VideoFormat::I42010le => {
            yuv::i010_to_bgra(&planar(frame)?, &mut dst, stride, range, matrix)
        }
        VideoFormat::Nv12 => yuv::yuv_nv12_to_bgra(
            &semiplanar(frame)?,
            &mut dst,
            stride,
            range,
            matrix,
            YuvConversionMode::Balanced,
        ),
        VideoFormat::P01010le => yuv::p010_to_bgra(
            &semiplanar(frame)?,
            &mut dst,
            stride,
            range,
            matrix,
            YuvConversionMode::Balanced,
        ),
        _ => return None,
    }
    .ok()?;
    static LOGGED: std::sync::Once = std::sync::Once::new();
    LOGGED.call_once(|| {
        if std::env::var_os("RUB_LOG").is_some() {
            eprintln!(
                "[RUB] Direct video conversion active for {:?}",
                frame.format()
            );
        }
    });
    Some(dst)
}

// Preserve playback for unusual layouts, interlaced video or matrix
// coefficients that the direct path cannot represent.
fn converted(frame: &Input) -> Option<Vec<u8>> {
    let info = frame.info();
    let output = VideoInfo::builder(VideoFormat::Bgra, info.width(), info.height())
        .fps(info.fps())
        .par(info.par())
        .interlace_mode(info.interlace_mode())
        .build()
        .ok()?;
    let convert = VideoConverter::new(info, &output, None).ok()?;
    let buffer = gstreamer::Buffer::with_size(output.size()).ok()?;
    let mut mapped = VideoFrame::from_buffer_writable(buffer, &output).ok()?;
    convert.frame(frame, &mut mapped);
    let expected = (info.width() as usize)
        .checked_mul(4)?
        .checked_mul(info.height() as usize)?;
    Some(mapped.plane_data(0).ok()?.get(..expected)?.to_vec())
}

pub(super) fn to_bgra(frame: &Input, recycled: Option<Vec<u8>>) -> Option<Vec<u8>> {
    direct(frame, recycled).or_else(|| converted(frame))
}

#[cfg(all(test, target_endian = "little"))]
mod tests {
    use super::*;
    use gstreamer_video::{VideoColorPrimaries, VideoColorimetry, VideoTransferFunction};

    fn constant(
        format: VideoFormat,
        matrix: VideoColorMatrix,
        range: VideoColorRange,
        yuv: [u16; 3],
    ) -> Input {
        gstreamer::init().unwrap();
        let color = VideoColorimetry::new(
            range,
            matrix,
            VideoTransferFunction::Bt709,
            VideoColorPrimaries::Bt709,
        );
        // Odd width/height and nonzero padding expose byte-vs-sample stride errors.
        let info = VideoInfo::builder(format, 37, 9)
            .colorimetry(&color)
            .build()
            .unwrap();
        let mut bytes = vec![0xcc; info.size()];
        for (c, value) in yuv.iter().enumerate() {
            let semiplanar = matches!(format, VideoFormat::P01010le | VideoFormat::Nv12);
            let plane = if semiplanar { c.min(1) } else { c };
            let sample = if semiplanar { *value << 6 } else { *value };
            let (w, h) = if c == 0 { (37, 9) } else { (19, 5) };
            for row in 0..h {
                let start = info.offset()[plane] + row * info.stride()[plane] as usize;
                for col in 0..w {
                    let x = if semiplanar && c > 0 {
                        col * 2 + c - 1
                    } else {
                        col
                    };
                    if matches!(format, VideoFormat::I420 | VideoFormat::Nv12) {
                        bytes[start + x] = (value >> 2) as u8;
                    } else {
                        let i = start + x * 2;
                        bytes[i..i + 2].copy_from_slice(&sample.to_le_bytes());
                    }
                }
            }
        }
        VideoFrame::from_buffer_readable(gstreamer::Buffer::from_mut_slice(bytes), &info).unwrap()
    }

    #[test]
    fn odd_sized_padded_8_and_10_bit_planes_match_reference_bgra() {
        use VideoColorMatrix::{Bt601, Bt709, Bt2020};
        use VideoColorRange::{Range0_255, Range16_235};
        for format in [
            VideoFormat::I420,
            VideoFormat::Nv12,
            VideoFormat::I42010le,
            VideoFormat::P01010le,
        ] {
            for matrix in [Bt601, Bt709, Bt2020] {
                for (range, black, white) in [(Range16_235, 64, 940), (Range0_255, 0, 1023)] {
                    for yuv in [
                        [black, 512, 512],
                        [white, 512, 512],
                        [270, 400, 944],
                        [600, 710, 310],
                    ] {
                        let frame = constant(format, matrix, range, yuv);
                        let actual = direct(&frame, None).unwrap();
                        let dirty = actual.iter().map(|byte| !byte).collect();
                        assert_eq!(direct(&frame, Some(dirty)).unwrap(), actual);
                        let reference = converted(&frame).unwrap();
                        assert_eq!(actual.len(), 37 * 9 * 4);
                        assert_eq!(reference.len(), actual.len());
                        for (a, b) in actual.chunks_exact(4).zip(reference.chunks_exact(4)) {
                            assert_eq!(a[3], 255);
                            assert!(
                                a.iter().zip(b).all(|(x, y)| x.abs_diff(*y) <= 5),
                                "{format:?} {matrix:?} {range:?} {yuv:?}: {a:?} vs {b:?}"
                            );
                            if yuv[0] == black {
                                assert!(a[..3].iter().all(|x| *x <= 1));
                            }
                            if yuv[0] == white {
                                assert!(a[..3].iter().all(|x| *x >= 254));
                            }
                        }
                    }
                }
            }
        }
    }
}
