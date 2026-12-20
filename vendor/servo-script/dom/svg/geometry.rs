/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// https://svgwg.org/svg2-draft/types.html#InterfaceSVGGeometryElement
// Stream geometry in local user units. Avoid retaining a second path in
// every SVG element or forcing layout to measure a disconnected path.
use std::f64::consts::{FRAC_PI_2, PI, TAU};

use kurbo::{Affine, Arc, BezPath, CubicBez, ParamCurve, PathEl, Point, Rect, Shape, SvgArc, Vec2};
use svgtypes::{PathParser, PathSegment, PointsParser};

const MAX_BYTES: usize = 1024 * 1024;
const MAX_COMMANDS: usize = 16_384;
const MAX_LINES: usize = 65_536;
const MAX_COORD: f64 = 100_000_000.0;

pub(super) struct Measurement {
    pub(super) length: f64,
    current: Option<Point>,
    requested: f64,
    sample: Option<Point>,
    pub(super) lines: usize,
    transform: Option<Affine>,
    outline: Option<Box<BezPath>>,
    bounds: Option<Rect>,
    pub(super) first_line: Option<(Point, Point)>,
}

fn checked(p: Point) -> Option<Point> {
    (p.x.abs() <= MAX_COORD && p.y.abs() <= MAX_COORD).then_some(p)
}

impl Measurement {
    pub(super) fn new(requested: f64) -> Self {
        Self {
            length: 0.,
            current: None,
            requested: requested.max(0.),
            sample: None,
            lines: 0,
            transform: None,
            outline: None,
            bounds: None,
            first_line: None,
        }
    }

    /// Only point containment needs a stored contour. Reuse the same
    /// bounded subdivision and attribute parsing as the length queries.
    pub(super) fn for_outline() -> Self {
        Self {
            outline: Some(Box::default()),
            ..Self::new(f64::INFINITY)
        }
    }

    pub(super) fn into_outline(self) -> Option<BezPath> {
        self.outline.map(|path| *path)
    }

    pub(super) fn for_bounds(transform: Affine) -> Self {
        Self {
            transform: Some(transform),
            ..Self::new(f64::INFINITY)
        }
    }

    pub(super) fn bounds(&self) -> Option<Rect> {
        self.bounds.or_else(|| {
            let p = self.transform? * self.current?;
            Some(Rect::from_points(p, p))
        })
    }

    fn include(&mut self, r: Rect) -> Option<()> {
        if !r.is_finite() {
            return None;
        }
        self.bounds = Some(self.bounds.map_or(r, |prev| prev.union(r)));
        Some(())
    }

    pub(super) fn point(&self) -> Option<Point> {
        self.sample.or(self.current)
    }

    fn move_to(&mut self, to: Point) -> Option<()> {
        self.current = Some(checked(to)?);
        if let Some(path) = &mut self.outline {
            path.move_to(to);
        }
        Some(())
    }

    fn line(&mut self, to: Point) -> Option<()> {
        checked(to)?;
        let from = self.current?;
        self.lines += 1;
        if self.lines > MAX_LINES {
            return None;
        }
        if let Some(matrix) = self.transform {
            if self.lines == 1 {
                self.first_line = Some((from, to));
            }
            self.include(Rect::from_points(matrix * from, matrix * to))?;
            self.current = Some(to);
            return Some(());
        }
        if let Some(path) = &mut self.outline {
            path.line_to(to);
        }
        let len = from.distance(to);
        self.length += len;
        if self.sample.is_none() && len > 0. {
            if self.requested <= len {
                self.sample = Some(from.lerp(to, self.requested / len));
            }
            self.requested -= len;
        }
        self.current = Some(to);
        Some(())
    }

    fn close(&mut self, start: Point) -> Option<()> {
        // A closed subpath joins the last and first segments. An open
        // subpath that happens to end at its start still has two caps.
        self.line(start)?;
        if let Some(path) = &mut self.outline {
            path.close_path();
        }
        Some(())
    }

    fn curve(&mut self, p1: Point, p2: Point, to: Point) -> Option<()> {
        let c = CubicBez::new(self.current?, checked(p1)?, checked(p2)?, checked(to)?);
        if let Some(matrix) = self.transform {
            // Transform the curve before finding its extrema. Transforming
            // the four corners of its AABB would overestimate a rotated path.
            self.lines += 1;
            if self.lines > MAX_LINES {
                return None;
            }
            self.include((matrix * c).bounding_box())?;
            self.current = Some(to);
            return Some(());
        }
        self.flatten(c, 0)
    }

