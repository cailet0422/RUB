/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Inline SVG is painted as one replaced image. For client hit tests and
//! event dispatch, resolve the SVG graphics behind that image in reverse
//! paint order. Never index SVG content loaded through an HTML image URL.
use euclid::Point2D;
use js::context::{JSContext, NoGC};
use kurbo::{Affine, PathEl, Point, Rect, Shape};
use layout_api::BoxAreaType;
use malloc_size_of::{MallocSizeOf, MallocSizeOfOps};
use style::computed_values::pointer_events::T as PointerEvents;
use style::computed_values::visibility::T as Visibility;
use style::properties::ComputedValues;
use style::values::computed::{FillRule, SVGPaintKind};
use style_traits::CSSPixel;

use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::root::{Dom, DomRoot};
use crate::dom::element::Element;
use crate::dom::html::htmlimageelement::HTMLImageElement;
use crate::dom::node::Node;
use crate::dom::svg::coordinates::{local_transform, nested_viewport, viewport};
use crate::dom::svg::hit_test::{Outline, Oval, StrokeOutline, display_none, resolve_style};
use crate::dom::svg::svgelement::SVGElement;
use crate::dom::svg::svggeometryelement::{SVGGeometryElement, length};
use crate::dom::svg::svgsvgelement::SVGSVGElement;
use crate::dom::window::Window;

/// Cache only the most recently queried SVG. The window clears the cache
/// on restyle, and a subtree mutation forces a new snapshot synchronously.
#[derive(JSTraceable, MallocSizeOf)]
pub(crate) struct SVGHitCache {
    root: Dom<Node>,
    version: u64,
    entries: Vec<Hit>,
}

#[derive(JSTraceable, MallocSizeOf)]
struct Hit {
    target: Dom<Node>,
    #[no_trace]
    shape: Target,
}

enum Region {
    Outline(Outline, bool),
    Oval(Oval),
}

struct Target {
    inverse: Affine,
    bounds: Rect,
    bbox: bool,
    region: Option<Region>,
    stroke: Option<StrokeOutline>,
    text: Option<std::rc::Rc<super::text_metrics::Metrics>>,
}

impl MallocSizeOf for Target {
    fn size_of(&self, ops: &mut MallocSizeOfOps) -> usize {
        let text = self
            .text
            .as_ref()
            .filter(|rc| std::rc::Rc::strong_count(rc) == 1)
            .map_or(0, |metrics| metrics.as_ref().size_of(ops));
        self.path_elements() * std::mem::size_of::<PathEl>() + text
    }
}

impl Target {
    fn path_elements(&self) -> usize {
        let fill = match &self.region {
            Some(Region::Outline(p, _)) => p.path.elements().len(),
            _ => 0,
        };
        let stroke = self.stroke.as_ref().map_or(0, |p| p.path.elements().len());
        fill + stroke
    }

    fn contains(&self, p: Point) -> bool {
        let local = self.inverse * p;
        if let Some(Region::Oval(oval)) = &self.region {
            return oval.contains(local);
        }
        if self.bounds.inflate(1e-7, 1e-7).contains(local)
            && (self.bbox
                || self.text.as_ref().is_some_and(|metrics| {
                    metrics.cells.iter().any(|cell| cell.bounds.contains(local))
                })
                || matches!(&self.region, Some(Region::Outline(path,evenodd)) if path.in_fill(*evenodd,local)))
        {
            return true;
        }
        self.stroke
            .as_ref()
            .is_some_and(|stroke| stroke.contains(local))
    }
}

struct Builder<'a> {
    no_gc: &'a NoGC,
    entries: Vec<Hit>,
    nodes: usize,
    bytes: usize,
    segments: usize,
}

struct Policy {
    bbox: bool,
    fill: bool,
    stroke: bool,
}

impl Policy {
    fn new(style: &ComputedValues) -> Self {
        use PointerEvents::*;
        let pe = style.get_inherited_ui().pointer_events;
        let svg = style.get_inherited_svg();
        let visible = style.get_inherited_box().visibility == Visibility::Visible;
        let painted = matches!(pe, Painted) || (visible && matches!(pe, Auto | Visiblepainted));
        let fill = matches!(pe, Fill | All)
            || (visible && matches!(pe, Visiblefill | Visible))
            || (painted && !matches!(svg.fill.kind, SVGPaintKind::None));
        let stroke = matches!(pe, Stroke | All)
            || (visible && matches!(pe, Visiblestroke | Visible))
            || (painted && !matches!(svg.stroke.kind, SVGPaintKind::None));
        Self {
            bbox: pe == BoundingBox,
            fill,
            stroke,
        }
    }
}

