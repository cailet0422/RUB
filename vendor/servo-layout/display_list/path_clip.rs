/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Resolved CSS clip paths. Rectangles and ellipses stay on WebRender's
//! native path. A curve is shared by the hit tester and its alpha mask.

use std::sync::Arc;

use kurbo::{BezPath, PathEl, Point, Shape};
use malloc_size_of::{MallocSizeOf, MallocSizeOfOps};
use style::values::computed::Length;
use style::values::computed::basic_shape::{BasicShape, PathOrShapeFunction};
use style::values::generics::basic_shape::FillRule;
use webrender_api::units::{LayoutPoint, LayoutRect};

use super::clip::{ClipId, StackingContextTreeClipStore};
use crate::shape_path::{self, Segment};

const MAX_ELEMENTS: usize = 4096;
const MAX_FRAME_ELEMENTS: usize = 65536;

#[derive(Clone, PartialEq)]
pub(super) struct Outline {
    pub(super) path: Arc<BezPath>,
    pub(super) bounds: kurbo::Rect,
    pub(super) even_odd: bool,
}

impl MallocSizeOf for Outline {
    fn size_of(&self, _: &mut MallocSizeOfOps) -> usize {
        std::mem::size_of_val(self.path.elements())
    }
}

fn close(path: &mut BezPath) {
    if !matches!(path.elements().last(), None | Some(PathEl::ClosePath)) {
        path.close_path();
    }
}

impl Outline {
    pub(super) fn resolve(shape: &BasicShape, rect: LayoutRect, zoom: f32, budget: usize) -> Option<Self> {
        let limit = MAX_ELEMENTS.min(budget);
        let mut path = BezPath::new();
        let fill = match shape {
            BasicShape::Polygon(poly) => {
                if poly.coordinates.len() < 3 || poly.coordinates.len() >= limit {
                    return None;
                }
                let (w, h) = (Length::new(rect.width()), Length::new(rect.height()));
                for (i, pair) in poly.coordinates.iter().enumerate() {
                    let p =
                        Point::new(pair.0.resolve(w).px() as f64, pair.1.resolve(h).px() as f64);
                    if i == 0 {
                        path.move_to(p)
                    } else {
                        path.line_to(p)
                    }
                }
                poly.fill
            }
            BasicShape::PathOrShape(value) => {
                shape_path::visit(value, rect, zoom, limit, |_, end, cmd| {
                    if path.elements().len() >= limit {
                        return None;
                    }
                    match cmd {
                        Segment::Move => {
                            // Open subpaths are implicitly closed for filling.
                            close(&mut path);
                            path.move_to(end);
                        }
                        Segment::Line => path.line_to(end),
                        Segment::Quad(q) => path.quad_to(q.p1, q.p2),
                        Segment::Cubic(c) => path.curve_to(c.p1, c.p2, c.p3),
                        Segment::Arc(a) => {
                            if !a.center.is_finite()
                                || !a.radii.is_finite()
                                || !a.sweep_angle.is_finite()
                                || a.radii.x.abs().max(a.radii.y.abs()) > 1.0e9
                            {
                                return None;
                            }
                            for el in a.append_iter(0.01) {
                                if path.elements().len() >= limit {
                                    return None;
                                }
                                path.push(el);
                            }
                        }
                        Segment::Close => close(&mut path),
                    }
                    Some(())
                })?;
                match value {
                    PathOrShapeFunction::Path(p) => p.fill,
                    PathOrShapeFunction::Shape(s) => s.fill,
                }
            }
            _ => return None,
        };
        close(&mut path);
        if path.elements().len() > limit || !path.is_finite() {
            return None;
        }
        let bounds = path.bounding_box();
        if !(bounds.width() > 0. && bounds.height() > 0.)
            || !bounds.is_finite()
            || [bounds.x0, bounds.x1, bounds.y0, bounds.y1]
                .iter()
                .any(|n| n.abs() > 1.0e9)
        {
            return None;
        }
        Some(Self {
            path: Arc::new(path),
            bounds,
            even_odd: fill == FillRule::Evenodd,
        })
    }

    pub(super) fn mask_rect(&self, origin: LayoutPoint) -> LayoutRect {
        let b = self.bounds;
        LayoutRect::new(
            LayoutPoint::new(origin.x + b.x0 as f32, origin.y + b.y0 as f32),
            LayoutPoint::new(origin.x + b.x1 as f32, origin.y + b.y1 as f32),
        )
    }

    pub(super) fn contains(&self, point: LayoutPoint, rect: LayoutRect) -> bool {
        if !rect.contains(point) {
            return false;
        }
        let p = Point::new(
            (point.x - rect.min.x) as f64 + self.bounds.x0,
            (point.y - rect.min.y) as f64 + self.bounds.y0,
        );
        let winding = self.path.winding(p);
        if self.even_odd {
            winding % 2 != 0
        } else {
            winding != 0
        }
    }
}

impl StackingContextTreeClipStore {
    pub(super) fn resolve_path(&self, shape: &BasicShape, rect: LayoutRect, zoom: f32) -> Option<Outline> {
        if self.outlines.len() >= super::path_mask::MAX_KEYS {
            return None;
        }
        Outline::resolve(
            shape,
            rect,
            zoom,
            MAX_FRAME_ELEMENTS.saturating_sub(self.path_elements),
        )
    }

    pub(super) fn remember_path(&mut self, id: ClipId, outline: Outline) {
        self.path_elements += outline.path.elements().len();
        self.outlines.push((id, outline));
    }

    #[inline]
    pub(super) fn path(&self, id: ClipId) -> Option<&Outline> {
        if self.outlines.is_empty() {
            return None;
        }
        let i = self
            .outlines
            .binary_search_by_key(&id.0, |entry| entry.0.0)
            .ok()?;
        Some(&self.outlines[i].1)
    }
}
