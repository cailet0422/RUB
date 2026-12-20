/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Servo's media feature list and evaluator.

use crate::derives::*;
use crate::queries::feature::{AllowsRanges, Evaluator, FeatureFlags, QueryFeatureDescription};
use crate::queries::values::{
    Orientation, PrefersColorScheme, PrefersContrast, PrefersReducedMotion,
    PrefersReducedTransparency,
};
use crate::values::computed::{CSSPixelLength, Context, Ratio, Resolution};
use std::fmt::Debug;
use std::sync::LazyLock;
use crate::media_queries::MediaType;
use crate::values::specified::color::ForcedColors;

/// https://drafts.csswg.org/mediaqueries-4/#width
fn eval_width(context: &Context) -> CSSPixelLength {
    CSSPixelLength::new(context.device().au_viewport_size().width.to_f32_px())
}

/// https://drafts.csswg.org/mediaqueries-4/#height
fn eval_height(context: &Context) -> CSSPixelLength {
    CSSPixelLength::new(context.device().au_viewport_size().height.to_f32_px())
}

/// https://drafts.csswg.org/mediaqueries-4/#device-width
fn eval_device_width(context: &Context) -> CSSPixelLength {
    let device = context.device();
    let scaled = device.device_size() / device.device_pixel_ratio();
    CSSPixelLength::new(scaled.width)
}

/// https://drafts.csswg.org/mediaqueries-4/#device-height
fn eval_device_height(context: &Context) -> CSSPixelLength {
    let device = context.device();
    let scaled = device.device_size() / device.device_pixel_ratio();
    CSSPixelLength::new(scaled.height)
}

/// <https://drafts.csswg.org/mediaqueries-4/#device-aspect-ratio>
fn eval_device_aspect_ratio(context: &Context) -> Ratio {
    let size = context.device().device_size();
    Ratio::new(size.width, size.height)
}

/// https://drafts.csswg.org/mediaqueries-4/#orientation
fn eval_orientation(context: &Context, value: Option<Orientation>) -> bool {
    Orientation::eval(context.device().au_viewport_size(), value)
}

#[derive(Clone, Copy, Debug, FromPrimitive, Parse, ToCss)]
#[repr(u8)]
enum Scan {
    Progressive,
    Interlace,
}

/// https://drafts.csswg.org/mediaqueries-4/#scan
fn eval_scan(_: &Context, _: Option<Scan>) -> bool {
    // Since we doesn't support the 'tv' media type, the 'scan' feature never
    // matches.
    false
}

/// https://drafts.csswg.org/mediaqueries-4/#resolution
fn eval_resolution(context: &Context) -> Resolution {
    Resolution::from_dppx(context.device().device_pixel_ratio().0)
}

/// https://compat.spec.whatwg.org/#css-media-queries-webkit-device-pixel-ratio
fn eval_device_pixel_ratio(context: &Context) -> f32 {
    eval_resolution(context).dppx()
}

fn eval_prefers_color_scheme(context: &Context, query_value: Option<PrefersColorScheme>) -> bool {
    match query_value {
        Some(v) => context.device().color_scheme() == v,
        None => true,
    }
}

fn eval_prefers_contrast(context: &Context, query_value: Option<PrefersContrast>) -> bool {
    let contrast = context.device().contrast();
    match query_value {
        Some(v) => contrast == v,
        None => contrast != PrefersContrast::NoPreference,
    }
}

fn eval_prefers_reduced_motion(
    context: &Context,
    query_value: Option<PrefersReducedMotion>,
) -> bool {
    let reduced_motion = context.device().reduced_motion();
    match query_value {
        Some(v) => reduced_motion == v,
        None => reduced_motion != PrefersReducedMotion::NoPreference,
    }
}

fn eval_prefers_reduced_transparency(
    context: &Context,
    query_value: Option<PrefersReducedTransparency>,
) -> bool {
    let reduced_transparency = context.device().reduced_transparency();
    match query_value {
        Some(v) => reduced_transparency == v,
        None => reduced_transparency != PrefersReducedTransparency::NoPreference,
    }
}

