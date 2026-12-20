/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// <https://svgwg.org/svg2-draft/coords.html#ComputingAViewportsTransform>
use euclid::default::Transform2D;
use html5ever::{LocalName, ns};
use js::context::JSContext;
use kurbo::Affine;
use svgtypes::{Align, AspectRatio, Length, LengthUnit, ViewBox};

use crate::dom::bindings::codegen::Bindings::NodeBinding::NodeMethods;
use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::reflector::DomGlobal;
use crate::dom::bindings::root::DomRoot;
use crate::dom::dommatrix::DOMMatrix;
use crate::dom::element::Element;
use crate::dom::iterators::ShadowIncluding;
use crate::dom::node::Node;
use crate::dom::svg::svgelement::SVGElement;
use crate::dom::svg::svggeometryelement::{length, resolve_length};
use crate::dom::svg::svggraphicselement::SVGGraphicsElement;
use crate::dom::svg::svgsvgelement::SVGSVGElement;

pub(super) fn viewport(element: &Element, width: f64, height: f64) -> Option<Affine> {
    if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
        return None;
    }
    let parse = |name: &str| {
        element
            .with_attribute(&ns!(), &LocalName::from(name), |attr| {
                let value = attr.value();
                let raw = value.as_ref();
                (raw.len() <= 1024).then(|| raw.to_owned())
            })
            .flatten()
    };
    let Some(view) = parse("viewBox").and_then(|value| value.parse::<ViewBox>().ok()) else {
        return Some(Affine::IDENTITY);
    };
    if view.w <= 0. || view.h <= 0. {
        return None;
    }
    let ratio = parse("preserveAspectRatio")
        .and_then(|value| value.parse::<AspectRatio>().ok())
        .unwrap_or_default();
    let (mut sx, mut sy) = (width / view.w, height / view.h);
    if ratio.align != Align::None {
        sx = if ratio.slice { sx.max(sy) } else { sx.min(sy) };
        sy = sx;
    }
    let ax = match ratio.align {
        Align::XMidYMin | Align::XMidYMid | Align::XMidYMax => 0.5,
        Align::XMaxYMin | Align::XMaxYMid | Align::XMaxYMax => 1.,
        _ => 0.,
    };
    let ay = match ratio.align {
        Align::XMinYMid | Align::XMidYMid | Align::XMaxYMid => 0.5,
        Align::XMinYMax | Align::XMidYMax | Align::XMaxYMax => 1.,
        _ => 0.,
    };
    let tx = (width - view.w * sx) * ax - view.x * sx;
    let ty = (height - view.h * sy) * ay - view.y * sy;
    let result = Affine::new([sx, 0., 0., sy, tx, ty]);
    result.is_finite().then_some(result)
}

pub(super) fn nested_viewport(element: &Element) -> Option<Affine> {
    let size = |name| match length(element, name)? {
        Some(value) => Some(value),
        None => resolve_length(element, name, Length::new(100., LengthUnit::Percent)),
    };
    let offset = Affine::translate((
        length(element, "x")?.unwrap_or(0.),
        length(element, "y")?.unwrap_or(0.),
    ));
    Some(offset * viewport(element, size("width")?, size("height")?)?)
}

pub(super) fn local_transform(element: &Element, remaining: &mut usize) -> Option<Affine> {
    let attr = element
        .get_attribute_string_ref(&LocalName::from("transform"))
        .unwrap_or_default();
    let value = attr.value();
    let raw = value.as_ref();
    *remaining = remaining.checked_sub(raw.len())?;
    if raw.is_empty() {
        return Some(Affine::IDENTITY);
    }
    let t = raw.parse::<svgtypes::Transform>().unwrap_or_default();
    let matrix = Affine::new([t.a, t.b, t.c, t.d, t.e, t.f]);
    matrix.is_finite().then_some(matrix)
}

impl SVGGraphicsElement {
    pub(super) fn current_transform(
        &self,
        cx: &mut JSContext,
        screen: bool,
    ) -> Option<DomRoot<DOMMatrix>> {
        self.current_affine(cx, screen).and_then(|matrix| self.dom_matrix(cx, matrix))
    }

    pub(super) fn current_affine(&self, cx: &mut JSContext, screen: bool) -> Option<Affine> {
        let node = self.upcast::<Node>();
        if !node.is_connected() {
            return None;
        }
        let mut matrix = Affine::IDENTITY;
        let mut remaining = 128 * 1024;
        for ancestor in node.inclusive_ancestors(ShadowIncluding::No).take(128) {
            let element = ancestor.downcast::<SVGElement>()?.upcast::<Element>();
            let transform = local_transform(element, &mut remaining)?;
            if ancestor.is::<SVGSVGElement>() {
                let nested = ancestor
                    .GetParentNode()
                    .is_some_and(|node| node.is::<SVGElement>());
                let view = if nested {
                    nested_viewport(element)?
                } else {
                    // The outermost <svg> is a replaced element in HTML layout.
                    // Ask once for its current CSS content box, excluding borders.
                    let rect = ancestor.content_box(cx)?;
                    let projection = viewport(
                        element,
                        rect.size.width.to_f64_px(),
                        rect.size.height.to_f64_px(),
                    )?;
                    if screen {
                        let offset = Affine::translate((
                            rect.origin.x.to_f64_px(),
                            rect.origin.y.to_f64_px(),
                        ));
                        matrix = offset * transform * projection * matrix;
                        return matrix.is_finite().then_some(matrix);
                    }
                    projection
                };
                matrix = transform * view * matrix;
                if !nested || !screen {
                    return matrix.is_finite().then_some(matrix);
                }
            } else {
                matrix = transform * matrix;
            }
            if !matrix.is_finite() {
                return None;
            }
        }
        None
    }

    fn dom_matrix(&self, cx: &mut JSContext, matrix: Affine) -> Option<DomRoot<DOMMatrix>> {
        if !matrix.is_finite() {
            return None;
        }
        let result = Transform2D::from_array(matrix.as_coeffs()).to_3d();
        Some(DOMMatrix::new(cx, &self.global(), true, result))
    }
}
