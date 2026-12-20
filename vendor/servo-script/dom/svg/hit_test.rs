/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Point containment in SVG user coordinates. The DOM geometry queries
//! ignore paint, visibility, pointer-events and clipping by definition.
//! Event targeting applies those policies separately.
use html5ever::LocalName;
use js::context::JSContext;
use kurbo::{Affine, BezPath, Cap, Join, ParamCurveNearest, PathEl, Point, Shape, Stroke};
use style::properties::ComputedValues;
use style::values::computed::{
    FillRule, LengthPercentage, SVGLength, SVGStrokeDashArray, SVGWidth, StrokeLinecap,
    StrokeLinejoin,
};
use svgtypes::{Length, LengthUnit};

use crate::dom::bindings::inheritance::Castable;
use crate::dom::element::Element;
use crate::dom::node::{Node, NodeTraits};
use crate::dom::svg::coordinates::local_transform;
use crate::dom::svg::geometry::Measurement;
use crate::dom::svg::svggeometryelement::{SVGGeometryElement, length, resolve_length};
use crate::dom::svg::svgsvgelement::SVGSVGElement;

const MAX_STROKE_SEGMENTS: usize = 16_384;

pub(super) struct Outline {
    path: BezPath,
    length: f64,
}

impl Outline {
    pub(super) fn new(geometry: &SVGGeometryElement) -> Option<Self> {
        let mut measurement = Measurement::for_outline();
        geometry.trace_geometry(&mut measurement)?;
        let length = measurement.length;
        let path = measurement.into_outline()?;
        (!path.is_empty()).then_some(Self { path, length })
    }

    pub(super) fn in_fill(&self, evenodd: bool, point: Point) -> bool {
        // Fill closes each open contour independently, without changing
        // stroke caps at its original endpoints.
        let mut start = None;
        let mut previous = None;
        let mut winding = 0i32;
        let mut edge = |a: Point, b: Point| {
            if a == b {
                return false;
            }
            let direction = b - a;
            let relative = point - a;
            let cross = direction.cross(relative);
            if cross * cross <= 1e-14 * direction.dot(direction)
                && relative.dot(direction) >= 0.
                && (point - b).dot(direction) <= 0.
            {
                return true;
            }
            if a.y <= point.y && b.y > point.y && cross > 0. {
                winding += 1;
            } else if b.y <= point.y && a.y > point.y && cross < 0. {
                winding -= 1;
            }
            false
        };
        for command in self.path.iter() {
            match command {
                PathEl::MoveTo(p) => {
                    if let (Some(a), Some(b)) = (previous, start)
                        && edge(a, b)
                    {
                        return true;
                    }
                    start = Some(p);
                    previous = Some(p);
                }
                PathEl::LineTo(p) => {
                    if previous.is_some_and(|a| edge(a, p)) {
                        return true;
                    }
                    previous = Some(p);
                }
                PathEl::ClosePath => {
                    if let (Some(a), Some(b)) = (previous, start)
                        && edge(a, b)
                    {
                        return true;
                    }
                    previous = start;
                }
                _ => unreachable!("Measurement emits flattened segments"),
            }
        }
        if let (Some(a), Some(b)) = (previous, start)
            && edge(a, b)
        {
            return true;
        }
        if evenodd {
            winding % 2 != 0
        } else {
            winding != 0
        }
    }

    pub(super) fn in_stroke(
        &self,
        element: &Element,
        style: Option<&ComputedValues>,
        point: Point,
    ) -> bool {
        let Some(stroke) = stroke_style(element, style, self.length) else {
            return false;
        };
        let transform = if element
            .get_attribute_string_value(&LocalName::from("vector-effect"))
            .as_deref()
            == Some("non-scaling-stroke")
        {
            let mut remaining = 128 * 1024;
            let mut transform = Affine::IDENTITY;
            for node in element
                .upcast::<Node>()
                .inclusive_ancestors(crate::dom::iterators::ShadowIncluding::No)
                .take(128)
            {
                if node.is::<SVGSVGElement>() {
                    break;
                }
                let Some(t) = node
                    .downcast::<Element>()
                    .and_then(|e| local_transform(e, &mut remaining))
                else {
                    return false;
                };
                transform = t * transform;
            }
            transform
        } else {
            Affine::IDENTITY
        };
        let [a, b, c, d, e, f] = transform.as_coeffs();
        let scale = a.hypot(b).hypot(c.hypot(d));
        if !transform.is_finite()
            || scale > 1e6
            || e.abs().max(f.abs()) > 1e14
            || self.path.elements().len() > MAX_STROKE_SEGMENTS
        {
            return false;
        }

        // A tiny dash array on an enormous path can otherwise expand
        // into unbounded work. Include the initial pattern per subpath.
        let pattern = &stroke.dash_pattern;
        if !pattern.is_empty() {
            let period = pattern.iter().sum::<f64>();
            let moves = self
                .path
                .iter()
                .filter(|el| matches!(el, PathEl::MoveTo(_)))
                .count();
            let budget = (moves as f64 + scale * self.length / period) * pattern.len() as f64;
            if !budget.is_finite() || budget > MAX_STROKE_SEGMENTS as f64 {
                return false;
            }
        }
        let outline = kurbo::stroke(
            self.path.iter().map(|el| transform * el),
            &stroke,
            &Default::default(),
            0.001,
        );
        let p = transform * point;
        // Winding tests use a half-open boundary; SVG includes both edges.
        outline.winding(p) != 0
            || outline.segments().any(|segment| {
                Shape::bounding_box(&segment)
                    .inflate(1e-7, 1e-7)
                    .contains(p)
                    && segment.nearest(p, 1e-7).distance_sq <= 1e-14
            })
    }
}

