/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// https://html.spec.whatwg.org/multipage/canvas.html#shadows
// Paint the shadow as a separate operation and always paint the original
// through the normal Canvas path. Work on alpha only, before globalAlpha.
use euclid::default::{Point2D, Rect, Size2D, Transform2D};
use image::GrayImage;
use pixels::{Snapshot, SnapshotAlphaMode, SnapshotPixelFormat};
use servo_canvas_traits::canvas::{
    CompositionOptions, CompositionOrBlending, CompositionStyle, FillOrStrokeStyle, LineOptions,
    ShadowOptions,
};

use crate::backend::GenericDrawTarget;
use crate::canvas_data::Filter;

const MAX_PIXELS: u32 = 1024 * 1024;
const MAX_DIMENSION: f64 = 2048.0;
const MAX_BLUR: f64 = 64.0;

pub(crate) fn bounded_style(style: &FillOrStrokeStyle) -> bool {
    match style {
        FillOrStrokeStyle::Color(_) => true,
        FillOrStrokeStyle::LinearGradient(gradient) => gradient.stops.len() <= 4096,
        FillOrStrokeStyle::RadialGradient(gradient) => gradient.stops.len() <= 4096,
        // Non-repeating patterns require source clipping before shadowing.
        FillOrStrokeStyle::Surface(pattern) => {
            let size = pattern.surface_size;
            pattern.repeat_x
                && pattern.repeat_y
                && pattern.surface_data.size() == size
                && size.width.min(size.height) > 0
                && size.width.max(size.height) <= MAX_DIMENSION as u32
                && size.width * size.height <= MAX_PIXELS
                && pattern.surface_data.data().len() <= MAX_PIXELS as usize * 4
        },
    }
}

pub(crate) fn bounded_image(snapshot: &Snapshot) -> bool {
    snapshot.size().width.max(snapshot.size().height) <= MAX_DIMENSION as u32
        && snapshot.as_raw_bytes().len() <= MAX_PIXELS as usize * 4
}

pub(crate) fn copy_line(line: &LineOptions) -> LineOptions {
    LineOptions {
        width: line.width,
        cap_style: line.cap_style,
        join_style: line.join_style,
        miter_limit: line.miter_limit,
        dash: line.dash.clone(),
        dash_offset: line.dash_offset,
    }
}

// Only these operations clear the destination outside the source's
// coverage. The other modes leave it unchanged when source alpha is zero.
fn transparent_source_clears(operation: CompositionOrBlending) -> bool {
    matches!(
        operation,
        CompositionOrBlending::Composition(
            CompositionStyle::SourceIn |
                CompositionStyle::SourceOut |
                CompositionStyle::DestinationIn |
                CompositionStyle::DestinationAtop
        )
    )
}