bitflags! {
    /// https://drafts.csswg.org/mediaqueries-4/#mf-interaction
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub struct PointerCapabilities: u8 {
        /// The input mechanism includes a pointing device of limited accuracy, such as a finger on a touchscreen.
        const COARSE = 0b001;
        /// The input mechanism includes an accurate pointing device, such as a mouse.
        const FINE = 0b010;
        /// The input mechanism can conveniently hover over elements.
        const HOVER = 0b100;
    }
}

impl Default for PointerCapabilities {
    #[cfg(any(target_os = "ios", target_os = "android", target_env = "ohos"))]
    fn default() -> Self {
        PointerCapabilities::COARSE
    }
    #[cfg(not(any(target_os = "ios", target_os = "android", target_env = "ohos")))]
    fn default() -> Self {
        PointerCapabilities::FINE | PointerCapabilities::HOVER
    }
}

#[derive(Clone, Copy, Debug, FromPrimitive, Parse, ToCss)]
#[repr(u8)]
enum Pointer {
    None,
    Coarse,
    Fine,
}

fn eval_pointer_capabilities(
    query_value: Option<Pointer>,
    pointer_capabilities: PointerCapabilities,
) -> bool {
    match query_value {
        None => !pointer_capabilities.is_empty(),
        Some(Pointer::None) => pointer_capabilities.is_empty(),
        Some(Pointer::Coarse) => pointer_capabilities.intersects(PointerCapabilities::COARSE),
        Some(Pointer::Fine) => pointer_capabilities.intersects(PointerCapabilities::FINE),
    }
}

/// https://drafts.csswg.org/mediaqueries-4/#pointer
fn eval_pointer(context: &Context, query_value: Option<Pointer>) -> bool {
    eval_pointer_capabilities(query_value, context.device().primary_pointer_capabilities())
}

/// https://drafts.csswg.org/mediaqueries-4/#descdef-media-any-pointer
fn eval_any_pointer(context: &Context, query_value: Option<Pointer>) -> bool {
    eval_pointer_capabilities(query_value, context.device().all_pointer_capabilities())
}

#[derive(Clone, Copy, Debug, FromPrimitive, Parse, ToCss)]
#[repr(u8)]
enum Hover {
    None,
    Hover,
}

fn eval_hover_capabilities(
    query_value: Option<Hover>,
    pointer_capabilities: PointerCapabilities,
) -> bool {
    let can_hover = pointer_capabilities.intersects(PointerCapabilities::HOVER);
    match query_value {
        Some(Hover::None) => !can_hover,
        Some(Hover::Hover) => can_hover,
        None => return can_hover,
    }
}

/// https://drafts.csswg.org/mediaqueries-4/#hover
fn eval_hover(context: &Context, query_value: Option<Hover>) -> bool {
    eval_hover_capabilities(query_value, context.device().primary_pointer_capabilities())
}

/// https://drafts.csswg.org/mediaqueries-4/#descdef-media-any-hover
fn eval_any_hover(context: &Context, query_value: Option<Hover>) -> bool {
    eval_hover_capabilities(query_value, context.device().all_pointer_capabilities())
}

/// <https://drafts.csswg.org/mediaqueries-4/#aspect-ratio>
fn eval_aspect_ratio(context: &Context) -> Ratio {
    let size = context.device().au_viewport_size();
    Ratio::new(size.width.0 as f32, size.height.0 as f32)
}

