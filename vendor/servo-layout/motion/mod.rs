/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! CSS Motion Path Level 1. Painting, hit testing, client rectangles and
//! overflow all consume the same transform. A reference carries no ownership.

mod distance;
mod geometry;

use app_units::Au;
use kurbo::{Point, Vec2};
use style::values::computed::motion::{OffsetPathFunction, OffsetPosition};
use style::values::computed::{OffsetPath, PositionOrAuto};
use style::values::specified::motion::CoordBox;
use webrender_api::BorderRadius;
use webrender_api::units::{
    LayoutPoint, LayoutRect, LayoutSideOffsets, LayoutSize, LayoutTransform,
};

use crate::display_list::{ToWebRender, offset_radii};
use crate::fragment_tree::BoxFragment;
use crate::geom::PhysicalSize;

#[derive(Clone, Copy, Default)]
pub(crate) struct Reference<'a> {
    pub parent: Option<&'a BoxFragment>,
    pub size: PhysicalSize<Au>,
}

impl Reference<'_> {
    fn rect(self, coord: CoordBox) -> LayoutRect {
        if let Some(parent) = self.parent {
            let content = parent.content_rect();
            let rect = match coord {
                CoordBox::ContentBox | CoordBox::FillBox => content,
                CoordBox::PaddingBox => parent.padding_rect(),
                _ => parent.border_rect(),
            };
            return rect.translate(-content.origin.to_vector()).to_webrender();
        }
        LayoutRect::from_origin_and_size(
            LayoutPoint::zero(),
            LayoutSize::new(self.size.width.to_f32_px(), self.size.height.to_f32_px()),
        )
    }

    fn radii(self, rect: LayoutRect) -> BorderRadius {
        let Some(parent) = self.parent else {
            return BorderRadius::zero();
        };
        let border = self.rect(CoordBox::BorderBox);
        offset_radii(
            parent.border_radius(),
            LayoutSideOffsets::new(
                border.min.y - rect.min.y,
                rect.max.x - border.max.x,
                rect.max.y - border.max.y,
                border.min.x - rect.min.x,
            ),
        )
    }
}

/// The matrix is composed in transform-origin coordinates. An authored
/// offset-anchor may differ from that point, including outside the element.
pub(crate) fn transform(
    fragment: &BoxFragment,
    reference: Reference,
    origin: LayoutPoint,
) -> Option<LayoutTransform> {
    let style = fragment.style();
    let (coord, function) = match style.get_offset_path() {
        OffsetPath::None => return None,
        OffsetPath::CoordBox(coord) => (*coord, None),
        OffsetPath::OffsetPath { path, coord_box } => (*coord_box, Some(&**path)),
    };
    let rect = reference.rect(coord);
    let local = LayoutRect::from_origin_and_size(LayoutPoint::zero(), rect.size());
    let border = fragment.border_rect().to_webrender();
    let from = Point::new(
        (border.min.x - rect.min.x) as f64,
        (border.min.y - rect.min.y) as f64,
    );
    let starting = match style.get_offset_position() {
        OffsetPosition::Normal => {
            Point::new(local.width() as f64 * 0.5, local.height() as f64 * 0.5)
        }
        OffsetPosition::Auto => from,
        OffsetPosition::Position(p) => geometry::position(p, local.size()),
    };
    let distance = style.get_offset_distance();
    let (point, tangent) = match function {
        Some(OffsetPathFunction::Ray(ray)) => {
            geometry::ray(ray, distance, local.size(), border.size(), starting)
        }
        Some(OffsetPathFunction::Shape(shape)) => {
            let mut path = distance::Path::default();
            geometry::outline(&mut path, shape, local, starting, style.effective_zoom.value())?;
            let (p, angle) = geometry::follow(path, distance)?;
            // A path string describes local user units. The basic shape
            // functions, including shape(), resolve from the coordinate box.
            let p = if geometry::is_element_relative(shape) {
                p + from.to_vec2()
            } else {
                p
            };
            (p, angle)
        }
        Some(OffsetPathFunction::Url(_)) => {
            let mut path = distance::Path::default();
            if let Some(data) = fragment.rare_data.get() &&
                let Some(geometry) = &data.borrow().svg.motion
            {
                let scale = kurbo::Affine::scale(style.effective_zoom.value() as f64);
                if let Some(kurbo::PathEl::MoveTo(p)) = geometry.path.elements().first() {
                    path.move_to(scale * *p);
                }
                for segment in geometry.path.segments() {
                    path.push(scale * segment)?;
                }
                path.closed = matches!(geometry.path.elements().last(), Some(kurbo::PathEl::ClosePath));
            }
            // An unresolved URL acts as a zero-length path at the origin.
            geometry::follow(path, distance)?
        }
        None => {
            let mut path = distance::Path::default();
            let shapes = reference
                .parent
                .and_then(|p| crate::display_list::corners::custom_shapes(&p.style()))
                .unwrap_or([1.; 4]);
            geometry::rectangle(&mut path, local, reference.radii(rect), shapes)?;
            geometry::follow(path, distance)?
        }
    };

    let origin = Point::new(origin.x as f64, origin.y as f64);
    let anchor = match style.get_offset_anchor() {
        PositionOrAuto::Auto => origin,
        PositionOrAuto::Position(p) => geometry::position(p, border.size()),
    };
    let rotation = style.get_offset_rotate();
    let theta = rotation.angle.radians64() + if rotation.auto { tangent } else { 0. };
    let before = origin - anchor;
    let after = point - from - origin.to_vec2();
    if !theta.is_finite()
        || !before.is_finite()
        || !after.is_finite()
        || before.length_squared() > 1.0e18
        || after.length_squared() > 1.0e18
    {
        return None;
    }
    let translation = |v: Vec2| LayoutTransform::translation(v.x as f32, v.y as f32, 0.);
    Some(
        translation(before)
            .then_rotate(0., 0., 1., euclid::Angle::radians(theta as f32))
            .then(&translation(after)),
    )
}
