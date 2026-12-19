/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! CSS Shapes Level 1. Float placement, clearance and independent formatting
//! contexts see the original rectangular bands. Only inline lines wrap around
//! the shape. A second persistent band tree shares all ordinary floats up to
//! the first shape. No shape storage is allocated on the ordinary path.

use super::{FloatBandTree, FloatContext, FloatSide, PlacementAmongFloats, PlacementInfo};
use crate::display_list::{
    ToWebRender, compute_margin_box_radius, compute_shape_radius_for_circle,
    compute_shape_radius_for_ellipse, normalize_radii, offset_radii,
};
use crate::fragment_tree::BoxFragment;
use crate::geom::{LogicalRect, LogicalVec2};
use crate::style_ext::PaddingBorderMargin;
use app_units::Au;
use layout_api::WritingModeExt;
use style::logical_geometry::WritingMode;
use style::values::computed::basic_shape::{BasicShape, ShapeOutside};
use style::values::computed::{Length, Position};
use style::values::generics::basic_shape::ShapeBox;
use style::values::generics::position::GenericPositionOrAuto;
use webrender_api::BorderRadius;
use webrender_api::units::{LayoutPoint, LayoutRect, LayoutSize};

mod paths;

// Bound geometry work per line and per formatting context independently of
// the coordinates, including huge floats, zoom, and adversarial polygons.
const MAX_SHAPES: usize = 64;
const MAX_EDGES: usize = 512;
const MAX_SEARCH: usize = 64;

#[derive(Clone, Debug)]
pub(super) struct Exclusions {
    pub(super) plain: FloatBandTree,
    curves: Vec<Shape>,
    edges: usize,
}

impl Exclusions {
    pub(super) fn new(plain: FloatBandTree) -> Self {
        Self {
            plain,
            curves: Vec::new(),
            edges: 0,
        }
    }

    pub(super) fn push(&mut self, shape: Shape) -> bool {
        let count = match &shape.geometry {
            Geometry::Polygon(points, _) => points.len(),
            Geometry::Paths(contours, _) => contours.iter().map(Vec::len).sum(),
            _ => 1,
        };
        if self.curves.len() >= MAX_SHAPES || self.edges + count > MAX_EDGES {
            return false;
        }
        self.edges += count;
        self.curves.push(shape);
        true
    }
}

// All geometry is local to the float margin box with x increasing away
// from the floated edge, y increasing in block progression order.
#[derive(Clone, Debug)]
pub(super) struct Shape {
    edge: Au,
    top: Au,
    bottom: Au,
    width: Au,
    side: FloatSide,
    geometry: Geometry,
}

type Point = (f32, f32);

#[derive(Clone, Debug)]
enum Geometry {
    Empty,
    Rounded {
        right: f32,
        top: f32,
        bottom: f32,
        start: (f32, f32, f32),
        end: (f32, f32, f32),
    },
    Polygon(Vec<Point>, f32),
    Paths(Vec<Vec<Point>>, f32),
}

struct Space {
    size: LayoutSize,
    vertical: bool,
    flip_inline: bool,
    flip_block: bool,
}

impl Space {
    fn orient(&self, x: f32, y: f32) -> Point {
        if self.vertical { (y, x) } else { (x, y) }
    }

    fn point(&self, x: f32, y: f32) -> Point {
        let (w, h) = self.orient(self.size.width, self.size.height);
        let (i, b) = self.orient(x, y);
        (
            if self.flip_inline { w - i } else { i },
            if self.flip_block { h - b } else { b },
        )
    }

