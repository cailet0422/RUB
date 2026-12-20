/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! CSSOM View range boxes and collapsed carets in a replaced SVG subtree.
use app_units::Au;
use js::context::JSContext;
use kurbo::{Affine, Rect};
use layout_api::CSSPixelRectVec;
use rustc_hash::FxHashMap;
use style::dom::OpaqueNode;

use super::svgelement::SVGElement;
use super::svggraphicselement::SVGGraphicsElement;
use super::svgtextcontentelement::SVGTextContentElement;
use super::svgtextelement::SVGTextElement;
use super::text_metrics::{Cell, MAX_NODES};
use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::root::DomRoot;
use crate::dom::node::Node;
use crate::dom::text::Text;

fn push(rects: &mut CSSPixelRectVec, matrix: Affine, rect: Rect) {
    let r = matrix.transform_rect_bbox(rect);
    if r.is_finite() {
        rects.push(euclid::Rect::new(
            euclid::point2(Au::from_f64_px(r.x0), Au::from_f64_px(r.y0)),
            euclid::size2(Au::from_f64_px(r.width()), Au::from_f64_px(r.height())),
        ));
    }
}

fn adjacent(a: Rect, b: Rect) -> bool {
    let close = |a: f64, b: f64| (a - b).abs() < 1e-7;
    (close(a.y0, b.y0) && close(a.y1, b.y1) && (close(a.x1, b.x0) || close(a.x0, b.x1)))
        || (close(a.x0, b.x0) && close(a.x1, b.x1) && (close(a.y1, b.y0) || close(a.y0, b.y1)))
}

fn collapsed(cells: &[Cell], source: OpaqueNode, offset: u32) -> Option<Rect> {
    let mut previous: Option<&Cell> = None;
    let mut following: Option<&Cell> = None;
    for cell in cells {
        if cell.source_start.0 == source && cell.source_end.0 == source {
            if cell.source_end.1 <= offset {
                if previous.is_none_or(|c| c.source_end.1 < cell.source_end.1) {
                    previous = Some(cell);
                }
            } else if following.is_none_or(|c| c.source_start.1 > cell.source_start.1) {
                following = Some(cell);
            }
        }
    }
    let cell = following.or(previous)?;
    let point = if following.is_some() {
        cell.start
    } else {
        cell.end
    };
    let mut rect = cell.bounds;
    let advance = cell.end - cell.start;
    if advance.x.abs() >= advance.y.abs() {
        rect.x0 = point.x;
        rect.x1 = point.x;
    } else {
        rect.y0 = point.y;
        rect.y1 = point.y;
    }
    Some(rect)
}

impl SVGTextContentElement {
    /// Query only text nodes selected by the existing Range traversal. No
    /// CSS fragments exist for these nodes inside the replaced SVG image.
    pub(crate) fn range_areas(
        cx: &mut JSContext,
        nodes: &[DomRoot<Node>],
        start: (&Node, u32),
        end: (&Node, u32),
    ) -> CSSPixelRectVec {
        let mut rects = Vec::new();
        if nodes.len() > MAX_NODES || !start.0.is_connected() || !end.0.is_connected() {
            return rects;
        }
        let Some(first) = nodes.iter().find(|n| n.is::<Text>()) else {
            return rects;
        };
        if !first
            .ancestors()
            .next()
            .is_some_and(|node| node.is::<SVGElement>())
        {
            return rects;
        }
        let document = start.0.owner_doc();
        let shadow = start.0.containing_shadow_root();
        if document != end.0.owner_doc() || shadow != end.0.containing_shadow_root() {
            return rects;
        }
        let mut selected = FxHashMap::default();
        let mut roots = Vec::new();
        for node in nodes.iter().filter(|node| node.is::<Text>()) {
            if node.owner_doc() != document || node.containing_shadow_root() != shadow {
                return Vec::new();
            }
            let Some(root) = node
                .ancestors()
                .take(64)
                .take_while(|n| n.is::<SVGElement>())
                .find(|n| n.is::<SVGTextElement>())
            else {
                continue;
            };
            if roots.last() != Some(&root) {
                roots.push(root);
            }
            let from = if &**node == start.0 { start.1 } else { 0 };
            let to = if &**node == end.0 { end.1 } else { node.len() };
            selected.insert(node.to_opaque(), from..to);
        }
        let mut remaining = super::text_metrics::MAX_UNITS;
        for root in roots {
            let Some(text) = root.downcast::<Self>() else {
                continue;
            };
            let Some(matrix) = text
                .upcast::<SVGGraphicsElement>()
                .rendered_screen_transform(cx)
            else {
                continue;
            };
            let metrics = text.metrics_after_layout(cx.no_gc());
            let Some(next) = remaining.checked_sub(metrics.count) else {
                break;
            };
            remaining = next;
            if start == end {
                if let Some(rect) = collapsed(&metrics.cells, start.0.to_opaque(), start.1) {
                    push(&mut rects, matrix, rect);
                }
                continue;
            }
            let mut current: Option<(OpaqueNode, Rect)> = None;
            for cell in metrics.cells.iter().filter(|cell| cell.rendered) {
                let (source, from) = cell.source_start;
                let Some(offsets) = selected.get(&source) else {
                    continue;
                };
                if offsets.is_empty()
                    || offsets.end <= from
                    || (cell.source_end.0 == source && offsets.start >= cell.source_end.1)
                {
                    continue;
                }
                // Adjacent cells in a single text run share one rectangle.
                // An explicit x or y discontinuity starts a new fragment.
                if let Some((id, r)) = current {
                    if source == id && adjacent(r, cell.bounds) {
                        current = Some((source, r.union(cell.bounds)));
                        continue;
                    }
                    push(&mut rects, matrix, r);
                }
                current = Some((source, cell.bounds));
            }
            if let Some((_, r)) = current {
                push(&mut rects, matrix, r);
            }
        }
        rects
    }
}