fn stroke_style(
    element: &Element,
    style: Option<&ComputedValues>,
    path_length: f64,
) -> Option<Stroke> {
    let Some(style) = style else {
        let width = length(element, "stroke-width")?.unwrap_or(1.);
        return (width > 0. && width <= 1e6).then_some(
            Stroke::new(width)
                .with_join(Join::Miter)
                .with_caps(Cap::Butt),
        );
    };
    let svg = style.get_inherited_svg();
    let zoom = f64::from(style.effective_zoom.value());
    let resolve = |value: &LengthPercentage| {
        if let Some(px) = value.to_length() {
            return Some(f64::from(px.px()) / zoom);
        }
        // SVG stroke percentages reference the normalized viewport diagonal.
        let diagonal = resolve_length(element, "r", Length::new(100., LengthUnit::Percent))?;
        let basis = app_units::Au::from_f64_px(diagonal * zoom);
        Some(f64::from(value.to_pixel_length(basis).px()) / zoom)
    };
    let SVGWidth::LengthPercentage(width) = &svg.stroke_width else {
        return None;
    };
    let width = resolve(&width.0)?;
    if !(width > 0. && width <= 1e6) {
        return None;
    }
    let mut stroke = Stroke::new(width)
        .with_join(match svg.stroke_linejoin {
            StrokeLinejoin::Miter => Join::Miter,
            StrokeLinejoin::Round => Join::Round,
            StrokeLinejoin::Bevel => Join::Bevel,
        })
        .with_caps(match svg.stroke_linecap {
            StrokeLinecap::Square => Cap::Square,
            StrokeLinecap::Round => Cap::Round,
            StrokeLinecap::Butt => Cap::Butt,
        })
        .with_miter_limit(f64::from(svg.stroke_miterlimit.0));
    if let SVGStrokeDashArray::Values(values) = &svg.stroke_dasharray
        && !values.is_empty()
    {
        if values.len() > 256 {
            return None;
        }
        let factor = length(element, "pathLength")?
            .filter(|v| *v > 0.)
            .map_or(1., |v| path_length / v);
        for value in values.iter() {
            let dash = resolve(&value.0)? * factor;
            if !dash.is_finite() || dash < 0. {
                return None;
            }
            stroke.dash_pattern.push(dash);
        }
        if stroke.dash_pattern.iter().all(|v| *v == 0.) {
            stroke.dash_pattern.clear();
        }
        if let SVGLength::LengthPercentage(offset) = &svg.stroke_dashoffset {
            stroke.dash_offset = resolve(offset)? * factor;
        }
    }
    stroke.is_finite().then_some(stroke)
}

impl SVGGeometryElement {
    pub(super) fn contains_point(&self, cx: &mut JSContext, point: Point, stroke: bool) -> bool {
        if !point.is_finite() || point.x.abs().max(point.y.abs()) > 1e14 {
            return false;
        }
        let element = self.upcast::<Element>();
        let node = element.upcast::<Node>();
        let style = node
            .is_connected()
            .then(|| {
                element.style(cx).or_else(|| {
                    // Descendants of an inline SVG often have no retained style.
                    // Resolve their cascade once, as getComputedStyle() does.
                    let document = node.owner_document();
                    let window = node.owner_window();
                    let resolved = window.layout().query_unstyled_svg_style(
                        node.to_trusted_node_address(),
                        document.animation_manager().sets(),
                        document.current_animation_timeline_value(),
                    );
                    resolved
                })
            })
            .flatten();
        let Some(outline) = Outline::new(self) else {
            return false;
        };
        if stroke {
            outline.in_stroke(element, style.as_deref(), point)
        } else {
            let evenodd = style.as_ref().map_or_else(
                || {
                    element
                        .get_attribute_string_value(&LocalName::from("fill-rule"))
                        .as_deref()
                        == Some("evenodd")
                },
                |style| style.get_inherited_svg().fill_rule == FillRule::Evenodd,
            );
            outline.in_fill(evenodd, point)
        }
    }
}