    fn rounded(
        &self,
        rect: LayoutRect,
        mut radii: BorderRadius,
        margin: f32,
        shapes: [f32; 4],
    ) -> Geometry {
        if rect.width() <= 0.0 || rect.height() <= 0.0 {
            return Geometry::Empty;
        }
        normalize_radii(&rect, &mut radii);
        let a = self.point(rect.min.x, rect.min.y);
        let b = self.point(rect.max.x, rect.max.y);
        let right = a.0.max(b.0);
        let top = a.1.min(b.1);
        let bottom = a.1.max(b.1);
        let mut start = (margin, margin, 1.0);
        let mut end = start;
        for ((x, y, r), k) in [
            (rect.min.x, rect.min.y, radii.top_left),
            (rect.max.x, rect.min.y, radii.top_right),
            (rect.max.x, rect.max.y, radii.bottom_right),
            (rect.min.x, rect.max.y, radii.bottom_left),
        ]
        .into_iter()
        .zip(shapes)
        {
            let (i, j) = self.point(x, y);
            if i != right || r.width <= 0.0 || r.height <= 0.0 {
                continue;
            }
            let (rx, ry) = self.orient(r.width + margin, r.height + margin);
            let radius = (rx, ry, k);
            if j == top {
                start = radius
            } else {
                end = radius
            }
        }
        Geometry::Rounded {
            right: right + margin,
            top: top - margin,
            bottom: bottom + margin,
            start,
            end,
        }
    }

    fn ellipse(&self, center: LayoutPoint, radius: LayoutSize, margin: f32) -> Geometry {
        if radius.width <= 0.0 || radius.height <= 0.0 {
            return Geometry::Empty;
        }
        let (x, y) = self.point(center.x, center.y);
        let (rx, ry) = self.orient(radius.width + margin, radius.height + margin);
        Geometry::Rounded {
            right: x + rx,
            top: y - ry,
            bottom: y + ry,
            start: (rx, ry, 1.0),
            end: (rx, ry, 1.0),
        }
    }
}

