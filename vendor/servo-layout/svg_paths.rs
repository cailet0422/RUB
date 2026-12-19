/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Document-local SVG resources for CSS clipping and motion.
//! Resolve ids only after parallel style and layout have finished. Boxes
//! retain geometry and weak references never keep an old layout tree alive.

use std::sync::{Arc, Weak};

use kurbo::{Affine, BezPath, PathEl, Point};
use layout_api::{DangerousStyleElement, LayoutElement};
use malloc_size_of::{MallocSizeOf, MallocSizeOfOps};
use percent_encoding::percent_decode_str;
use rustc_hash::FxHashMap;
use script::layout_dom::{
    ServoDangerousStyleDocument, ServoDangerousStyleElement, ServoLayoutElement,
};
use style::dom::{TDocument, TElement, TNode};
use style::properties::ComputedValues;
use style::values::AtomIdent;
use style::values::computed::OffsetPath;
use style::values::computed::basic_shape::{ClipPath, PathOrShapeFunction};
use style::values::computed::motion::OffsetPathFunction;
use style::values::generics::basic_shape::{FillRule, Path};
use style::values::specified::svg_path::SVGPathData;
use svgtypes::{Length, LengthUnit, Transform};
use url::{Position, Url};
use web_atoms::{LocalName, ns};

use crate::fragment_tree::{BoxFragment, FragmentTree};

const MAX_PATH: usize = 4096;
const MAX_FRAME: usize = 65_536;
const MAX_SOURCE: usize = 32_768;
const MAX_RESOURCES: usize = 256;
const MAX_CHILDREN: usize = 256;

#[derive(Clone, PartialEq)]
pub(crate) struct Geometry {
    pub path: BezPath,
    pub relative: bool,
    pub even_odd: bool,
}

impl MallocSizeOf for Geometry {
    fn size_of(&self, _: &mut MallocSizeOfOps) -> usize {
        std::mem::size_of_val(self.path.elements())
    }
}

#[derive(Clone, Default, PartialEq, malloc_size_of_derive::MallocSizeOf)]
pub(crate) struct Resources {
    #[conditional_malloc_size_of]
    pub clip: Option<Arc<Geometry>>,
    #[conditional_malloc_size_of]
    pub motion: Option<Arc<Geometry>>,
}

fn links(style: &ComputedValues) -> (Option<&Url>, Option<&Url>) {
    let clip = match &style.get_svg().clip_path {
        ClipPath::Url(value) => value.url().map(|url| &**url),
        _ => None,
    };
    let motion = match style.get_offset_path() {
        OffsetPath::OffsetPath { path, .. } => match &**path {
            OffsetPathFunction::Url(value) => value.url().map(|url| &**url),
            _ => None,
        },
        _ => None,
    };
    (clip, motion)
}

pub(crate) fn uses_resource(style: &ComputedValues) -> bool {
    !matches!(links(style), (None, None))
}

#[derive(Default)]
pub(crate) struct References {
    targets: Vec<Weak<BoxFragment>>,
    pub dirty: std::cell::Cell<bool>,
}

impl References {
    pub fn update(
        &mut self,
        tree: &FragmentTree,
        laid_out: bool,
        document: ServoDangerousStyleDocument<'_>,
        base: &Url,
    ) -> bool {
        let dirty = self.dirty.replace(false);
        if self.targets.is_empty() && !dirty {
            return false;
        }
        // A new URL or rebuilt boxes need discovery. Updates to an SVG
        // path alone can reuse the existing list of interested boxes.
        if dirty || laid_out {
            self.targets.clear();
            let mut pending = tree.root_fragments.clone();
            while let Some(fragment) = pending.pop() {
                if let Some(b) = fragment.retrieve_box_fragment()
                    && uses_resource(&b.style())
                {
                    self.targets.push(Arc::downgrade(&b));
                }
                if let Some(children) = fragment.children() {
                    pending.extend(children.iter().cloned());
                }
            }
        }
        let mut lookup = FxHashMap::default();
        let mut remaining = MAX_FRAME;
        let mut resolve = |url: &Url, clip: bool| -> Option<Arc<Geometry>> {
            let fragment = url.fragment()?;
            if fragment.is_empty()
                || fragment.len() > 1024
                || url[..Position::AfterQuery] != base[..Position::AfterQuery]
            {
                return None;
            }
            let id = AtomIdent::from(percent_decode_str(fragment).decode_utf8().ok()?.as_ref());
            let key = (id, clip);
            if lookup.len() >= MAX_RESOURCES && !lookup.contains_key(&key) {
                return None;
            }
            lookup
                .entry(key)
                .or_insert_with_key(|(id, _)| {
                    if remaining == 0 {
                        return None;
                    }
                    let &target = document.elements_with_id(id).ok()?.first()?;
                    let result = geometry(target, clip, remaining.min(MAX_PATH))?;
                    remaining -= result.path.elements().len();
                    Some(Arc::new(result))
                })
                .clone()
        };
        let mut changed = false;
        self.targets.retain(|target| {
            let Some(b) = target.upgrade() else {
                return false;
            };
            let style = b.style();
            let (clip, motion) = links(&style);
            let resources = Resources {
                clip: clip.and_then(|u| resolve(u, true)),
                motion: motion.and_then(|u| resolve(u, false)),
            };
            let mut rare = b.ensure_rare_data();
            if rare.svg != resources {
                rare.svg = resources;
                changed = true;
            }
            clip.is_some() || motion.is_some()
        });
        changed
    }
}

