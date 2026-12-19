/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Convert path() and shape() into a bounded collection of line segments
//! in the reference box. Subpaths remain separate, so a move never creates
//! an artificial edge between disconnected components.
use kurbo::{Arc, CubicBez, ParamCurve, Point, QuadBez, SvgArc, Vec2};
use style::values::computed::basic_shape::{
    AxisEndPoint, CommandEndPoint, ControlPoint, PathOrShapeFunction, ShapeCommand,
};
use style::values::computed::{Length, Position};
use style::values::generics::basic_shape::{ArcSize, ArcSweep, ControlReference};
use webrender_api::units::LayoutRect;

use super::{Geometry, MAX_EDGES, MAX_SHAPES, Space};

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
) -> Option<Geometry> {
    let converted;
    let commands = match value {
        PathOrShapeFunction::Path(path) => {
            if path.commands().len() > MAX_EDGES {
                return None;
            }
            converted = path
                .commands()
                .iter()
                .map(ShapeCommand::from)
                .collect::<Vec<_>>();
            converted.as_slice()
        }
        PathOrShapeFunction::Shape(shape) => shape.commands(),
    };
    if commands.len() > MAX_EDGES {
        return None;
    }
    let w = Length::new(rect.width());
    let h = Length::new(rect.height());
    let pos = |p: &Position| {
        Point::new(
            p.horizontal.resolve(w).px() as f64,
            p.vertical.resolve(h).px() as f64,
        )
    };
    let axis = |p: &AxisEndPoint, basis: Length, start: f64| match p {
        AxisEndPoint::ToPosition(value) => value.resolve(basis).px() as f64,
        AxisEndPoint::ByCoordinate(value) => start + value.resolve(basis).px() as f64,
    };
    let mut contours = Vec::new();
    let mut points: Vec<Point> = Vec::new();
    let mut remaining = MAX_EDGES;
    let mut current = Point::ORIGIN;
    let mut cubic: Option<Point> = None;
    let mut quadratic: Option<Point> = None;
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

    for command in commands {
        let start = current;
        let endpoint = |p: &CommandEndPoint| match p {
            CommandEndPoint::ToPosition(posn) => pos(posn),
            CommandEndPoint::ByCoordinate(d) => {
                start + Vec2::new(d.x.resolve(w).px() as f64, d.y.resolve(h).px() as f64)
            }
        };
        let c = cubic.take();
        let q = quadratic.take();
        let end = match command {
            ShapeCommand::Move { point } => {
                finish(&mut points, &mut contours)?;
                endpoint(point)
            }
            ShapeCommand::Line { point }
            | ShapeCommand::QuadCurve { point, .. }
            | ShapeCommand::CubicCurve { point, .. }
            | ShapeCommand::SmoothCubic { point, .. }
            | ShapeCommand::SmoothQuad { point }
            | ShapeCommand::Arc { point, .. } => endpoint(point),
            ShapeCommand::HLine { x } => Point::new(axis(x, w, start.x), start.y),
            ShapeCommand::VLine { y } => Point::new(start.x, axis(y, h, start.y)),
            ShapeCommand::Close => {
                if let Some(first) = points.first() {
                    current = *first;
                }
                finish(&mut points, &mut contours)?;
                continue;
            }
        };
        if !end.is_finite() || end.x.abs() > 1e9 || end.y.abs() > 1e9 {
            return None;
        }
        if points.is_empty() && !matches!(command, ShapeCommand::Move { .. }) {
            remaining = remaining.checked_sub(1)?;
            points.push(start);
        }
        let control = |p: &ControlPoint| match p {
            ControlPoint::Absolute(posn) => pos(posn),
            ControlPoint::Relative(d) => {
                let origin = match d.reference {
                    ControlReference::Start => start,
                    ControlReference::End => end,
                    ControlReference::Origin => Point::ORIGIN,
                };
                origin
                    + Vec2::new(
                        d.coord.x.resolve(w).px() as f64,
                        d.coord.y.resolve(h).px() as f64,
                    )
            }
        };
        match command {
            ShapeCommand::CubicCurve { control2, .. }
            | ShapeCommand::SmoothCubic { control2, .. } => {
                let p1 = if let ShapeCommand::CubicCurve { control1, .. } = command {
                    control(control1)
                } else {
                    start + (start - c.unwrap_or(start))
                };
                let p2 = control(control2);
                let m = ((p2 - p1) - (p1 - start))
                    .hypot()
                    .max(((end - p2) - (p2 - p1)).hypot());
                sample(
                    &CubicBez::new(start, p1, p2, end),
                    6.0 * m,
                    &mut points,
                    &mut remaining,
                )?;
                cubic = Some(p2);
            }
            ShapeCommand::QuadCurve { .. } | ShapeCommand::SmoothQuad { .. } => {
                let p1 = if let ShapeCommand::QuadCurve { control1, .. } = command {
                    control(control1)
                } else {
                    start + (start - q.unwrap_or(start))
                };
                let m = ((end - p1) - (p1 - start)).hypot();
                sample(
                    &QuadBez::new(start, p1, end),
                    2.0 * m,
                    &mut points,
                    &mut remaining,
                )?;
                quadratic = Some(p1);
            }
            ShapeCommand::Arc {
                radii,
                arc_size,
                arc_sweep,
                rotate,
                ..
            } => {
                let (rx, ry) = if let Some(ry) = radii.ry.as_ref() {
                    (radii.rx.resolve(w).px(), ry.resolve(h).px())
                } else {
                    let r = radii
                        .rx
                        .resolve(Length::new(
                            rect.width().hypot(rect.height()) / std::f32::consts::SQRT_2,
                        ))
                        .px();
                    (r, r)
                };
                if !rx.is_finite() || !ry.is_finite() || !rotate.radians64().is_finite() {
                    return None;
                }
                let svg = SvgArc {
                    from: start,
                    to: end,
                    radii: Vec2::new(rx as f64, ry as f64),
                    x_rotation: rotate.radians64(),
                    large_arc: *arc_size == ArcSize::Large,
                    sweep: *arc_sweep == ArcSweep::Cw,
                };
                if let Some(arc) = Arc::from_svg_arc(&svg) {
                    let second = arc.sweep_angle.powi(2) * arc.radii.x.max(arc.radii.y);
                    sample(&arc, second, &mut points, &mut remaining)?;
                } else {
                    remaining = remaining.checked_sub(1)?;
                }
            }
            _ => remaining = remaining.checked_sub(1)?,
        }
        current = end;
        points.push(end);
    }
    finish(&mut points, &mut contours)?;
    Some(Geometry::Paths(contours, margin))
}
