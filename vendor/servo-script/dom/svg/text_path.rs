/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! SVG text on a path. <https://svgwg.org/svg2-draft/text.html#TextPathElement>
//! Keep a cumulative distance index for one layout, with no retained nodes.
use html5ever::{LocalName, local_name, ns};
use js::context::NoGC;
use kurbo::{Affine, PathEl, Point, Vec2};
use stylo_atoms::Atom;
use svgtypes::LengthUnit;

use super::coordinates::local_transform;
use super::geometry::Measurement;
use super::svggeometryelement::{SVGGeometryElement, length, read_length, resolve_length};
use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::root::DomRoot;
use crate::dom::documentfragment::DocumentFragment;
use crate::dom::element::Element;
use crate::dom::node::Node;

struct Segment {
    from: Point,
    unit: Vec2,
    end: f64,
}

pub(super) struct TextPath {
    segments: Vec<Segment>,
    length: f64,
    offset: f64,
    reverse: bool,
}

fn linked_shape(element: &Element, no_gc: &NoGC, bytes: &mut usize) -> Option<DomRoot<Element>> {
    let href = |namespace| {
        element.with_attribute(&namespace, &local_name!("href"), |attr| {
            let value = attr.value();
            let raw: &str = value.as_ref();
            if raw.len() > 16_384 {
                return None;
            }
            let id = raw.trim().strip_prefix('#')?;
            (!id.is_empty()).then(|| Atom::from(id))
        })
    };
    let id = href(ns!()).or_else(|| href(ns!(xlink)))??;
    *bytes = bytes.checked_sub(id.len())?;
    let node = element.upcast::<Node>();
    if let Some(root) = node.containing_shadow_root() {
        return root
            .upcast::<DocumentFragment>()
            .id_map()
            .get(no_gc, root.upcast(), &id);
    }
    node.owner_doc().get_element_by_id(no_gc, &id)
}

impl TextPath {
    pub(super) fn new(
        no_gc: &NoGC,
        element: &Element,
        font_size: f64,
        bytes: &mut usize,
        remaining: &mut usize,
    ) -> Option<Self> {
        if *remaining == 0 {
            return None;
        }
        let mut path = Measurement::for_outline();
        let mut matrix = Affine::IDENTITY;
        let mut calibration = None;
        let attr = element
            .get_attribute_string_ref(&LocalName::from("path"))
            .unwrap_or_default();
        let value = attr.value();
        let inline: &str = value.as_ref();
        *bytes = bytes.checked_sub(inline.len())?;
        if !inline.trim().is_empty() {
            path.path(inline)?;
        } else {
            let target = linked_shape(element, no_gc, bytes)?;
            let shape = target.downcast::<SVGGeometryElement>()?;
            matrix = local_transform(&target, bytes)?;
            calibration = length(&target, "pathLength")?.filter(|n| *n > 0.);
            for key in ["d", "points"] {
                if let Some(attr) = target.get_attribute_string_ref(&LocalName::from(key)) {
                    *bytes = bytes.checked_sub(attr.value().as_ref().len())?;
                }
            }
            shape.trace_geometry(&mut path)?;
        }
        if path.lines > *remaining {
            *remaining = 0;
            return None;
        }
        *remaining -= path.lines;
        let mut segments = Vec::with_capacity(path.lines);
        let mut length = 0.;
        let mut current = Point::ZERO;
        for command in path.into_outline()?.elements() {
            match command {
                PathEl::MoveTo(p) => current = matrix * *p,
                PathEl::LineTo(p) => {
                    let next = matrix * *p;
                    let diff = next - current;
                    let distance = diff.hypot();
                    if distance > 0. {
                        length += distance;
                        if !length.is_finite() || length > 1e14 {
                            return None;
                        }
                        segments.push(Segment {
                            from: current,
                            unit: diff / distance,
                            end: length,
                        });
                    }
                    current = next;
                }
                // Measurement closes subpaths with an explicit line segment.
                PathEl::ClosePath => {}
                _ => return None,
            }
        }
        let offset = if let Some(v) = read_length(element, "startOffset")? {
            if v.unit == LengthUnit::Percent {
                v.number * length / 100.
            } else {
                let value = match v.unit {
                    LengthUnit::Em => v.number * font_size,
                    LengthUnit::Ex => v.number * font_size * 0.5,
                    _ => resolve_length(element, "startOffset", v)?,
                };
                value * calibration.map_or(1., |nominal| length / nominal)
            }
        } else {
            0.
        };
        let reverse = element
            .get_attribute_string_ref(&LocalName::from("side"))
            .is_some_and(|v| v.value().as_ref() == "right");
        Some(Self {
            segments,
            length,
            offset,
            reverse,
        })
    }

    pub(super) fn exit(&self) -> Option<Point> {
        let edge = if self.reverse {
            self.segments.first()?
        } else {
            self.segments.last()?
        };
        let start = if self.segments.len() > 1 {
            self.segments[self.segments.len() - 2].end
        } else {
            0.
        };
        Some(if self.reverse {
            edge.from
        } else {
            edge.from + edge.unit * (self.length - start)
        })
    }

    /// Place a character on the tangent at its typographic midpoint. The
    /// baseline coordinate perpendicular to the path remains a local offset.
    pub(super) fn placement(&self, midpoint: Point, axis: Vec2) -> Option<(Affine, f64)> {
        let along = midpoint.to_vec2().dot(axis);
        let mut distance = self.offset + along;
        if self.reverse {
            distance = self.length - distance;
        }
        if !(0. ..=self.length).contains(&distance) {
            return None;
        }
        let i = self.segments.partition_point(|line| line.end < distance);
        let line = self.segments.get(i)?;
        let begin = if i == 0 { 0. } else { self.segments[i - 1].end };
        let target = line.from + line.unit * (distance - begin);
        let tangent = if self.reverse { -line.unit } else { line.unit };
        let angle = tangent.y.atan2(tangent.x) - axis.y.atan2(axis.x);
        let matrix = Affine::translate(target.to_vec2())
            * Affine::rotate(angle)
            * Affine::translate(-axis * along);
        matrix.is_finite().then_some((matrix, angle.to_degrees()))
    }
}
