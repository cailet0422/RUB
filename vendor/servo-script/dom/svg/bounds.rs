/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// https://svgwg.org/svg2-draft/coords.html#BoundingBoxes
use app_units::Au;
use html5ever::{LocalName, local_name, ns};
use js::context::JSContext;
use kurbo::{Affine, Point, Rect, Vec2};
use layout_api::BoxAreaType;
use servo_arc::Arc;
use style::properties::ComputedValues;
use style_traits::CSSPixel;

use crate::dom::bindings::codegen::Bindings::DocumentBinding::DocumentMethods;
use crate::dom::bindings::codegen::Bindings::SVGGraphicsElementBinding::{
    SVGBoundingBoxOptions, SVGGraphicsElementMethods,
};
use crate::dom::bindings::error::{Error, Fallible};
use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::reflector::DomGlobal;
use crate::dom::bindings::root::DomRoot;
use crate::dom::bindings::str::DOMString;
use crate::dom::dommatrix::DOMMatrix;
use crate::dom::domrect::DOMRect;
use crate::dom::element::Element;
use crate::dom::iterators::ShadowIncluding;
use crate::dom::node::{Node, NodeTraits};
use crate::dom::svg::coordinates::{local_transform, nested_viewport};
use crate::dom::svg::geometry::Measurement;
use crate::dom::svg::hit_test::{display_none, resolve_style};
use crate::dom::svg::svgelement::SVGElement;
use crate::dom::svg::svggeometryelement::{SVGGeometryElement, length};
use crate::dom::svg::svggraphicselement::SVGGraphicsElement;
use crate::dom::svg::svgsvgelement::SVGSVGElement;

// A query never retains node or image references. Apply aggregate budgets
// even if a subtree is referenced by several nested <use> elements.
struct BoundsQuery {
    fill: bool,
    stroke: bool,
    client: bool,
    nodes: usize,
    bytes: usize,
    segments: usize,
    bounds: Option<Rect>,
}

impl BoundsQuery {
    fn new(fill: bool, stroke: bool) -> Self {
        Self {
            fill,
            stroke,
            client: false,
            nodes: 8192,
            bytes: 2 * 1024 * 1024,
            segments: 65536,
            bounds: None,
        }
    }

    fn include(&mut self, rect: Rect) -> Option<()> {
        if !rect.is_finite() {
            return None;
        }
        self.bounds = Some(self.bounds.map_or(rect, |r| r.union(rect)));
        Some(())
    }

    fn visit(
        &mut self,
        cx: &mut JSContext,
        element: &Element,
        mut transform: Affine,
        depth: usize,
    ) -> Option<()> {
        if depth > 48 || !transform.is_finite() {
            return None;
        }
        self.nodes = self.nodes.checked_sub(1)?;
        let tag: &str = element.local_name();
        if depth > 0 {
            let suppressed = if self.client {
                display_none(element, resolve_style(element)?.as_ref())
            } else {
                hidden(element)
            };
            if suppressed {
                return Some(());
            }
            transform *= local_transform(element, &mut self.bytes)?;
            if !transform.is_finite() {
                return None;
            }
        }
        let value = |name| Some(length(element, name)?.unwrap_or(0.));
        if let Some(shape) = element.downcast::<SVGGeometryElement>() {
            let key = match tag {
                "polygon" | "polyline" => Some("points"),
                "path" => Some("d"),
                _ => None,
            };
            if let Some(key) = key {
                let attr = element
                    .get_attribute_string_ref(&LocalName::from(key))
                    .unwrap_or_default();
                self.bytes = self.bytes.checked_sub(attr.value().as_ref().len())?;
            }
            let mut measurement = Measurement::for_bounds(transform);
            shape.trace_geometry(&mut measurement)?;
            self.segments = self.segments.checked_sub(measurement.lines)?;
            if let Some(bounds) = measurement.bounds() {
                if self.fill {
                    self.include(bounds)?;
                }
                if self.stroke && visible_stroke(element) {
                    let radius = length(element, "stroke-width")?.unwrap_or(1.) / 2.;
                    if radius > 0. {
                        if measurement.lines == 1
                            && let Some((a, b)) = measurement.first_line
                        {
                            self.include(line_stroke(element, transform, a, b, radius)?)?;
                        } else if matches!(tag, "circle" | "ellipse" | "rect") {
                            let [a, b, c, d, _, _] = transform.as_coeffs();
                            let (x, y) = if tag == "rect" {
                                (a.abs() + c.abs(), b.abs() + d.abs())
                            } else {
                                (a.hypot(c), b.hypot(d))
                            };
                            self.include(bounds.inflate(radius * x, radius * y))?;
                        } else if measurement.lines != 0 {
                            return None;
                        }
                    }
                }
            }
            return Some(());
        }
        let node = element.upcast::<Node>();
        match tag {
            "image" | "foreignObject" => {
                let (x, y, w, h) = (value("x")?, value("y")?, value("width")?, value("height")?);
                if w > 0. && h > 0. {
                    self.include(transform.transform_rect_bbox(Rect::new(x, y, x + w, y + h)))?;
                }
            }
            "use" => {
                // Resolve local document fragments only, without network requests.
                let read = |namespace| {
                    element.with_attribute(&namespace, &local_name!("href"), |attr| {
                        let value = attr.value();
                        let href = value.as_ref();
                        (href.len() <= 16_384).then(|| href.to_owned())
                    })
                };
                let href = read(ns!()).or_else(|| read(ns!(xlink))).flatten();
                if let Some(id) = href.as_deref().and_then(|v| v.strip_prefix('#')) {
                    self.bytes = self.bytes.checked_sub(id.len())?;
                    if let Some(target) = element
                        .owner_document()
                        .GetElementById(cx, DOMString::from(id))
                        && target.is::<SVGGraphicsElement>()
                    {
                        let offset = Affine::translate((value("x")?, value("y")?));
                        self.visit(cx, &target, transform * offset, depth + 1)?;
                    }
                }
            }
            "g" | "svg" | "a" | "symbol" | "defs" => {
                if depth > 0 && tag == "svg" {
                    transform *= nested_viewport(element)?;
                }
                for node in node.children() {
                    self.nodes = self.nodes.checked_sub(1)?;
                    let Some(child) = node.downcast::<Element>() else {
                        continue;
                    };
                    if matches!(&**child.local_name(), "defs" | "symbol") {
                        continue;
                    }
                    if child.is::<SVGGraphicsElement>() {
                        self.visit(cx, child, transform, depth + 1)?;
                    }
                }
            }
            "text" | "tspan" => {
                if node.children_count() != 0 && (self.client || !hidden(element)) && self.fill {
                    let text = element
                        .downcast::<super::svgtextcontentelement::SVGTextContentElement>()?;
                    if !self.client {
                        node.owner_window()
                            .layout_reflow(cx, layout_api::QueryMsg::StyleQuery);
                    }
                    let metrics = text.metrics_after_layout(cx.no_gc());
                    self.segments = self.segments.checked_sub(metrics.count)?;
                    for cell in metrics.cells.iter().filter(|cell| cell.rendered) {
                        self.include(transform.transform_rect_bbox(cell.bounds))?;
                    }
                }
            }
            // Unsupported viewport mappings and paint effects
            // cannot be approximated by CSS layout boxes in screen pixels.
            _ => return None,
        }
        Some(())
    }
}