// Desktop compositing targets are continuous, true-color sRGB surfaces.
// HTML video also goes through this compositor. Decoding a high bit depth
// source does not imply that the output supports HDR.
macro_rules! discrete_feature {
    ($ty:ident { $($variant:ident),+ }, $evaluator:ident, $ctx:ident, $value:expr, $boolean:expr) => {
        #[derive(Clone, Copy, Debug, FromPrimitive, Parse, PartialEq, ToCss)]
        #[repr(u8)]
        enum $ty { $($variant),+ }

        fn $evaluator($ctx: &Context, query: Option<$ty>) -> bool {
            let actual = $value;
            query.map_or_else(|| ($boolean)(actual), |expected| expected == actual)
        }
    };
}

discrete_feature!(ColorGamut { Srgb, P3, Rec2020 }, eval_gamut, _cx,
    ColorGamut::Srgb, |_| true);
discrete_feature!(DynamicRange { Standard, High }, eval_range, _cx,
    DynamicRange::Standard, |_| true);
discrete_feature!(InvertedColors { None, Inverted }, eval_inverted, _cx,
    InvertedColors::None, |v| v != InvertedColors::None);
discrete_feature!(OverflowBlock { None, Scroll, Paged }, eval_block, cx,
    if cx.device().media_type() == MediaType::print() { OverflowBlock::Paged } else { OverflowBlock::Scroll },
    |v| v != OverflowBlock::None);
discrete_feature!(OverflowInline { None, Scroll }, eval_inline, cx,
    if cx.device().media_type() == MediaType::print() { OverflowInline::None } else { OverflowInline::Scroll },
    |v| v != OverflowInline::None);
discrete_feature!(Update { None, Slow, Fast }, eval_update, cx,
    if cx.device().media_type() == MediaType::print() { Update::None } else { Update::Fast },
    |v| v != Update::None);

// The desktop UI has no bold text or reduced data setting. Expose
// no-preference just as we do for an unset motion preference.
discrete_feature!(PrefersBoldText { NoPreference, Bold }, eval_bold_text, _cx,
    PrefersBoldText::NoPreference, |v| v != PrefersBoldText::NoPreference);
discrete_feature!(PrefersReducedData { NoPreference, Reduce }, eval_reduced_data, _cx,
    PrefersReducedData::NoPreference, |v| v != PrefersReducedData::NoPreference);

/// Physical window state, also used to derive the effective display mode.
#[derive(Clone, Copy, Debug, Default, FromPrimitive, Parse, PartialEq, ToCss)]
#[repr(u8)]
pub enum DisplayState {
    /// A resizable desktop window.
    #[default]
    Normal,
    /// The native window is minimized.
    Minimized,
    /// The native window is maximized.
    Maximized,
    /// Native or DOM fullscreen.
    Fullscreen,
}

fn eval_display_state(cx: &Context, query: Option<DisplayState>) -> bool {
    query.is_none_or(|q| q == cx.device().media_data().display_state)
}

discrete_feature!(Scripting { None, InitialOnly, Enabled }, eval_scripting, cx,
    if cx.device().media_data().scripting_enabled { Scripting::Enabled } else { Scripting::None }, |v| v != Scripting::None);
discrete_feature!(DisplayMode { Browser, MinimalUi, Standalone, Fullscreen, PictureInPicture, WindowControlsOverlay, Unframed, Application }, eval_display_mode, cx,
    if cx.device().media_data().display_state == DisplayState::Fullscreen {
        DisplayMode::Fullscreen
    } else {
        DisplayMode::Browser
    }, |_| true);
discrete_feature!(Resizable { True, False }, eval_resizable, cx,
    if cx.device().media_data().display_state == DisplayState::Fullscreen {
        Resizable::False
    } else {
        Resizable::True
    }, |v| v == Resizable::True);
discrete_feature!(NavigationControls { None, BackButton }, eval_navigation_controls, cx,
    if cx.device().media_data().display_state == DisplayState::Fullscreen {
        NavigationControls::None
    } else {
        NavigationControls::BackButton
    }, |v| v != NavigationControls::None);

fn eval_forced_colors(cx: &Context, query: Option<ForcedColors>) -> bool {
    let forced = cx.device().forced_colors();
    query.map_or(forced != ForcedColors::None, |expected| expected == forced)
}