    // Bound both stack depth and the total number of line segments. A
    // control polygon bounds a Bezier's length from above, its chord from
    // below. Keep the midpoint of a nearly straight segment on the chord.
    fn flatten(&mut self, curve: CubicBez, depth: u8) -> Option<()> {
        let CubicBez { p0, p1, p2, p3 } = curve;
        let chord = p0.distance(p3);
        let upper = p0.distance(p1) + p1.distance(p2) + p2.distance(p3);
        if upper - chord <= 0.00001 {
            return self.line(p3);
        }
        if depth >= 14 {
            return None;
        }
        let (left, right) = curve.subdivide();
        self.flatten(left, depth + 1)?;
        self.flatten(right, depth + 1)
    }

    fn arc(&mut self, arc: Arc) -> Option<()> {
        // Validate corrected as well as user-provided radii before
        // subdivision. Feed the iterator directly to the shared line budget.
        checked(arc.center)?;
        checked(arc.radii.to_point())?;
        if !arc.start_angle.is_finite() || !arc.sweep_angle.is_finite() {
            return None;
        }
        for segment in arc.append_iter(0.001) {
            let PathEl::CurveTo(p1, p2, to) = segment else {
                return None;
            };
            self.curve(p1, p2, to)?;
        }
        Some(())
    }

    // Invalid path data draws up to the last complete command. Keep that
    // same prefix for DOM queries. Resource-limit failures are distinct.
    pub(super) fn path(&mut self, data: &str) -> Option<()> {
        if data.len() > MAX_BYTES {
            return None;
        }
        let mut start = Point::ORIGIN;
        let mut cubic = None;
        let mut quad = None;
        for (i, command) in PathParser::from(data).map_while(Result::ok).enumerate() {
            if i >= MAX_COMMANDS {
                return None;
            }
            let from = self.current.unwrap_or_default();
            let offset = if command.is_abs() {
                Vec2::ZERO
            } else {
                from.to_vec2()
            };
            let at = |x, y| Point::new(x, y) + offset;
            let reflect = |p: Option<Point>| from + (from - p.unwrap_or(from));
            let prev_cubic = cubic.take();
            let prev_quad = quad.take();
            match command {
                PathSegment::MoveTo { x, y, .. } => {
                    start = at(x, y);
                    self.move_to(start)?;
                }
                PathSegment::LineTo { x, y, .. } => self.line(at(x, y))?,
                PathSegment::HorizontalLineTo { x, .. } => {
                    self.line(Point::new(x + offset.x, from.y))?
                }
                PathSegment::VerticalLineTo { y, .. } => {
                    self.line(Point::new(from.x, y + offset.y))?
                }
                PathSegment::CurveTo { x2, y2, x, y, .. }
                | PathSegment::SmoothCurveTo { x2, y2, x, y, .. } => {
                    let p1 = match command {
                        PathSegment::CurveTo { x1, y1, .. } => at(x1, y1),
                        _ => reflect(prev_cubic),
                    };
                    let p2 = at(x2, y2);
                    self.curve(p1, p2, at(x, y))?;
                    cubic = Some(p2);
                }
                PathSegment::Quadratic { x, y, .. } | PathSegment::SmoothQuadratic { x, y, .. } => {
                    let p = match command {
                        PathSegment::Quadratic { x1, y1, .. } => at(x1, y1),
                        _ => reflect(prev_quad),
                    };
                    let to = at(x, y);
                    self.curve(from.lerp(p, 2. / 3.), to.lerp(p, 2. / 3.), to)?;
                    quad = Some(checked(p)?);
                }
                PathSegment::EllipticalArc {
                    rx,
                    ry,
                    x_axis_rotation,
                    large_arc,
                    sweep,
                    x,
                    y,
                    ..
                } => {
                    let to = checked(at(x, y))?;
                    let radii = checked(Point::new(rx.abs(), ry.abs()))?.to_vec2();
                    let svg = SvgArc {
                        from,
                        to,
                        radii,
                        x_rotation: x_axis_rotation.to_radians(),
                        large_arc,
                        sweep,
                    };
                    if radii.x.min(radii.y) > 1e-8
                        && from.distance(to) > 1e-8
                        && let Some(arc) = Arc::from_svg_arc(&svg)
                    {
                        self.arc(arc)?;
                        self.current = Some(to);
                    } else {
                        self.line(to)?;
                    }
                }
                PathSegment::ClosePath { .. } => self.close(start)?,
            }
        }
        Some(())
    }

