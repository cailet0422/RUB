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
    CompositionOptions, CompositionOrBlending, FillOrStrokeStyle, LineOptions, ShadowOptions,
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
        || options.composition_operation != CompositionOrBlending::default()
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
        || !(1.0..=MAX_DIMENSION).contains(&w)
        || !(1.0..=MAX_DIMENSION).contains(&h)
        || w * h > f64::from(MAX_PIXELS)
        || dx >= f64::from(canvas.width)
        || dy >= f64::from(canvas.height)
        || dx + w <= 0.0
        || dy + h <= 0.0
    {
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
    let source = layer.snapshot();
    drop(layer);
    let Some(mask) = tint_mask(source, shadow, sigma as f32) else {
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
    let alpha = source
        .as_raw_bytes()
        .chunks_exact(4)
        .map(|pixel| pixel[3])
        .collect();
    drop(source);
    let mut mask = GrayImage::from_raw(size.width, size.height, alpha)?;
    if sigma > 0.0 {
        mask = image::imageops::fast_blur(&mask, sigma);
    }
    let tint = shadow.color.into_srgb_legacy();
    let byte = |component: f32| (component * 255.0).round() as u8;
    let (red, green, blue) = (
        byte(tint.components.0),
        byte(tint.components.1),
        byte(tint.components.2),
    );
    let mut rgba = Vec::new();
    rgba.try_reserve_exact(mask.len() * 4).ok()?;
    for alpha in mask.into_raw() {
        let alpha = (f32::from(alpha) * tint.alpha).round() as u8;
        rgba.extend_from_slice(&[red, green, blue, alpha]);
    }
    Some(Snapshot::from_vec(
        size,
        SnapshotPixelFormat::RGBA,
        SnapshotAlphaMode::Transparent {
            premultiplied: false,
        },
        rgba,
    ))
}