/// Descendants of these containers have no directly rendered CSSOM
/// geometry. Referenced shapes still participate in the using element.
pub(super) fn non_rendering_container(element: &Element) -> bool {
    matches!(
        &**element.local_name(),
        "defs"
            | "symbol"
            | "pattern"
            | "marker"
            | "clipPath"
            | "mask"
            | "filter"
            | "linearGradient"
            | "radialGradient"
            | "metadata"
            | "desc"
            | "title"
            | "script"
            | "style"
            | "view"
    )
}

fn hidden(element: &Element) -> bool {
    use style::properties::{LonghandId, PropertyDeclaration, PropertyDeclarationId};

    // Servo's UA sheet uses "svg > * { display:none }" to keep SVG
    // descendants out of HTML layout. Use the presentation attributes
    // and inline declarations consumed by the SVG image renderer.
    if let Some(declarations) = element.style_attribute().borrow().as_ref() {
        let document = element.owner_document();
        let shared_lock = document.style_shared_author_lock();
        let read_lock = shared_lock.read();
        if let Some((PropertyDeclaration::Display(value), _)) = declarations
            .read_with(&read_lock)
            .get(PropertyDeclarationId::Longhand(LonghandId::Display))
        {
            return value.is_none();
        }
    }
    element
        .with_attribute(&ns!(), &LocalName::from("display"), |a| {
            a.value().as_ref().trim() == "none"
        })
        .unwrap_or(false)
}

fn visible_stroke(element: &Element) -> bool {
    element
        .with_attribute(&ns!(), &LocalName::from("stroke"), |a| {
            a.value().as_ref().trim() != "none"
        })
        .unwrap_or(false)
}

fn line_stroke(element: &Element, transform: Affine, a: Point, b: Point, r: f64) -> Option<Rect> {
    let linecap = element
        .get_attribute_string_ref(&LocalName::from("stroke-linecap"))
        .unwrap_or_default();
    let linecap = linecap.value();
    let v = b - a;
    let len = v.hypot();
    if linecap.as_ref() == "round" {
        let [xx, xy, yx, yy, _, _] = transform.as_coeffs();
        return Some(
            Rect::from_points(transform * a, transform * b)
                .inflate(r * xx.hypot(yx), r * xy.hypot(yy)),
        );
    }
    let along = if len > 0. {
        v * (r / len)
    } else {
        Vec2::new(r, 0.)
    };
    let cap = if linecap.as_ref() == "square" {
        along
    } else {
        Vec2::ZERO
    };
    let normal = if len == 0. && cap == Vec2::ZERO {
        Vec2::ZERO
    } else {
        Vec2::new(-along.y, along.x)
    };
    let start = Rect::from_points(
        transform * (a - cap - normal),
        transform * (a - cap + normal),
    );
    let end = Rect::from_points(
        transform * (b + cap - normal),
        transform * (b + cap + normal),
    );
    Some(start.union(end))
}

