/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::f64::consts::{FRAC_PI_2, PI, TAU};

use kurbo::{Arc, ParamCurve, Point, Vec2};
use style::values::computed::basic_shape::{BasicShape, PathOrShapeFunction};
use style::values::computed::motion::RayFunction;
use style::values::computed::{Length, LengthPercentage, Position};
use style::values::generics::motion::RaySize;
use style::values::generics::position::GenericPositionOrAuto;
use webrender_api::BorderRadius;
use webrender_api::units::{LayoutPoint, LayoutRect, LayoutSize};

use super::distance::{LIMIT, Path};
use crate::display_list::corners;
use crate::display_list::{
    compute_shape_radius_for_circle, compute_shape_radius_for_ellipse, normalize_radii,
};
use crate::shape_path::{self, Segment};

pub(super) fn position(p: &Position, size: LayoutSize) -> Point {
    Point::new(
        p.horizontal.resolve(Length::new(size.width)).px() as f64,
        p.vertical.resolve(Length::new(size.height)).px() as f64,
    )
}

fn resolve_or(value: &GenericPositionOrAuto<Position>, size: LayoutSize, fallback: Point) -> Point {
    match value {
        GenericPositionOrAuto::Auto => fallback,
        GenericPositionOrAuto::Position(pos) => position(pos, size),
    }
}

fn distance(value: &LengthPercentage, basis: f64) -> f64 {
    if let Some(percent) = value.to_percentage() {
        return basis * percent.0 as f64;
    }
    value.resolve(Length::new(basis as f32)).px() as f64
}

/// https://drafts.fxtf.org/motion-1/#valdef-offsetpath-ray
pub(super) fn ray(
    ray: &RayFunction,
    offset: &LengthPercentage,
    size: LayoutSize,
    element: LayoutSize,
    start: Point,
) -> (Point, f64) {
    let origin = resolve_or(&ray.position, size, start);
    // CSS angles start at the top and advance clockwise.
    let angle = ray.angle.radians64() - FRAC_PI_2;
    let direction = Vec2::from_angle(angle);
    let (left, top) = (origin.x, origin.y);
    let right = size.width as f64 - left;
    let bottom = size.height as f64 - top;
    let close_x = left.abs().min(right.abs());
    let far_x = left.abs().max(right.abs());
    let close_y = top.abs().min(bottom.abs());
    let far_y = top.abs().max(bottom.abs());
    let extent = match ray.size {
        RaySize::ClosestSide => close_x.min(close_y),
        RaySize::ClosestCorner => close_x.hypot(close_y),
        RaySize::FarthestSide => far_x.max(far_y),
        RaySize::FarthestCorner => far_x.hypot(far_y),
        RaySize::Sides if left.min(right).min(top).min(bottom) <= 0. => 0.,
        RaySize::Sides => {
            let intersection = |dir: f64, before: f64, after: f64| {
                if dir > 0. {
                    after / dir
                } else if dir < 0. {
                    -before / dir
                } else {
                    f64::INFINITY
                }
            };
            intersection(direction.x, left, right).min(intersection(direction.y, top, bottom))
        }
    };
    let extent = if ray.contain {
        (extent - element.width.max(element.height) as f64 * 0.5).max(0.)
    } else {
        extent
    };
    (origin + direction * distance(offset, extent), angle)
}

fn ellipse(path: &mut Path, center: Point, size: LayoutSize) -> Option<()> {
    if size.width < 0. || size.height < 0. {
        return None;
    }
    path.arc(Arc::new(
        center,
        Vec2::new(size.width as f64, size.height as f64),
        0.,
        TAU,
        0.,
    ))?;
    path.closed = true;
    Some(())
}