fn attribute<'a>(e: &'a ServoLayoutElement<'_>, name: &str) -> Option<&'a str> {
    e.attribute_as_str(&ns!(), &LocalName::from(name))
}

fn transform(e: &ServoLayoutElement<'_>) -> Option<Affine> {
    let Some(text) = attribute(e, "transform") else {
        return Some(Affine::IDENTITY);
    };
    if text.len() > 4096 {
        return None;
    }
    let t = text.parse::<Transform>().ok()?;
    let a = Affine::new([t.a, t.b, t.c, t.d, t.e, t.f]);
    a.is_finite().then_some(a)
}

// Quarter-ellipse cubic approximation. Keep a fixed amount of work even
// for huge radii and use the SVG-defined starting point on the top edge.
fn rounded(x: f64, y: f64, w: f64, h: f64, rx: f64, ry: f64, ellipse: bool) -> BezPath {
    let mut p = BezPath::new();
    if w <= 0. || h <= 0. {
        return p;
    }
    let (r, b) = (x + w, y + h);
    let (u, v) = (rx.min(w * 0.5), ry.min(h * 0.5));
    if u <= 0. || v <= 0. {
        p.move_to((x, y));
        p.line_to((r, y));
        p.line_to((r, b));
        p.line_to((x, b));
    } else {
        let k = 0.5522847498307936;
        let (a, c) = (u * (1. - k), v * (1. - k));
        if ellipse {
            p.move_to((r, y + v));
        } else {
            p.move_to((x + u, y));
            p.line_to((r - u, y));
            p.curve_to((r - a, y), (r, y + c), (r, y + v));
            p.line_to((r, b - v));
        }
        p.curve_to((r, b - c), (r - a, b), (r - u, b));
        if !ellipse {
            p.line_to((x + u, b));
        }
        p.curve_to((x + a, b), (x, b - c), (x, b - v));
        if !ellipse {
            p.line_to((x, y + v));
        }
        p.curve_to((x, y + c), (x + a, y), (x + u, y));
        if ellipse {
            p.curve_to((r - a, y), (r, y + c), (r, y + v));
        }
    }
    p.close_path();
    p
}

