/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use dom_struct::dom_struct;
use js::context::JSContext;
use kurbo::Point;
use html5ever::{LocalName, Prefix, ns};
use stylo_dom::ElementState;
use svgtypes::{Length, LengthUnit, ViewBox};

use crate::dom::bindings::codegen::Bindings::DOMPointBinding::DOMPointInit;
use crate::dom::bindings::codegen::Bindings::SVGGeometryElementBinding::SVGGeometryElementMethods;
use crate::dom::bindings::error::{Error, Fallible};
use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::num::Finite;
use crate::dom::bindings::reflector::DomGlobal;
use crate::dom::bindings::root::{DomRoot, MutNullableDom};
use crate::dom::document::Document;
use crate::dom::dompoint::DOMPoint;
use crate::dom::element::Element;
use crate::dom::node::Node;
use crate::dom::node::virtualmethods::VirtualMethods;
use crate::dom::svg::geometry::Measurement;
use crate::dom::svg::svganimatednumber::{NumberPart, SVGAnimatedNumber};
use crate::dom::svg::svggraphicselement::SVGGraphicsElement;
use crate::dom::svg::svgsvgelement::SVGSVGElement;

#[dom_struct]
pub(crate) struct SVGGeometryElement {
    svggraphicselement: SVGGraphicsElement,
    path_length: MutNullableDom<SVGAnimatedNumber>,
}

impl SVGGeometryElement {
    pub(crate) fn new_inherited(
        tag_name: LocalName,
        prefix: Option<Prefix>,
        document: &Document,
    ) -> SVGGeometryElement {
        SVGGeometryElement::new_inherited_with_state(
            ElementState::empty(),
            tag_name,
            prefix,
            document,
        )
    }

    pub(crate) fn new_inherited_with_state(
        state: ElementState,
        tag_name: LocalName,
        prefix: Option<Prefix>,
        document: &Document,
    ) -> SVGGeometryElement {
        SVGGeometryElement {
            path_length: Default::default(),
            svggraphicselement: SVGGraphicsElement::new_inherited_with_state(
                state, tag_name, prefix, document,
            ),
        }
    }
}

impl VirtualMethods for SVGGeometryElement {
    fn super_type(&self) -> Option<&dyn VirtualMethods> {
        Some(self.upcast::<SVGGraphicsElement>() as &dyn VirtualMethods)
    }
}

impl SVGGeometryElementMethods<crate::DomTypeHolder> for SVGGeometryElement {
    fn PathLength(&self, cx: &mut js::context::JSContext) -> DomRoot<SVGAnimatedNumber> {
        self.path_length.or_init(|| {
            SVGAnimatedNumber::new(
                cx,
                self.upcast(),
                LocalName::from("pathLength"),
                NumberPart::Single,
                0.0,
            )
        })
    }

    /// <https://svgwg.org/svg2-draft/types.html#__svg__SVGGeometryElement__isPointInFill>
    fn IsPointInFill(&self, cx: &mut JSContext, point: &DOMPointInit) -> bool {
        self.contains_point(cx, Point::new(point.x, point.y), false)
    }

    /// <https://svgwg.org/svg2-draft/types.html#__svg__SVGGeometryElement__isPointInStroke>
    fn IsPointInStroke(&self, cx: &mut JSContext, point: &DOMPointInit) -> bool {
        self.contains_point(cx, Point::new(point.x, point.y), true)
    }

    fn GetTotalLength(&self) -> Fallible<Finite<f32>> {
        self.measure(f64::INFINITY)
            .and_then(|measurement| Finite::new(measurement.length as f32))
            .ok_or(Error::InvalidState(None))
    }

    fn GetPointAtLength(
        &self,
        cx: &mut js::context::JSContext,
        distance: Finite<f32>,
    ) -> Fallible<DomRoot<DOMPoint>> {
        let point = self
            .measure(f64::from(*distance))
            .and_then(|measurement| measurement.point())
            .ok_or(Error::InvalidState(None))?;
        Ok(DOMPoint::new(
            cx,
            &self.global(),
            point.x,
            point.y,
            0.0,
            1.0,
        ))
    }
}

