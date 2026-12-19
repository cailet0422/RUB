/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::cell::RefCell;
use std::collections::HashMap;

use fonts::{FontData, FontIdentifier, LocalFontIdentifier};
use peniko::ImageAlphaType;
use pixels::{Alpha, SnapshotPixelFormat};
use servo_canvas_traits::canvas::*;
use style::color::AbsoluteColor;

use crate::backend::Convert;
use crate::canvas_data::Filter;

thread_local! {
    // Opening a local font can map a new file on each lookup.
    static LOCAL_FONTS: RefCell<HashMap<LocalFontIdentifier, peniko::FontData>> = RefCell::default();
    // The weak reference points directly at the existing shared font allocation.
    // This preserves the glyph cache's blob ID while the font is in use, without
    // keeping a page's fonts or their URLs alive after the page is gone.
    static WEB_FONTS: RefCell<HashMap<*const [u8], peniko::WeakBlob<u8>>> = RefCell::default();
}

fn make_room<K, V>(cache: &mut HashMap<K, V>, limit: usize) {
    // Keep half the entries on a miss at capacity. Map order is arbitrary,
    // and ongoing draws retain their own references to the font data.
    if cache.len() >= limit {
        cache.extract_if(|_, _| true).take(limit / 2).for_each(drop);
    }
}

fn font_blob(data: &FontData) -> peniko::Blob<u8> {
    match data {
        FontData::MemoryMapped(bytes) => peniko::Blob::new(bytes.clone()),
        FontData::SharedMemory(bytes) => peniko::Blob::new(bytes.clone()),
    }
}

pub(crate) fn with_canvas_font(font: &CanvasFont, draw: impl FnOnce(&peniko::FontData)) {
    if let FontIdentifier::Local(local) = &font.identifier {
        return LOCAL_FONTS.with_borrow_mut(|cache| {
            if let Some(cached) = cache.get(local) {
                return draw(cached);
            }
            let Some(info) = font.font_data_and_index() else {
                return;
            };
            let font = peniko::FontData::new(font_blob(&info.data), info.index);
            make_room(cache, 128);
            draw(cache.entry(local.clone()).or_insert(font));
        });
    }

    let Some(info) = &font.data else {
        return;
    };
    let blob = WEB_FONTS.with_borrow_mut(|cache| {
        // The pointer includes the length and is only an identity key. If the
        // allocation has been recycled, upgrading the old weak reference fails.
        let key = std::ptr::from_ref(info.data.as_ref());
        if let Some(blob) = cache.get(&key).and_then(peniko::WeakBlob::upgrade) {
            return blob;
        }
        let blob = font_blob(&info.data);
        // Bound even the small weak handles when a site cycles through many
        // FontFace objects. Evicting one only costs a new glyph cache ID.
        if cache.len() >= 64 {
            cache.retain(|_, weak| weak.upgrade().is_some());
            make_room(cache, 64);
        }
        cache.insert(key, blob.downgrade());
        blob
    });
    draw(&peniko::FontData::new(blob, info.index));
}

impl Convert<kurbo::Join> for LineJoinStyle {
    fn convert(self) -> kurbo::Join {
        match self {
            LineJoinStyle::Round => kurbo::Join::Round,
            LineJoinStyle::Bevel => kurbo::Join::Bevel,
            LineJoinStyle::Miter => kurbo::Join::Miter,
        }
    }
}

impl Convert<kurbo::Cap> for LineCapStyle {
    fn convert(self) -> kurbo::Cap {
        match self {
            LineCapStyle::Butt => kurbo::Cap::Butt,
            LineCapStyle::Round => kurbo::Cap::Round,
            LineCapStyle::Square => kurbo::Cap::Square,
        }
    }
}

impl Convert<peniko::Color> for AbsoluteColor {
    fn convert(self) -> peniko::Color {
        let srgb = self.into_srgb_legacy();
        peniko::Color::new([
            srgb.components.0,
            srgb.components.1,
            srgb.components.2,
            srgb.alpha,
        ])
    }
}