pub(crate) fn paint<D: GenericDrawTarget>(
    target: &mut D,
    source: Rect<f64>,
    shadow: &ShadowOptions,
    options: CompositionOptions,
    transform: Transform2D<f64>,
    solid: Option<&FillOrStrokeStyle>,
    draw: impl FnOnce(&mut D, Transform2D<f64>, CompositionOptions, Option<FillOrStrokeStyle>),
) {
    if !shadow.need_to_draw_shadow()
        || !(0.0..=MAX_BLUR).contains(&shadow.blur)
        || !shadow.offset_x.is_finite()
        || !shadow.offset_y.is_finite()
        // A subsequent copy or clear discards the shadow entirely.
        || matches!(
            options.composition_operation,
            CompositionOrBlending::Composition(CompositionStyle::Copy | CompositionStyle::Clear)
        )
    {
        return;
    }
    let sigma = shadow.blur * 0.5;
    let padding = (sigma * 3.0).ceil();
    // Offsets and the blur radius are in device-space canvas units.
    let rect = transform.outer_transformed_rect(&source);
    let x = rect.min_x().floor() - padding;
    let y = rect.min_y().floor() - padding;
    let w = rect.max_x().ceil() + padding - x;
    let h = rect.max_y().ceil() + padding - y;
    let dx = x + shadow.offset_x;
    let dy = y + shadow.offset_y;
    let canvas = target.get_size();
    if ![x, y, w, h, dx, dy].iter().all(|n| n.is_finite())
        || x.abs() > f64::from(i32::MAX)
        || y.abs() > f64::from(i32::MAX)
        || !(1.0..=f64::from(u16::MAX)).contains(&w)
        || !(1.0..=f64::from(u16::MAX)).contains(&h)
    {
        return;
    }

    if dx >= f64::from(canvas.width)
        || dy >= f64::from(canvas.height)
        || dx + w <= 0.0
        || dy + h <= 0.0
    {
        if transparent_source_clears(options.composition_operation) {
            target.clear_rect(&Rect::from_size(canvas.cast()), Transform2D::identity());
        }
        return;
    }

    if sigma == 0.0
        && let Some(FillOrStrokeStyle::Color(color)) = solid
    {
        // Reuse the original vector geometry, preserving antialiasing and
        // the destination clip. This path allocates no temporary pixmap.
        let mut tint = shadow.color;
        tint.alpha *= color.alpha;
        let translation = Transform2D::translation(shadow.offset_x, shadow.offset_y);
        draw(
            target,
            transform.then(&translation),
            options,
            Some(FillOrStrokeStyle::Color(tint)),
        );
        return;
    }

    // The mask limits apply only when we need a temporary surface. A wide
    // miter's conservative bounds can exceed them without allocating a mask.
    if w > MAX_DIMENSION || h > MAX_DIMENSION || w * h > f64::from(MAX_PIXELS) {
        return;
    }
    let mut layer = target.create_similar_draw_target(&Size2D::new(w as i32, h as i32));
    let neutral = CompositionOptions {
        alpha: 1.0,
        composition_operation: Default::default(),
    };
    draw(
        &mut layer,
        transform.then(&Transform2D::translation(-x, -y)),
        neutral,
        None,
    );
    let Some(mask) = tint_mask(layer.into_snapshot(), shadow, sigma as f32) else {
        return;
    };
    let Some(surface) = target.create_source_surface_from_data(mask) else {
        return;
    };
    let size = Size2D::new(w, h);
    target.draw_surface(
        surface,
        Rect::new(Point2D::new(dx, dy), size),
        Rect::from_size(size),
        Filter::Bilinear,
        options,
        Transform2D::identity(),
    );
}

fn tint_mask(source: Snapshot, shadow: &ShadowOptions, sigma: f32) -> Option<Snapshot> {
    let size = source.size();
    let tint = shadow.color.into_srgb_legacy();
    let byte = |component: f32| (component * 255.0).round() as u8;
    let (red, green, blue) = (
        byte(tint.components.0),
        byte(tint.components.1),
        byte(tint.components.2),
    );
    let colored = |alpha: u8| [red, green, blue, (f32::from(alpha) * tint.alpha).round() as u8];
    let rgba = if sigma == 0.0 {
        // For images, gradients and patterns, the unblurred layer already has
        // the right dimensions and alpha. Replace its RGB channels in place.
        let mut rgba: Vec<u8> = source.into();
        for pixel in rgba.chunks_exact_mut(4) {
            pixel.copy_from_slice(&colored(pixel[3]));
        }
        rgba
    } else {
        // Release the large RGBA allocation before the blur's scratch buffers.
        let alpha = source
            .as_raw_bytes()
            .chunks_exact(4)
            .map(|pixel| pixel[3])
            .collect();
        drop(source);
        let mask = GrayImage::from_raw(size.width, size.height, alpha)?;
        let mask = image::imageops::fast_blur(&mask, sigma);
        let mut rgba = Vec::new();
        rgba.try_reserve_exact(mask.len() * 4).ok()?;
        for alpha in mask.into_raw() {
            rgba.extend_from_slice(&colored(alpha));
        }
        rgba
    };
    Some(Snapshot::from_vec(
        size,
        SnapshotPixelFormat::RGBA,
        SnapshotAlphaMode::Transparent {
            premultiplied: false,
        },
        rgba,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use style::color::AbsoluteColor;

    #[test]
    fn unblurred_tint_reuses_pixels_and_scales_alpha() {
        let source = Snapshot::from_vec(
            Size2D::new(3, 1),
            SnapshotPixelFormat::RGBA,
            SnapshotAlphaMode::Transparent { premultiplied: true },
            vec![0, 0, 0, 0, 63, 11, 8, 127, 0, 255, 0, 255],
        );
        let buffer = source.as_raw_bytes().as_ptr();
        let shadow = ShadowOptions {
            offset_x: 7.0,
            offset_y: 0.0,
            blur: 0.0,
            color: AbsoluteColor::srgb_legacy(10, 20, 30, 0.5),
        };
        let mask = tint_mask(source, &shadow, 0.0).unwrap();
        assert_eq!(mask.as_raw_bytes().as_ptr(), buffer);
        assert_eq!(
            mask.as_raw_bytes(),
            &[10, 20, 30, 0, 10, 20, 30, 64, 10, 20, 30, 128]
        );
    }
}