impl Shape {
    pub(super) fn resolve(
        fragment: &BoxFragment,
        value: &ShapeOutside,
        mode: WritingMode,
        info: &PlacementInfo,
        origin: LogicalVec2<Au>,
        margin: f32,
    ) -> Option<Self> {
        let (basic, reference) = match value {
            ShapeOutside::Shape(shape, reference) => (Some(shape.as_ref()), *reference),
            ShapeOutside::Box(reference) => (None, *reference),
            // URL and gradient alpha require an origin-clean image pipeline.
            // The fallback is the normal rectangular float, with no image read.
            ShapeOutside::Image(_) | ShapeOutside::None => return None,
        };
        let outer = fragment.margin_rect();
        if outer.size.width <= Au(0) || outer.size.height <= Au(0) {
            return None;
        }
        let space = Space {
            size: outer.size.to_webrender(),
            vertical: mode.is_vertical(),
            flip_inline: mode.is_inline_flipped() ^ (info.side == FloatSide::InlineEnd),
            flip_block: mode.is_block_flipped(),
        };
        let physical = match reference {
            ShapeBox::MarginBox => outer,
            ShapeBox::BorderBox => fragment.border_rect(),
            ShapeBox::PaddingBox => fragment.padding_rect(),
            ShapeBox::ContentBox => fragment.content_rect(),
        };
        let rect = physical.translate(-outer.origin.to_vector()).to_webrender();
        let w = Length::new(rect.width());
        let h = Length::new(rect.height());
        let center = |position: &GenericPositionOrAuto<Position>| {
            let p = match position {
                GenericPositionOrAuto::Auto => Position::center(),
                GenericPositionOrAuto::Position(p) => p.clone(),
            };
            LayoutPoint::new(
                rect.min.x + p.horizontal.resolve(w).px(),
                rect.min.y + p.vertical.resolve(h).px(),
            )
        };
        let geometry = match basic {
            None => {
                let radius = fragment.border_radius();
                let radii = match reference {
                    ShapeBox::MarginBox => compute_margin_box_radius(radius, rect.size(), fragment),
                    ShapeBox::BorderBox => radius,
                    ShapeBox::PaddingBox => offset_radii(radius, -fragment.border().to_webrender()),
                    ShapeBox::ContentBox => offset_radii(
                        radius,
                        -(fragment.border() + fragment.padding()).to_webrender(),
                    ),
                };
                let style = fragment.style();
                let border = style.get_border();
                let corners = [
                    border.corner_top_left_shape.k,
                    border.corner_top_right_shape.k,
                    border.corner_bottom_right_shape.k,
                    border.corner_bottom_left_shape.k,
                ];
                space.rounded(rect, radii, margin, corners)
            }
            Some(BasicShape::Circle(circle)) => {
                let p = center(&circle.position);
                let r = compute_shape_radius_for_circle(p, &circle.radius, rect.min, rect.max);
                space.ellipse(p, LayoutSize::new(r, r), margin)
            }
            Some(BasicShape::Ellipse(ellipse)) => {
                let p = center(&ellipse.position);
                let r = compute_shape_radius_for_ellipse(
                    p,
                    (&ellipse.semiaxis_x, &ellipse.semiaxis_y),
                    rect.min,
                    rect.max,
                );
                space.ellipse(p, r, margin)
            }
            Some(BasicShape::Rect(inset)) => {
                let p = LayoutPoint::new(
                    rect.min.x + inset.rect.3.resolve(w).px(),
                    rect.min.y + inset.rect.0.resolve(h).px(),
                );
                let q = LayoutPoint::new(
                    rect.max.x - inset.rect.1.resolve(w).px(),
                    rect.max.y - inset.rect.2.resolve(h).px(),
                );
                let area = LayoutRect::new(p, q);
                let corner = |r: &style::values::computed::BorderCornerRadius| {
                    LayoutSize::new(
                        r.0.width.0.resolve(Length::new(area.width().max(0.0))).px(),
                        r.0.height
                            .0
                            .resolve(Length::new(area.height().max(0.0)))
                            .px(),
                    )
                };
                let radii = BorderRadius {
                    top_left: corner(&inset.round.top_left),
                    top_right: corner(&inset.round.top_right),
                    bottom_right: corner(&inset.round.bottom_right),
                    bottom_left: corner(&inset.round.bottom_left),
                };
                space.rounded(area, radii, margin, [1.0; 4])
            }
            Some(BasicShape::Polygon(polygon)) => {
                if polygon.coordinates.len() > MAX_EDGES {
                    return None;
                }
                let points = polygon
                    .coordinates
                    .iter()
                    .map(|p| {
                        space.point(
                            rect.min.x + p.0.resolve(w).px(),
                            rect.min.y + p.1.resolve(h).px(),
                        )
                    })
                    .collect();
                Geometry::Polygon(points, margin)
            }
            Some(BasicShape::PathOrShape(path)) => {
                paths::resolve(path, &space, rect, margin, fragment.style().effective_zoom.value())?
            }
        };
        let edge = if info.side == FloatSide::InlineEnd {
            origin.inline + info.size.inline
        } else {
            origin.inline
        };
        Some(Self {
            edge,
            top: origin.block,
            bottom: origin.block + info.size.block,
            width: info.size.inline,
            side: info.side,
            geometry,
        })
    }

    fn extent(&self, y: Au, height: Au) -> Option<Au> {
        if y >= self.bottom || y + height <= self.top {
            return None;
        }
        let lo = (y.max(self.top) - self.top).to_f32_px();
        let hi = ((y + height).min(self.bottom) - self.top).to_f32_px();
        let x = match &self.geometry {
            Geometry::Empty => return None,
            Geometry::Rounded {
                right,
                top,
                bottom,
                start,
                end,
            } => {
                if lo >= *bottom || hi <= *top {
                    return None;
                }
                // Analytic superellipse intersection with the closest strip edge.
                // Negative K mirrors a convex corner about the diagonal.
                let cut = |(rx, ry, k): (f32, f32, f32), distance: f32| {
                    if ry <= 0.0 || distance >= ry || k >= 12.0 {
                        return 0.0;
                    }
                    if k <= -12.0 {
                        return rx;
                    }
                    let y = (distance / ry).clamp(0.0, 1.0);
                    if k == 0.0 {
                        return rx * (1.0 - y);
                    }
                    let d = if k < 0.0 { y } else { 1.0 - y };
                    let curve = if k.abs() == 1.0 {
                        (1.0 - d * d).sqrt()
                    } else {
                        let exponent = k.abs().exp2();
                        (1.0 - d.powf(exponent)).powf(1.0 / exponent)
                    };
                    if k < 0.0 {
                        rx * curve
                    } else {
                        rx * (1.0 - curve)
                    }
                };
                right - cut(*start, hi - top).max(cut(*end, bottom - lo))
            }
            Geometry::Polygon(points, margin) => polygon_extent(points, *margin, lo, hi),
            Geometry::Paths(contours, margin) => contours
                .iter()
                .map(|points| polygon_extent(points, *margin, lo, hi))
                .fold(0.0, f32::max),
        };
        if !(x > 0.0) {
            return None;
        }
        Some(Au::from_f32_px(x).min(self.width))
    }
}