impl SVGGraphicsElement {
    /// <https://drafts.csswg.org/cssom-view/#dom-element-getclientrects>
    /// The outer SVG has a CSS box of its own. Its rendered descendants
    /// instead contribute their SVG object bounding box in viewport pixels.
    pub(crate) fn svg_client_rect(&self, cx: &mut JSContext) -> Option<DomRoot<DOMRect>> {
        if !self.is_inline_graphic() {
            return None;
        }
        let rect = self.client_bounds(cx)?;
        Some(DOMRect::new(
            cx,
            &self.global(),
            rect.x0,
            rect.y0,
            rect.width(),
            rect.height(),
        ))
    }

    pub(crate) fn is_inline_graphic(&self) -> bool {
        self.upcast::<Node>()
            .ancestors()
            .next()
            .is_some_and(|parent| parent.is::<SVGElement>())
    }

    fn client_bounds(&self, cx: &mut JSContext) -> Option<Rect> {
        let matrix = self.rendered_screen_transform(cx)?;
        let mut query = BoundsQuery::new(true, false);
        query.client = true;
        query.visit(cx, self.upcast::<Element>(), Affine::IDENTITY, 0)?;
        let rect = matrix.transform_rect_bbox(query.bounds?);
        if !rect.is_finite() {
            return None;
        }
        Some(rect)
    }

    /// The outer SVG owns the layout fragment and the scrolling ancestors.
    /// Retain the target's bounds relative to its content box so nested
    /// scrollers can update the origin without remeasuring the whole shape.
    pub(crate) fn scroll_target(
        &self,
        cx: &mut JSContext,
    ) -> Option<(
        DomRoot<Element>,
        euclid::Rect<Au, CSSPixel>,
        Arc<ComputedValues>,
    )> {
        let rect = self.client_bounds(cx)?;
        let outer = self
            .upcast::<Node>()
            .ancestors()
            .take(128)
            .take_while(|node| node.is::<SVGElement>())
            .last()?;
        let svg = DomRoot::downcast::<SVGSVGElement>(outer)?;
        let outer = DomRoot::upcast::<Element>(svg);
        let origin = outer
            .owner_window()
            .box_area_query_without_reflow(outer.upcast::<Node>(), BoxAreaType::Content, false)?
            .origin;
        let target = euclid::Rect::new(
            euclid::point2(Au::from_f64_px(rect.x0), Au::from_f64_px(rect.y0)),
            euclid::size2(
                Au::from_f64_px(rect.width()),
                Au::from_f64_px(rect.height()),
            ),
        )
        .translate(-origin.to_vector());
        Some((outer, target, resolve_style(self.upcast())?))
    }

    pub(super) fn rendered_screen_transform(&self, cx: &mut JSContext) -> Option<Affine> {
        // The outer SVG query flushes layout. Resolve display only after
        // that query and account for SVG containers that never render.
        let matrix = self.current_affine(cx, true)?;
        for ancestor in self
            .upcast::<Node>()
            .inclusive_ancestors(ShadowIncluding::No)
            .take(128)
        {
            let Some(svg) = ancestor.downcast::<SVGElement>() else {
                break;
            };
            let element = svg.upcast::<Element>();
            if non_rendering_container(element)
                || display_none(element, resolve_style(element)?.as_ref())
            {
                return None;
            }
        }
        Some(matrix)
    }
}

impl SVGGraphicsElementMethods<crate::DomTypeHolder> for SVGGraphicsElement {
    fn GetCTM(&self, cx: &mut JSContext) -> Option<DomRoot<DOMMatrix>> {
        self.current_transform(cx, false)
    }

    fn GetScreenCTM(&self, cx: &mut JSContext) -> Option<DomRoot<DOMMatrix>> {
        self.current_transform(cx, true)
    }

    fn GetBBox(
        &self,
        cx: &mut JSContext,
        options: &SVGBoundingBoxOptions,
    ) -> Fallible<DomRoot<DOMRect>> {
        if options.markers || options.clipped {
            return Err(Error::NotSupported(None));
        }
        let element = self.upcast::<Element>();
        let mut query = BoundsQuery::new(options.fill, options.stroke);
        if options.fill || options.stroke {
            query
                .visit(cx, element, Affine::IDENTITY, 0)
                .ok_or(Error::InvalidState(None))?;
        }
        let rect = query.bounds.unwrap_or(Rect::ZERO);
        Ok(DOMRect::new(
            cx,
            &self.global(),
            rect.x0,
            rect.y0,
            rect.width(),
            rect.height(),
        ))
    }
}
