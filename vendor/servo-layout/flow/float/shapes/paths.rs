/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Convert path() and shape() into a bounded collection of line segments
//! in the reference box. Subpaths remain separate, so a move never creates
//! an artificial edge between disconnected components.
use kurbo::{ParamCurve, Point};
use style::values::computed::basic_shape::PathOrShapeFunction;
use webrender_api::units::LayoutRect;

use super::{Geometry, MAX_EDGES, MAX_SHAPES, Space};
use crate::shape_path::{self, Segment};

const TOLERANCE: f64 = 0.125;

// For each parameter interval of length 1/n the interpolation error
// is bounded by max ||f''|| / (8 n²). Compute n before allocating.
fn sample(
    curve: &impl ParamCurve,
    second: f64,
    points: &mut Vec<Point>,
    remain: &mut usize,
) -> Option<()> {
    if !second.is_finite() || second < 0.0 {
        return None;
    }
    let count = (second / (8.0 * TOLERANCE)).sqrt().ceil().max(1.0) as usize;
    *remain = remain.checked_sub(count)?;
    for n in 1..count {
        points.push(curve.eval(n as f64 / count as f64));
    }
    Some(())
}

pub(super) fn resolve(
    value: &PathOrShapeFunction,
    space: &Space,
    rect: LayoutRect,
    margin: f32,
    zoom: f32,
) -> Option<Geometry> {
    let mut contours = Vec::new();
    let mut points: Vec<Point> = Vec::new();
    let mut remaining = MAX_EDGES;
    let finish = |points: &mut Vec<Point>, contours: &mut Vec<Vec<super::Point>>| -> Option<()> {
        if points.len() < 3 {
            points.clear();
            return Some(());
        }
        if contours.len() >= MAX_SHAPES {
            return None;
        }
        let mut result = Vec::with_capacity(points.len());
        for p in points.drain(..) {
            let x = rect.min.x + p.x as f32;
            let y = rect.min.y + p.y as f32;
            if !x.is_finite() || !y.is_finite() || x.abs() > 1.0e9 || y.abs() > 1.0e9 {
                return None;
            }
            result.push(space.point(x, y));
        }
        contours.push(result);
        Some(())
    };

    shape_path::visit(value, rect, zoom, MAX_EDGES, |start, end, segment| {
        if matches!(segment, Segment::Move | Segment::Close) {
            finish(&mut points, &mut contours)?;
            if matches!(segment, Segment::Move) {
                remaining = remaining.checked_sub(1)?;
                points.push(end);
            }
            return Some(());
        }
        if points.is_empty() {
            remaining = remaining.checked_sub(1)?;
            points.push(start);
        }
        match segment {
            Segment::Line => remaining = remaining.checked_sub(1)?,
            Segment::Cubic(c) => {
                let m = ((c.p2 - c.p1) - (c.p1 - c.p0))
                    .hypot()
                    .max(((c.p3 - c.p2) - (c.p2 - c.p1)).hypot());
                sample(&c, 6.0 * m, &mut points, &mut remaining)?;
            }
            Segment::Quad(q) => {
                let m = ((q.p2 - q.p1) - (q.p1 - q.p0)).hypot();
                sample(&q, 2.0 * m, &mut points, &mut remaining)?;
            }
            Segment::Arc(a) => {
                let second = a.sweep_angle.powi(2) * a.radii.x.max(a.radii.y);
                sample(&a, second, &mut points, &mut remaining)?;
            }
            Segment::Move | Segment::Close => unreachable!(),
        };
        points.push(end);
        Some(())
    })?;
    finish(&mut points, &mut contours)?;
    Some(Geometry::Paths(contours, margin))
}