/// Start to the right of the upper-left corner and walk clockwise.
pub(super) fn rectangle(
    path: &mut Path,
    rect: LayoutRect,
    mut radii: BorderRadius,
    shapes: corners::Shapes,
) -> Option<()> {
    normalize_radii(&rect, &mut radii);
    let x0 = rect.min.x as f64;
    let y0 = rect.min.y as f64;
    let x1 = rect.max.x as f64;
    let y1 = rect.max.y as f64;
    if x0 > x1 || y0 > y1 {
        return None;
    }
    let start = if shapes[0] >= 12. || radii.top_left.height <= 0. {
        Point::new(x0, y0)
    } else {
        Point::new(x0 + radii.top_left.width as f64, y0)
    };
    path.move_to(start);
    for (at, size, sx, sy, rotation, i) in [
        (Point::new(x1, y0), radii.top_right, -1., 1., -FRAC_PI_2, 1),
        (Point::new(x1, y1), radii.bottom_right, -1., -1., 0., 2),
        (Point::new(x0, y1), radii.bottom_left, 1., -1., FRAC_PI_2, 3),
        (Point::new(x0, y0), radii.top_left, 1., 1., PI, 0),
    ] {
        let k = shapes[i];
        if size.width <= 0. || size.height <= 0. || k >= 12. {
            path.line_to(at)?;
            continue;
        }
        let r = Vec2::new(size.width as f64, size.height as f64);
        let delta = Vec2::new(sx * r.x, sy * r.y);
        let corner_point = |(x, y): (f32, f32)| {
            let (dx, dy) = if i % 2 == 0 { (x, y) } else { (y, x) };
            at + Vec2::new(delta.x * dx as f64, delta.y * dy as f64)
        };
        path.line_to(corner_point((0., 1.)))?;
        match k {
            1. => path.arc(Arc::new(at + delta, r, rotation, FRAC_PI_2, 0.))?,
            -1. => path.arc(Arc::new(at, r, rotation - FRAC_PI_2, -FRAC_PI_2, 0.))?,
            0. => path.line_to(corner_point((1., 0.)))?,
            _ if k <= -12. => {
                path.line_to(at + delta)?;
                path.line_to(corner_point((1., 0.)))?;
            }
            _ => {
                // Match the superellipse used for clipping and hit testing.
                for step in 1..=corners::SEGMENTS {
                    path.line_to(corner_point(corners::sample(k, step)))?;
                }
            }
        }
    }
    path.line_to(start)?;
    path.closed = true;
    Some(())
}

pub(super) fn outline(
    path: &mut Path,
    shape: &BasicShape,
    rect: LayoutRect,
    start: Point,
) -> Option<()> {
    let w = Length::new(rect.width());
    let h = Length::new(rect.height());
    let center = |value: &GenericPositionOrAuto<Position>| {
        let p = resolve_or(value, rect.size(), start);
        LayoutPoint::new(p.x as f32, p.y as f32)
    };
    match shape {
        BasicShape::Circle(circle) => {
            let p = center(&circle.position);
            let r = compute_shape_radius_for_circle(p, &circle.radius, rect.min, rect.max);
            ellipse(
                path,
                Point::new(p.x as f64, p.y as f64),
                LayoutSize::new(r, r),
            )?;
        }
        BasicShape::Ellipse(e) => {
            let p = center(&e.position);
            let r = compute_shape_radius_for_ellipse(
                p,
                (&e.semiaxis_x, &e.semiaxis_y),
                rect.min,
                rect.max,
            );
            ellipse(path, Point::new(p.x as f64, p.y as f64), r)?;
        }
        BasicShape::Polygon(poly) => {
            if poly.coordinates.len() > LIMIT {
                return None;
            }
            let mut points = poly
                .coordinates
                .iter()
                .map(|p| Point::new(p.0.resolve(w).px() as f64, p.1.resolve(h).px() as f64));
            let first = points.next()?;
            path.move_to(first);
            for p in points {
                path.line_to(p)?;
            }
            path.line_to(first)?;
            path.closed = true;
        }
        BasicShape::Rect(inset) => {
            let p = LayoutPoint::new(inset.rect.3.resolve(w).px(), inset.rect.0.resolve(h).px());
            let q = LayoutPoint::new(
                rect.width() - inset.rect.1.resolve(w).px(),
                rect.height() - inset.rect.2.resolve(h).px(),
            );
            let area = LayoutRect::new(p, q);
            let corner = |r: &style::values::computed::BorderCornerRadius| {
                LayoutSize::new(
                    r.0.width.0.resolve(Length::new(area.width().max(0.))).px(),
                    r.0.height
                        .0
                        .resolve(Length::new(area.height().max(0.)))
                        .px(),
                )
            };
            rectangle(
                path,
                area,
                BorderRadius {
                    top_left: corner(&inset.round.top_left),
                    top_right: corner(&inset.round.top_right),
                    bottom_left: corner(&inset.round.bottom_left),
                    bottom_right: corner(&inset.round.bottom_right),
                },
                [1.; 4],
            )?;
        }
        BasicShape::PathOrShape(value) => {
            shape_path::visit(value, rect, LIMIT, |_from, end, command| {
                match command {
                    Segment::Move => path.move_to(end),
                    Segment::Line => path.line_to(end)?,
                    Segment::Quad(q) => path.push(q.into())?,
                    Segment::Cubic(c) => path.push(c.into())?,
                    Segment::Arc(a) => path.arc(a)?,
                    Segment::Close => {
                        path.line_to(end)?;
                        path.closed = true;
                    }
                }
                Some(())
            })?;
        }
    }
    Some(())
}

pub(super) fn is_element_relative(shape: &BasicShape) -> bool {
    matches!(shape, BasicShape::PathOrShape(PathOrShapeFunction::Path(_)))
}

pub(super) fn follow(path: Path, offset: &LengthPercentage) -> Option<(Point, f64)> {
    path.sample(distance(offset, path.length()))
}
