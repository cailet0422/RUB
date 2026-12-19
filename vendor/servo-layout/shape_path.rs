/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Resolve CSS path() and shape() commands once, in reference box coordinates.
//! A line, a jump and a subpath closure have different length and fill semantics.
//! Keep the curves intact for consumers that need tangents or distance.

use kurbo::{Arc, CubicBez, Point, QuadBez, SvgArc, Vec2};
use style::values::computed::basic_shape::{
    AxisEndPoint, CommandEndPoint, ControlPoint, PathOrShapeFunction, ShapeCommand,
};
use style::values::computed::{Length, Position};
use style::values::generics::basic_shape::{ArcSize, ArcSweep, ControlReference};
use webrender_api::units::LayoutRect;

pub(crate) enum Segment {
    Move,
    Line,
    Quad(QuadBez),
    Cubic(CubicBez),
    Arc(Arc),
    Close,
}

/// Bound the amount of work before conversion and stream each resolved
/// segment. Consumers can end processing as soon as their budget runs out.
pub(crate) fn visit(
    value: &PathOrShapeFunction,
    rect: LayoutRect,
    limit: usize,
    mut emit: impl FnMut(Point, Point, Segment) -> Option<()>,
) -> Option<()> {
    let converted;
    let commands = match value {
        PathOrShapeFunction::Path(path) => {
            if path.commands().len() > limit {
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
    if commands.len() > limit {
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
    let mut first = Point::ORIGIN;
    let mut current = Point::ORIGIN;
    let mut cubic: Option<Point> = None;
    let mut quadratic: Option<Point> = None;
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
                first = endpoint(point);
                first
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
                emit(current, first, Segment::Close)?;
                current = first;
                continue;
            }
        };
        if !end.is_finite() || end.x.abs() > 1e9 || end.y.abs() > 1e9 {
            return None;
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
                if !p1.is_finite() || !p2.is_finite() {
                    return None;
                }
                emit(
                    start,
                    end,
                    Segment::Cubic(CubicBez::new(start, p1, p2, end)),
                )?;
                cubic = Some(p2);
            }
            ShapeCommand::QuadCurve { .. } | ShapeCommand::SmoothQuad { .. } => {
                let p1 = if let ShapeCommand::QuadCurve { control1, .. } = command {
                    control(control1)
                } else {
                    start + (start - q.unwrap_or(start))
                };
                if !p1.is_finite() {
                    return None;
                }
                emit(start, end, Segment::Quad(QuadBez::new(start, p1, end)))?;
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
                    emit(start, end, Segment::Arc(arc))?;
                } else {
                    emit(start, end, Segment::Line)?;
                }
            }
            ShapeCommand::Move { .. } => emit(start, end, Segment::Move)?,
            _ => emit(start, end, Segment::Line)?,
        }
        current = end;
    }
    Some(())
}