impl Builder<'_> {
    fn children(&mut self, node: &Node, parent: Affine, depth: usize) -> Option<Rect> {
        let mut bounds: Option<Rect> = None;
        for child in node.rev_children() {
            if self.nodes == 0 || self.segments == 0 || self.bytes == 0 {
                break;
            }
            self.nodes -= 1;
            let Some(element) = child.downcast::<SVGElement>() else {
                continue;
            };
            if let Some(area) = self.visit(element.upcast(), parent, depth) {
                bounds = Some(bounds.map_or(area, |prev| prev.union(area)));
            }
        }
        bounds
    }

    fn visit(&mut self, element: &Element, parent: Affine, depth: usize) -> Option<Rect> {
        if depth > 64 {
            return None;
        }
        let tag: &str = element.local_name();
        let node = element.upcast::<Node>();
        let geometry = element.downcast::<SVGGeometryElement>();
        if geometry.is_none()
            && !matches!(tag, "svg" | "g" | "a" | "text" | "image" | "foreignObject")
        {
            return None;
        }
        let style = resolve_style(element)?;
        if display_none(element, &style) {
            return None;
        }
        let policy = Policy::new(&style);
        let mut transform = local_transform(element, &mut self.bytes)?;
        if tag == "svg" {
            transform *= nested_viewport(element)?;
        }
        let matrix = parent * transform;
        let inverse = matrix.inverse();
        if !inverse.is_finite() {
            return None;
        }

        let mut text = None;
        let mut region = None;
        let mut stroke = None;
        let mut bbox = policy.bbox;
        let bounds =
            if let Some(oval) = Oval::new(element, Some(&style), policy.fill, policy.stroke) {
                let bounds = oval.bounds();
                if policy.fill || policy.stroke {
                    region = Some(Region::Oval(oval));
                }
                bounds
            } else if let Some(geometry) = geometry {
                let key = if tag == "path" { "d" } else { "points" };
                if matches!(tag, "path" | "polygon" | "polyline")
                    && let Some(attr) =
                        element.get_attribute_string_ref(&html5ever::LocalName::from(key))
                {
                    self.bytes = self.bytes.saturating_sub(attr.value().as_ref().len());
                    if self.bytes == 0 {
                        return None;
                    }
                }
                let outline = Outline::new(geometry)?;
                let bounds = outline.path.bounding_box();
                if policy.stroke {
                    stroke = outline.stroke_outline(element, Some(&style));
                }
                if policy.fill && tag != "line" {
                    region = Some(Region::Outline(
                        outline,
                        style.get_inherited_svg().fill_rule == FillRule::Evenodd,
                    ));
                }
                bounds
            } else if tag == "text" {
                let label =
                    element.downcast::<super::svgtextcontentelement::SVGTextContentElement>()?;
                let metrics = label.metrics_after_layout(self.no_gc);
                self.segments = self.segments.saturating_sub(metrics.count);
                let bounds = metrics.bounds()?;
                if policy.fill || policy.stroke {
                    text = Some(metrics);
                }
                bounds
            } else if matches!(tag, "image" | "foreignObject") {
                bbox |= policy.fill || policy.stroke;
                let x = length(element, "x")?.unwrap_or(0.);
                let y = length(element, "y")?.unwrap_or(0.);
                let width = length(element, "width")??;
                let height = length(element, "height")??;
                if width <= 0. || height <= 0. {
                    return None;
                }
                Rect::new(x, y, x + width, y + height)
            } else {
                self.children(node, matrix, depth + 1)?
            };
        if !bounds.is_finite() {
            return None;
        }
        if bbox || region.is_some() || stroke.is_some() || text.is_some() {
            let shape = Target {
                inverse,
                bounds,
                bbox,
                text,
                region,
                stroke,
            };
            self.segments = self.segments.saturating_sub(shape.path_elements());
            if self.segments != 0 {
                self.entries.push(Hit {
                    target: Dom::from_ref(node),
                    shape,
                });
            }
        }
        Some(transform.transform_rect_bbox(bounds))
    }
}

impl SVGHitCache {
    fn build(window: &Window, node: &Node, no_gc: &NoGC) -> Self {
        let mut builder = Builder {
            no_gc,
            entries: Vec::new(),
            nodes: 2048,
            bytes: 1024 * 1024,
            segments: 65536,
        };
        if let Some(matrix) = Self::projection(window, node, &mut builder.bytes) {
            builder.children(node, matrix, 1);
        }
        Self {
            root: Dom::from_ref(node),
            version: node.inclusive_descendants_version(),
            entries: builder.entries,
        }
    }

    fn projection(window: &Window, node: &Node, bytes: &mut usize) -> Option<Affine> {
        let element = node.downcast::<Element>()?;
        let content = window.box_area_query_without_reflow(node, BoxAreaType::Content, true)?;
        let border = window.box_area_query_without_reflow(node, BoxAreaType::Border, true)?;
        let origin = content.origin - border.origin;
        let zoom = f64::from(
            window
                .layout()
                .query_current_css_zoom(node.to_trusted_node_address()),
        );
        let root = viewport(
            element,
            content.size.width.to_f64_px() / zoom,
            content.size.height.to_f64_px() / zoom,
        )?;
        Some(
            Affine::translate((origin.x.to_f64_px(), origin.y.to_f64_px()))
                * Affine::scale(zoom)
                * local_transform(element, bytes)?
                * root,
        )
    }
}

impl Window {
    pub(crate) fn visit_svg_hits(
        &self,
        no_gc: &NoGC,
        root: &Node,
        point: Point2D<f32, CSSPixel>,
        mut visit: impl FnMut(&Node) -> bool,
    ) {
        if !root.is::<SVGSVGElement>() {
            return;
        }
        let stale = self.svg_hit_cache().borrow().as_ref().is_none_or(|cache| {
            &*cache.root != root || cache.version != root.inclusive_descendants_version()
        });
        if stale {
            let cache = SVGHitCache::build(self, root, no_gc);
            *self.svg_hit_cache().borrow_mut() = Some(Box::new(cache));
        }
        let p = Point::new(f64::from(point.x), f64::from(point.y));
        if let Some(cache) = self.svg_hit_cache().borrow().as_ref() {
            for entry in &cache.entries {
                if entry.shape.contains(p) && visit(&entry.target) {
                    break;
                }
            }
        }
    }

    pub(crate) fn refine_hit_target(
        &self,
        cx: &mut JSContext,
        node: DomRoot<Node>,
        point: Point2D<f32, CSSPixel>,
    ) -> DomRoot<Node> {
        if !node.is::<SVGSVGElement>() {
            return HTMLImageElement::map_hit_target(cx, node, point);
        }
        let mut target = None;
        self.visit_svg_hits(cx.no_gc(), &node, point, |element| {
            target = Some(DomRoot::from_ref(element));
            true
        });
        target.unwrap_or(node)
    }
}