    pub(super) fn points(&mut self, data: &str, close: bool) -> Option<()> {
        if data.len() > MAX_BYTES {
            return None;
        }
        let mut pairs = PointsParser::from(data);
        let Some((x, y)) = pairs.next() else {
            return Some(());
        };
        let start = Point::new(x, y);
        self.move_to(start)?;
        for (i, (x, y)) in pairs.enumerate() {
            if i >= MAX_COMMANDS {
                return None;
            }
            self.line(Point::new(x, y))?;
        }
        if close {
            self.close(start)?;
        }
        Some(())
    }

    // The getter returns None for unsupported units, Some(None) for auto
    // or missing values. Rounded corners share an omitted partner's radius.
    pub(super) fn shape(
        &mut self,
        tag: &str,
        attr: impl Fn(&str) -> Option<Option<f64>>,
    ) -> Option<()> {
        let value = |key| Some(attr(key)?.unwrap_or(0.));
        let radii = || {
            let x = attr("rx")?.filter(|v| *v >= 0.);
            let y = attr("ry")?.filter(|v| *v >= 0.);
            Some((x.or(y).unwrap_or(0.), y.or(x).unwrap_or(0.)))
        };
        match tag {
            "line" => {
                self.move_to(Point::new(value("x1")?, value("y1")?))?;
                self.line(Point::new(value("x2")?, value("y2")?))?;
            }
            "circle" | "ellipse" => {
                let (rx, ry) = if tag == "circle" {
                    let r = value("r")?;
                    (r, r)
                } else {
                    radii()?
                };
                if rx <= 0. || ry <= 0. {
                    return Some(());
                }
                let (x, y) = (value("cx")?, value("cy")?);
                self.move_to(Point::new(x + rx, y))?;
                if let Some(matrix) = self.transform {
                    let [a, b, c, d, _, _] = matrix.as_coeffs();
                    let p = matrix * Point::new(x, y);
                    let r = Vec2::new((rx * a).hypot(ry * c), (rx * b).hypot(ry * d));
                    return self.include(Rect::from_points(p - r, p + r));
                }
                if self.outline.is_some() {
                    // Place the extrema explicitly so a flattened contour
                    // includes all four axial boundary points.
                    for quadrant in 0..4 {
                        let start = f64::from(quadrant) * FRAC_PI_2;
                        self.arc(Arc::new((x, y), (rx, ry), start, FRAC_PI_2, 0.))?;
                    }
                    self.outline.as_mut()?.close_path();
                } else {
                    self.arc(Arc::new((x, y), (rx, ry), 0., TAU, 0.))?;
                }
            }
            "rect" => {
                let (x, y, w, h) = (value("x")?, value("y")?, value("width")?, value("height")?);
                if w <= 0. || h <= 0. {
                    return Some(());
                }
                let (rx, ry) = radii()?;
                let (rx, ry) = if rx <= 0. || ry <= 0. {
                    (0., 0.)
                } else {
                    (rx.min(w / 2.), ry.min(h / 2.))
                };
                self.move_to(Point::new(x + rx, y))?;
                for (cx, cy, angle) in [
                    (x + w - rx, y + ry, -FRAC_PI_2),
                    (x + w - rx, y + h - ry, 0.),
                    (x + rx, y + h - ry, FRAC_PI_2),
                    (x + rx, y + ry, PI),
                ] {
                    self.line(Point::new(cx + rx * angle.cos(), cy + ry * angle.sin()))?;
                    if rx > 0. {
                        self.arc(Arc::new((cx, cy), (rx, ry), angle, FRAC_PI_2, 0.))?;
                    }
                }
                if let Some(path) = &mut self.outline {
                    path.close_path();
                }
            }
            _ => return None,
        }
        Some(())
    }
}