impl Convert<peniko::BlendMode> for CompositionOrBlending {
    fn convert(self) -> peniko::BlendMode {
        match self {
            CompositionOrBlending::Composition(composition_style) => {
                composition_style.convert().into()
            },
            CompositionOrBlending::Blending(blending_style) => blending_style.convert().into(),
        }
    }
}

impl Convert<peniko::Compose> for CompositionStyle {
    fn convert(self) -> peniko::Compose {
        match self {
            CompositionStyle::SourceIn => peniko::Compose::SrcIn,
            CompositionStyle::SourceOut => peniko::Compose::SrcOut,
            CompositionStyle::SourceOver => peniko::Compose::SrcOver,
            CompositionStyle::SourceAtop => peniko::Compose::SrcAtop,
            CompositionStyle::DestinationIn => peniko::Compose::DestIn,
            CompositionStyle::DestinationOut => peniko::Compose::DestOut,
            CompositionStyle::DestinationOver => peniko::Compose::DestOver,
            CompositionStyle::DestinationAtop => peniko::Compose::DestAtop,
            CompositionStyle::Copy => peniko::Compose::Copy,
            CompositionStyle::Lighter => peniko::Compose::Plus,
            CompositionStyle::Xor => peniko::Compose::Xor,
            CompositionStyle::Clear => peniko::Compose::Clear,
        }
    }
}

impl Convert<peniko::Mix> for BlendingStyle {
    fn convert(self) -> peniko::Mix {
        match self {
            BlendingStyle::Multiply => peniko::Mix::Multiply,
            BlendingStyle::Screen => peniko::Mix::Screen,
            BlendingStyle::Overlay => peniko::Mix::Overlay,
            BlendingStyle::Darken => peniko::Mix::Darken,
            BlendingStyle::Lighten => peniko::Mix::Lighten,
            BlendingStyle::ColorDodge => peniko::Mix::ColorDodge,
            BlendingStyle::ColorBurn => peniko::Mix::ColorBurn,
            BlendingStyle::HardLight => peniko::Mix::HardLight,
            BlendingStyle::SoftLight => peniko::Mix::SoftLight,
            BlendingStyle::Difference => peniko::Mix::Difference,
            BlendingStyle::Exclusion => peniko::Mix::Exclusion,
            BlendingStyle::Hue => peniko::Mix::Hue,
            BlendingStyle::Saturation => peniko::Mix::Saturation,
            BlendingStyle::Color => peniko::Mix::Color,
            BlendingStyle::Luminosity => peniko::Mix::Luminosity,
        }
    }
}

impl Convert<kurbo::Stroke> for LineOptions {
    fn convert(self) -> kurbo::Stroke {
        let LineOptions {
            width,
            cap_style,
            join_style,
            miter_limit,
            dash,
            dash_offset,
        } = self;
        kurbo::Stroke {
            width,
            join: join_style.convert(),
            miter_limit,
            start_cap: cap_style.convert(),
            end_cap: cap_style.convert(),
            dash_pattern: dash.iter().map(|x| *x as f64).collect(),
            dash_offset,
        }
    }
}

impl Convert<peniko::ImageFormat> for SnapshotPixelFormat {
    fn convert(self) -> peniko::ImageFormat {
        match self {
            SnapshotPixelFormat::RGBA => peniko::ImageFormat::Rgba8,
            SnapshotPixelFormat::BGRA => peniko::ImageFormat::Bgra8,
        }
    }
}

impl Convert<ImageAlphaType> for Alpha {
    fn convert(self) -> ImageAlphaType {
        match self {
            Alpha::Premultiplied => ImageAlphaType::AlphaPremultiplied,
            Alpha::NotPremultiplied => ImageAlphaType::Alpha,
            Alpha::DontCare => ImageAlphaType::Alpha,
        }
    }
}

