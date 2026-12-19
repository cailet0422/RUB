/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Resolve a point and a forward tangent on a CSS motion path. A moveto
//! consumes no distance, even between two nonempty contours.

use kurbo::{
    Arc, CubicBez, Line, ParamCurve, ParamCurveArclen, ParamCurveDeriv, PathEl, PathSeg, Point,
};
use smallvec::SmallVec;

pub(super) const LIMIT: usize = 4096;
const PRECISION: f64 = 0.0001;

struct Edge {
    curve: PathSeg,
    end_distance: f64,
}

#[derive(Default)]
pub(super) struct Path {
    edges: SmallVec<[Edge; 2]>,
    last: Point,
    pub closed: bool,
}

impl Path {
    pub fn length(&self) -> f64 {
        self.edges.last().map_or(0., |edge| edge.end_distance)
    }

    pub fn move_to(&mut self, point: Point) {
        self.last = point;
        self.closed = false;
    }

    pub fn line_to(&mut self, to: Point) -> Option<()> {
        self.push(Line::new(self.last, to).into())
    }

    pub fn push(&mut self, curve: PathSeg) -> Option<()> {
        if self.edges.len() >= LIMIT || !curve.is_finite() {
            return None;
        }
        self.move_to(curve.end());
        let length = curve.arclen(PRECISION);
        if length > 1.0e9 || !length.is_finite() {
            return None;
        }
        if length > 0. {
            let end_distance = self.length() + length;
            self.edges.push(Edge {
                curve,
                end_distance,
            });
        }
        Some(())
    }

    pub fn arc(&mut self, arc: Arc) -> Option<()> {
        // Splitting into cubic segments also bounds work for highly
        // eccentric ellipses. Arc::append_iter emits no initial moveto.
        if !arc.center.is_finite()
            || !arc.radii.is_finite()
            || !arc.sweep_angle.is_finite()
            || !arc.x_rotation.is_finite()
            || arc.radii.x.abs().max(arc.radii.y.abs()) > 1.0e9
        {
            return None;
        }
        self.move_to(arc.eval(0.0));
        for el in arc.append_iter(PRECISION) {
            let PathEl::CurveTo(a, b, end) = el else {
                return None;
            };
            self.push(CubicBez::new(self.last, a, b, end).into())?;
        }
        Some(())
    }

    pub fn sample(&self, distance: f64) -> Option<(Point, f64)> {
        if !distance.is_finite() {
            return None;
        }
        if self.edges.is_empty() {
            return self.last.is_finite().then_some((self.last, 0.));
        }
        let length = self.length();
        let distance = if self.closed {
            distance.rem_euclid(length)
        } else {
            distance.clamp(0., length)
        };
        let index = self
            .edges
            .partition_point(|edge| edge.end_distance < distance)
            .min(self.edges.len() - 1);
        let edge = &self.edges[index];
        let from = if index == 0 {
            0.
        } else {
            self.edges[index - 1].end_distance
        };
        let d = (distance - from).max(0.);
        let t = if d == 0. {
            0.
        } else if distance == edge.end_distance {
            1.
        } else {
            edge.curve.inv_arclen(d, PRECISION).clamp(0., 1.)
        };
        let point = edge.curve.eval(t);
        let mut direction = match edge.curve {
            PathSeg::Line(line) => line.p1 - line.p0,
            PathSeg::Quad(q) => q.deriv().eval(t).to_vec2(),
            PathSeg::Cubic(c) => c.deriv().eval(t).to_vec2(),
        };
        // Coincident control points can make the derivative vanish.
        // Look forward inside this segment, or backward at the endpoint.
        if direction.length_squared() < 1e-18 {
            direction = if t < 1.0 {
                edge.curve.eval((t + 0.0001).min(1.)) - point
            } else {
                point - edge.curve.eval(t - 0.0001)
            };
        }
        (point.is_finite() && direction.is_finite()).then(|| (point, direction.angle()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kurbo::Vec2;
    use std::f64::consts::{FRAC_PI_2, PI};

    #[test]
    fn gaps_and_closing_edges() {
        let mut p = Path::default();
        p.move_to(Point::new(4., 8.));
        p.line_to(Point::new(6., 8.)).unwrap();
        p.move_to(Point::new(100., 0.));
        p.line_to(Point::new(100., 8.)).unwrap();
        assert_eq!(p.length(), 10.);
        assert_eq!(p.sample(-2.).unwrap().0, Point::new(4., 8.));
        assert_eq!(p.sample(3.).unwrap(), (Point::new(100., 1.), FRAC_PI_2));
        assert_eq!(p.sample(11.).unwrap().0, Point::new(100., 8.));
        p.closed = true;
        assert_eq!(p.sample(-2.).unwrap(), p.sample(8.).unwrap());
        assert_eq!(p.sample(140.).unwrap().0, Point::new(4., 8.));
    }

    #[test]
    fn circle_and_stationary_tangent() {
        let mut p = Path::default();
        p.arc(Arc::new(Point::ORIGIN, Vec2::new(20., 20.), 0., PI, 0.))
            .unwrap();
        let (pt, theta) = p.sample(p.length() / 2.).unwrap();
        assert!((pt - Point::new(0., 20.)).length() < 0.001);
        assert!((theta.abs() - PI).abs() < 0.001);
        let mut p = Path::default();
        let a = Point::new(0., 1.);
        let b = Point::new(0., 9.);
        p.push(CubicBez::new(a, a, b, b).into()).unwrap();
        assert_eq!(p.sample(0.).unwrap().1, FRAC_PI_2);
        assert_eq!(p.sample(100.).unwrap().1, FRAC_PI_2);
    }

    #[test]
    fn reject_non_finite_and_over_limit() {
        let mut p = Path::default();
        assert!(p.sample(f64::NAN).is_none());
        assert!(p.line_to(Point::new(f64::INFINITY, 0.)).is_none());
        for i in 1..=LIMIT {
            p.line_to(Point::new(i as f64, 0.)).unwrap();
        }
        assert!(p.line_to(Point::ORIGIN).is_none());
    }
}