// Extreme x of a polygon clipped by a line strip. shape-margin adds the
// outward parallel of each edge and a disk at every vertex.
fn polygon_extent(points: &[Point], margin: f32, lo: f32, hi: f32) -> f32 {
    if points.len() < 3 {
        return 0.0;
    }
    let mut x = 0.0f32;
    let (mut ax, mut ay) = points[points.len() - 1];
    let (mut top, mut bottom) = (ay, ay);
    for &(bx, by) in points {
        top = top.min(by);
        bottom = bottom.max(by);
        let d = (lo - by).max(by - hi).max(0.0);
        if d <= margin {
            x = x.max(bx + (margin * margin - d * d).max(0.0).sqrt());
        }
        let (dx, dy) = (bx - ax, by - ay);
        if dy != 0.0 {
            let m = margin * dy.signum() / dx.hypot(dy);
            let (ox, oy) = (dy * m, -dx * m);
            let min_y = (ay.min(by) + oy).max(lo);
            let max_y = (ay.max(by) + oy).min(hi);
            if min_y <= max_y {
                let y = if dx * dy > 0.0 { max_y } else { min_y };
                x = x.max(ax + ox + dx * ((y - oy - ay) / dy).clamp(0.0, 1.0));
            }
        }
        ax = bx;
        ay = by;
    }
    // A strip merely touching the top or bottom of a contour has no
    // intersection with its interior. Test each subpath independently.
    if top - margin >= hi || bottom + margin <= lo {
        return 0.0;
    }
    x
}

impl FloatContext {
    pub(crate) fn place_line(&self, ceiling: Au, size: LogicalVec2<Au>) -> LogicalRect<Au> {
        let Some(shapes) = self.shapes.as_ref() else {
            return PlacementAmongFloats::new(self, ceiling, size, &PaddingBorderMargin::zero())
                .place();
        };
        let mut y = ceiling;
        let height = size.block.max(Au(1));
        for _ in 0..MAX_SEARCH {
            let mut line = PlacementAmongFloats::using_bands(
                self,
                &shapes.plain,
                y,
                size,
                &PaddingBorderMargin::zero(),
            )
            .place();
            y = line.start_corner.block;
            let mut start = line.start_corner.inline;
            let mut end = start + line.size.inline;
            let mut next = None;
            for shape in &shapes.curves {
                if let Some(amount) = shape.extent(y, height) {
                    match shape.side {
                        FloatSide::InlineStart => start = start.max(shape.edge + amount),
                        FloatSide::InlineEnd => end = end.min(shape.edge - amount),
                    }
                    next = Some(next.map_or(shape.bottom, |v: Au| v.min(shape.bottom)));
                }
            }
            if end - start >= size.inline {
                line.start_corner.inline = start;
                line.size.inline = end - start;
                // A taller line must recompute the curve intersection.
                line.size.block = height;
                return line;
            }
            let Some(bottom) = next else { break };
            y = (y + height.max(Au::from_px(1))).min(bottom);
        }
        // Large unbreakable runs and adversarial shapes remain bounded.
        // The margin-box placement is always conservative.
        PlacementAmongFloats::new(self, y, size, &PaddingBorderMargin::zero()).place()
    }
}