impl Convert<peniko::Brush> for FillOrStrokeStyle {
    fn convert(self) -> peniko::Brush {
        use servo_canvas_traits::canvas::FillOrStrokeStyle::*;
        match self {
            Color(absolute_color) => peniko::Brush::Solid(absolute_color.convert()),
            LinearGradient(style) => peniko::Brush::Gradient(style.convert()),
            RadialGradient(style) => peniko::Brush::Gradient(style.convert()),
            Surface(surface_style) => {
                let snapshot = &surface_style.surface_data;
                peniko::Brush::Image(peniko::ImageBrush {
                    image: peniko::ImageData {
                        data: peniko::Blob::from(Vec::from(snapshot.data())),
                        format: snapshot.format().convert(),
                        width: surface_style.surface_size.width,
                        height: surface_style.surface_size.height,
                        alpha_type: snapshot.alpha_mode().alpha().convert(),
                    },
                    sampler: peniko::ImageSampler {
                        x_extend: if surface_style.repeat_x {
                            peniko::Extend::Repeat
                        } else {
                            peniko::Extend::Pad
                        },
                        y_extend: if surface_style.repeat_y {
                            peniko::Extend::Repeat
                        } else {
                            peniko::Extend::Pad
                        },
                        quality: peniko::ImageQuality::Low,
                        alpha: 1.0,
                    },
                })
            },
        }
    }
}

impl Convert<peniko::color::DynamicColor> for AbsoluteColor {
    fn convert(self) -> peniko::color::DynamicColor {
        peniko::color::DynamicColor::from_alpha_color(self.convert())
    }
}

impl Convert<peniko::ColorStop> for CanvasGradientStop {
    fn convert(self) -> peniko::ColorStop {
        peniko::ColorStop {
            offset: self.offset as f32,
            color: self.color.convert(),
        }
    }
}

impl Convert<peniko::Gradient> for LinearGradientStyle {
    fn convert(self) -> peniko::Gradient {
        let start = kurbo::Point::new(self.x0, self.y0);
        let end = kurbo::Point::new(self.x1, self.y1);
        canvas_gradient(peniko::Gradient::new_linear(start, end), self.stops)
    }
}

impl Convert<peniko::Gradient> for RadialGradientStyle {
    fn convert(self) -> peniko::Gradient {
        let center1 = kurbo::Point::new(self.x0, self.y0);
        let center2 = kurbo::Point::new(self.x1, self.y1);
        let gradient = peniko::Gradient::new_two_point_radial(
            center1,
            self.r0 as f32,
            center2,
            self.r1 as f32,
        );
        canvas_gradient(gradient, self.stops)
    }
}

fn canvas_gradient(
    mut gradient: peniko::Gradient,
    stops: Vec<CanvasGradientStop>,
) -> peniko::Gradient {
    // Canvas interpolates straight color and alpha independently. A gradient
    // consisting entirely of legacy CSS colors retains its sRGB interpolation.
    gradient.interpolation_alpha_space = peniko::InterpolationAlphaSpace::Unpremultiplied;
    if stops.iter().any(|stop| !stop.color.is_legacy_syntax()) {
        gradient.interpolation_cs = peniko::color::ColorSpaceTag::Oklab;
    }
    gradient.stops = peniko::ColorStops(stops.into_iter().map(|stop| stop.convert()).collect());
    // Preserve insertion order at equal offsets, including hard edges.
    gradient.stops.0.sort_by(|a, b| a.offset.partial_cmp(&b.offset).unwrap());
    gradient
}

impl Convert<peniko::ImageQuality> for Filter {
    fn convert(self) -> peniko::ImageQuality {
        match self {
            Filter::Bilinear => peniko::ImageQuality::Medium,
            Filter::Nearest => peniko::ImageQuality::Low,
        }
    }
}

impl Convert<peniko::Fill> for FillRule {
    fn convert(self) -> peniko::Fill {
        match self {
            FillRule::Nonzero => peniko::Fill::NonZero,
            FillRule::Evenodd => peniko::Fill::EvenOdd,
        }
    }
}
