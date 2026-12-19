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
    zoom: f32,
    limit: usize,
    mut emit: impl FnMut(Point, Point, Segment) -> Option<()>,
) -> Option<()> {
    // CSS shape() lengths have already been zoomed by style computation.
    // Literal SVG path data is in unzoomed user units. Apply the scale
    // before accumulating deltas, reflecting controls or constructing arcs.
    let (len, scale) = match value {
        PathOrShapeFunction::Path(path) => (path.commands().len(), zoom as f64),
        PathOrShapeFunction::Shape(shape) => (shape.commands().len(), 1.),
    };
    if len > limit {
        return None;
    }
    let px = |n: f32| n as f64 * scale;
    let w = Length::new(rect.width());
    let h = Length::new(rect.height());
    let pos = |p: &Position| {
        Point::new(
            px(p.horizontal.resolve(w).px()),
            px(p.vertical.resolve(h).px()),
        )
    };
    let axis = |p: &AxisEndPoint, basis: Length, start: f64| match p {
        AxisEndPoint::ToPosition(value) => px(value.resolve(basis).px()),
        AxisEndPoint::ByCoordinate(value) => start + px(value.resolve(basis).px()),
    };
    let mut first = Point::ORIGIN;
    let mut current = Point::ORIGIN;
    let mut cubic: Option<Point> = None;
    let mut quadratic: Option<Point> = None;
    for i in 0..len {
        // Avoid allocating and decoding an entire path on every repaint.
        let converted;
        let command = match value {
            PathOrShapeFunction::Path(path) => {
                converted = ShapeCommand::from(&path.commands()[i]);
                &converted
            }
            PathOrShapeFunction::Shape(shape) => &shape.commands()[i],
        };
        let start = current;
        let endpoint = |p: &CommandEndPoint| match p {
            CommandEndPoint::ToPosition(posn) => pos(posn),
            CommandEndPoint::ByCoordinate(d) => {
                start + Vec2::new(px(d.x.resolve(w).px()), px(d.y.resolve(h).px()))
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
                origin + Vec2::new(px(d.coord.x.resolve(w).px()), px(d.coord.y.resolve(h).px()))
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
                    radii: Vec2::new(px(rx), px(ry)),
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

/// Convert an outline, optionally closing open contours during a fill.
pub(crate) fn append(
    value: &PathOrShapeFunction,
    rect: LayoutRect,
    zoom: f32,
    limit: usize,
    close_contours: bool,
    path: &mut kurbo::BezPath,
) -> Option<()> {
    let close = |path: &mut kurbo::BezPath| {
        if !matches!(
            path.elements().last(),
            None | Some(kurbo::PathEl::ClosePath)
        ) {
            path.close_path();
        }
    };
    visit(value, rect, zoom, limit, |_, end, cmd| {
        if path.elements().len() >= limit {
            return None;
        }
        match cmd {
            Segment::Move => {
                if close_contours {
                    close(path);
                }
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
            Segment::Close => close(path),
        }
        Some(())
    })
}