impl SVGGeometryElement {
    fn measure(&self, distance: f64) -> Option<Measurement> {
        let mut result = Measurement::new(distance);
        self.trace_geometry(&mut result)?;
        Some(result)
    }

    pub(super) fn trace_geometry(&self, result: &mut Measurement) -> Option<()> {
        let element = self.upcast::<Element>();
        let tag: &str = element.local_name();
        match tag {
            "path" => {
                let d = element
                    .get_attribute_string_ref(&LocalName::from("d"))
                    .unwrap_or_default();
                result.path(d.value().as_ref())?;
            }
            "polygon" | "polyline" => {
                let points = element
                    .get_attribute_string_ref(&LocalName::from("points"))
                    .unwrap_or_default();
                result.points(points.value().as_ref(), tag == "polygon")?;
            }
            _ => result.shape(tag, |key| length(element, key))?,
        }
        Some(())
    }
}
pub(super) fn length(element: &Element, key: &str) -> Option<Option<f64>> {
    let Some(value) = read_length(element, key)? else {
        return Some(None);
    };
    Some(Some(resolve_length(element, key, value)?))
}

pub(super) fn resolve_length(element: &Element, key: &str, value: Length) -> Option<f64> {
    if value.unit != LengthUnit::Percent {
        return absolute_length(value);
    }
    // Percentages resolve in the nearest viewport's user units. Avoid
    // guessing when the scale depends on unresolved CSS or layout.
    let viewport = element
        .upcast::<Node>()
        .ancestors()
        .take(512)
        .find(|ancestor| ancestor.is::<SVGSVGElement>())?;
    let root = viewport.downcast::<Element>()?;
    let bounds = root
        .with_attribute(&ns!(), &LocalName::from("viewBox"), |attr| {
            let input = attr.value();
            if input.as_ref().len() > 1024 {
                return None;
            }
            input.as_ref().parse::<ViewBox>().ok()
        })
        .flatten();
    let width = || match bounds {
        Some(box_) => Some(box_.w),
        None => absolute_length(read_length(root, "width")??),
    };
    let height = || match bounds {
        Some(box_) => Some(box_.h),
        None => absolute_length(read_length(root, "height")??),
    };
    let reference = match key {
        "y" | "y1" | "y2" | "cy" | "ry" | "fy" | "height" => height()?,
        "r" | "fr" => width()?.hypot(height()?) / std::f64::consts::SQRT_2,
        _ => width()?,
    };
    let units = value.number / 100.0 * reference;
    (reference >= 0.0 && units.is_finite()).then_some(units)
}

pub(super) fn read_length(element: &Element, key: &str) -> Option<Option<Length>> {
    // SVG attributes such as pathLength are case-sensitive even in HTML.
    let Some(attr) = element.attribute_str_ref(&ns!(), &LocalName::from(key)) else {
        return Some(None);
    };
    let value = attr.value();
    let raw = value.as_ref();
    if raw.len() > 1024 {
        return None;
    }
    let raw = raw.trim();
    if raw.starts_with("calc(") || raw.starts_with("var(") {
        return None;
    }
    Some(raw.parse().ok())
}

pub(super) fn absolute_length(length: Length) -> Option<f64> {
    let factor = match length.unit {
        LengthUnit::None | LengthUnit::Px => 1.0,
        LengthUnit::In => 96.0,
        LengthUnit::Cm => 96.0 / 2.54,
        LengthUnit::Mm => 96.0 / 25.4,
        LengthUnit::Pt => 96.0 / 72.0,
        LengthUnit::Pc => 16.0,
        _ => return None,
    };
    let units = length.number * factor;
    units.is_finite().then_some(units)
}