fn primitive(
    e: &ServoLayoutElement<'_>,
    relative: bool,
    clip: bool,
    limit: usize,
) -> Option<BezPath> {
    let length = |key: &str, fallback: f64| -> Option<f64> {
        let Some(s) = attribute(e, key) else {
            return Some(fallback);
        };
        if s.len() > 128 {
            return None;
        }
        let n = s.trim().parse::<Length>().ok()?;
        let scale = match n.unit {
            LengthUnit::None | LengthUnit::Px => 1.,
            LengthUnit::Percent if relative => 0.01,
            LengthUnit::In => 96.,
            LengthUnit::Cm => 96. / 2.54,
            LengthUnit::Mm => 96. / 25.4,
            LengthUnit::Pt => 96. / 72.,
            LengthUnit::Pc => 16.,
            _ => return None,
        };
        let v = n.number * scale;
        (v.is_finite() && v.abs() <= 1e9).then_some(v)
    };
    let name = &**e.local_name();
    let mut p = BezPath::new();
    match name {
        "path" => {
            let d = attribute(e, "d")?;
            if d.len() > MAX_SOURCE {
                return None;
            }
            let (data, _) = SVGPathData::parse_bytes(d.as_bytes());
            let value = PathOrShapeFunction::Path(Path {
                fill: FillRule::Nonzero,
                path: data,
            });
            crate::shape_path::append(
                &value,
                webrender_api::units::LayoutRect::zero(),
                1.,
                limit,
                clip,
                &mut p,
            )?;
        }
        "rect" => {
            let (rx, ry) = (length("rx", -1.)?, length("ry", -1.)?);
            let (rx, ry) = (if rx < 0. { ry } else { rx }, if ry < 0. { rx } else { ry });
            p = rounded(
                length("x", 0.)?,
                length("y", 0.)?,
                length("width", 0.)?,
                length("height", 0.)?,
                rx,
                ry,
                false,
            );
        }
        "circle" | "ellipse" => {
            let (rx, ry) = if name == "circle" {
                let r = length("r", 0.)?;
                (r, r)
            } else {
                (length("rx", 0.)?, length("ry", 0.)?)
            };
            p = rounded(
                length("cx", 0.)? - rx,
                length("cy", 0.)? - ry,
                2. * rx,
                2. * ry,
                rx,
                ry,
                true,
            );
        }
        "line" => {
            p.move_to((length("x1", 0.)?, length("y1", 0.)?));
            p.line_to((length("x2", 0.)?, length("y2", 0.)?));
        }
        "polyline" | "polygon" => {
            let data = attribute(e, "points")?;
            if data.len() > MAX_SOURCE {
                return None;
            }
            for (i, pt) in svgtypes::PointsParser::from(data).enumerate() {
                if i >= limit {
                    return None;
                }
                if i == 0 { p.move_to(pt) } else { p.line_to(pt) }
            }
            if name == "polygon" && !p.elements().is_empty() {
                p.close_path();
            }
        }
        _ => return None,
    }
    if clip && !matches!(p.elements().last(), None | Some(PathEl::ClosePath)) {
        p.close_path();
    }
    (p.elements().len() <= limit).then_some(p)
}

fn geometry(target: ServoDangerousStyleElement<'_>, clip: bool, limit: usize) -> Option<Geometry> {
    if !target.is_svg_element() {
        return None;
    }
    let e = target.layout_element();
    let mut path = BezPath::new();
    let mut even_odd = false;
    let relative = clip && attribute(&e, "clipPathUnits") == Some("objectBoundingBox");
    if clip {
        if &**e.local_name() != "clipPath" {
            return None;
        }
        let outer = transform(&e)?;
        let mut child = target.as_node().first_child();
        let mut count = 0;
        while let Some(n) = child {
            count += 1;
            if count > MAX_CHILDREN {
                return None;
            }
            child = n.next_sibling();
            let Some(item) = n.as_element() else { continue };
            if !item.is_svg_element() {
                continue;
            }
            let shape = item.layout_element();
            if attribute(&shape, "display") == Some("none")
                || attribute(&shape, "visibility") == Some("hidden")
            {
                continue;
            }
            let left = limit.checked_sub(path.elements().len())?;
            let Some(mut p) = primitive(&shape, relative, true, left) else {
                continue;
            };
            p.apply_affine(outer * transform(&shape)?);
            let rule = attribute(&shape, "clip-rule").or_else(|| attribute(&e, "clip-rule"));
            even_odd = path.elements().is_empty() && rule == Some("evenodd");
            path.extend(p.iter());
        }
    } else {
        path = primitive(&e, false, false, limit)?;
    }
    if !path.is_finite()
        || path.elements().len() > limit
        || !path.elements().iter().all(|el| {
            let valid = |p: &Point| p.x.abs() <= 1e9 && p.y.abs() <= 1e9;
            match el {
                PathEl::MoveTo(a) | PathEl::LineTo(a) => valid(a),
                PathEl::QuadTo(a, b) => valid(a) && valid(b),
                PathEl::CurveTo(a, b, c) => valid(a) && valid(b) && valid(c),
                PathEl::ClosePath => true,
            }
        })
    {
        return None;
    }
    Some(Geometry {
        path,
        relative,
        even_odd,
    })
}