/// Intern additional names when the first media expression is parsed.
/// Existing names keep their static atoms and stable feature indices.
pub static MEDIA_FEATURES: LazyLock<[QueryFeatureDescription; 38]> = LazyLock::new(|| [
    // Servo composites into true-color RGBA8 / BGRA8 surfaces.
    feature!(
        atom!("color"),
        AllowsRanges::Yes,
        Evaluator::Integer(|_| 8),
        FeatureFlags::empty(),
    ),
    feature!(
        atom!("width"),
        AllowsRanges::Yes,
        Evaluator::Length(eval_width),
        FeatureFlags::VIEWPORT_DEPENDENT,
    ),
    feature!(
        atom!("height"),
        AllowsRanges::Yes,
        Evaluator::Length(eval_height),
        FeatureFlags::VIEWPORT_DEPENDENT,
    ),
    feature!(
        atom!("orientation"),
        AllowsRanges::No,
        keyword_evaluator!(eval_orientation, Orientation),
        FeatureFlags::VIEWPORT_DEPENDENT,
    ),
    feature!(
        atom!("pointer"),
        AllowsRanges::No,
        keyword_evaluator!(eval_pointer, Pointer),
        FeatureFlags::empty(),
    ),
    feature!(
        atom!("any-pointer"),
        AllowsRanges::No,
        keyword_evaluator!(eval_any_pointer, Pointer),
        FeatureFlags::empty(),
    ),
    feature!(
        atom!("hover"),
        AllowsRanges::No,
        keyword_evaluator!(eval_hover, Hover),
        FeatureFlags::empty(),
    ),
    feature!(
        atom!("any-hover"),
        AllowsRanges::No,
        keyword_evaluator!(eval_any_hover, Hover),
        FeatureFlags::empty(),
    ),
    feature!(
        atom!("aspect-ratio"),
        AllowsRanges::Yes,
        Evaluator::NumberRatio(eval_aspect_ratio),
        FeatureFlags::VIEWPORT_DEPENDENT,
    ),
    feature!(
        atom!("device-width"),
        AllowsRanges::Yes,
        Evaluator::Length(eval_device_width),
        FeatureFlags::empty(),
    ),
    feature!(
        atom!("device-height"),
        AllowsRanges::Yes,
        Evaluator::Length(eval_device_height),
        FeatureFlags::empty(),
    ),
    feature!(
        atom!("device-aspect-ratio"),
        AllowsRanges::Yes,
        Evaluator::NumberRatio(eval_device_aspect_ratio),
        FeatureFlags::empty(),
    ),
    feature!(
        atom!("scan"),
        AllowsRanges::No,
        keyword_evaluator!(eval_scan, Scan),
        FeatureFlags::empty(),
    ),
    feature!(
        atom!("resolution"),
        AllowsRanges::Yes,
        Evaluator::Resolution(eval_resolution),
        FeatureFlags::empty(),
    ),
    feature!(
        atom!("device-pixel-ratio"),
        AllowsRanges::Yes,
        Evaluator::Float(eval_device_pixel_ratio),
        FeatureFlags::WEBKIT_PREFIX,
    ),
    feature!(
        atom!("-moz-device-pixel-ratio"),
        AllowsRanges::Yes,
        Evaluator::Float(eval_device_pixel_ratio),
        FeatureFlags::empty(),
    ),
    feature!(
        atom!("prefers-color-scheme"),
        AllowsRanges::No,
        keyword_evaluator!(eval_prefers_color_scheme, PrefersColorScheme),
        FeatureFlags::empty(),
    ),
    feature!(
        atom!("prefers-contrast"),
        AllowsRanges::No,
        keyword_evaluator!(eval_prefers_contrast, PrefersContrast),
        FeatureFlags::empty(),
    ),
    feature!(
        atom!("prefers-reduced-motion"),
        AllowsRanges::No,
        keyword_evaluator!(eval_prefers_reduced_motion, PrefersReducedMotion),
        FeatureFlags::empty(),
    ),
    feature!(
        atom!("prefers-reduced-transparency"),
        AllowsRanges::No,
        keyword_evaluator!(
            eval_prefers_reduced_transparency,
            PrefersReducedTransparency
        ),
        FeatureFlags::empty(),
    ),
    feature!(
        crate::Atom::from("color-index"),
        AllowsRanges::Yes,
        Evaluator::Integer(|_| 0),
        FeatureFlags::empty(),
    ),
    feature!(
        crate::Atom::from("monochrome"),
        AllowsRanges::Yes,
        Evaluator::Integer(|_| 0),
        FeatureFlags::empty(),
    ),
    feature!(
        crate::Atom::from("grid"),
        AllowsRanges::No,
        Evaluator::BoolInteger(|_| false),
        FeatureFlags::empty(),
    ),
    feature!(
        crate::Atom::from("color-gamut"),
        AllowsRanges::No,
        keyword_evaluator!(eval_gamut, ColorGamut),
        FeatureFlags::empty(),
    ),
    feature!(
        crate::Atom::from("dynamic-range"),
        AllowsRanges::No,
        keyword_evaluator!(eval_range, DynamicRange),
        FeatureFlags::empty(),
    ),
    feature!(
        crate::Atom::from("video-dynamic-range"),
        AllowsRanges::No,
        keyword_evaluator!(eval_range, DynamicRange),
        FeatureFlags::empty(),
    ),
    feature!(
        crate::Atom::from("forced-colors"),
        AllowsRanges::No,
        keyword_evaluator!(eval_forced_colors, ForcedColors),
        FeatureFlags::empty(),
    ),
    feature!(
        crate::Atom::from("inverted-colors"),
        AllowsRanges::No,
        keyword_evaluator!(eval_inverted, InvertedColors),
        FeatureFlags::empty(),
    ),
    feature!(
        crate::Atom::from("overflow-block"),
        AllowsRanges::No,
        keyword_evaluator!(eval_block, OverflowBlock),
        FeatureFlags::empty(),
    ),
    feature!(
        crate::Atom::from("overflow-inline"),
        AllowsRanges::No,
        keyword_evaluator!(eval_inline, OverflowInline),
        FeatureFlags::empty(),
    ),
    feature!(
        crate::Atom::from("update"),
        AllowsRanges::No,
        keyword_evaluator!(eval_update, Update),
        FeatureFlags::empty(),
    ),
    feature!(
        crate::Atom::from("prefers-bold-text"),
        AllowsRanges::No,
        keyword_evaluator!(eval_bold_text, PrefersBoldText),
        FeatureFlags::empty(),
    ),
    feature!(
        crate::Atom::from("prefers-reduced-data"),
        AllowsRanges::No,
        keyword_evaluator!(eval_reduced_data, PrefersReducedData),
        FeatureFlags::empty(),
    ),
    feature!(
        crate::Atom::from("scripting"),
        AllowsRanges::No,
        keyword_evaluator!(eval_scripting, Scripting),
        FeatureFlags::empty(),
    ),
    feature!(
        crate::Atom::from("display-mode"),
        AllowsRanges::No,
        keyword_evaluator!(eval_display_mode, DisplayMode),
        FeatureFlags::empty(),
    ),
    feature!(
        crate::Atom::from("display-state"),
        AllowsRanges::No,
        keyword_evaluator!(eval_display_state, DisplayState),
        FeatureFlags::empty(),
    ),
    feature!(
        crate::Atom::from("resizable"),
        AllowsRanges::No,
        keyword_evaluator!(eval_resizable, Resizable),
        FeatureFlags::empty(),
    ),
    feature!(
        crate::Atom::from("navigation-controls"),
        AllowsRanges::No,
        keyword_evaluator!(eval_navigation_controls, NavigationControls),
        FeatureFlags::empty(),
    ),
]);
