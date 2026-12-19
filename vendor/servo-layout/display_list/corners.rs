/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Non-circular CSS corners as WebRender clips. Only boxes with nonzero
//! radii and an explicitly different corner shape take this path.
use style::properties::ComputedValues;
use webrender_api::units::{LayoutPoint, LayoutRect, LayoutSize};
use webrender_api::{
    self as wr, BorderRadius, ClipChainId, ClipMode, ComplexClipRegion, SpatialId,
};

use super::clip::{Clip, ClipId, StackingContextTreeClipStore, StoredCorners};
use super::{BoxFragment, DisplayListBuilder};

pub(crate) type Shapes = [f32; 4];
const MAX_PIECES: usize = 4096;
pub(crate) const SEGMENTS: usize = 16;

#[inline]
pub(crate) fn custom_shapes(style: &ComputedValues) -> Option<Shapes> {
    let b = style.get_border();
    let shapes = [
        b.corner_top_left_shape.k,
        b.corner_top_right_shape.k,
        b.corner_bottom_right_shape.k,
        b.corner_bottom_left_shape.k,
    ];
    if shapes == [1.0; 4] {
        return None;
    }
    // Stylo interpolates in half-corner space. Even an unchanged round
    // keyframe can return one float ULP away from its exact exponent.
    // Preserve the native round, scoop and bevel clips at those endpoints.
    let shapes = shapes.map(|k| {
        let nearest = k.round();
        if nearest.abs() <= 1.0 && (nearest - k).abs() <= 8.0 * f32::EPSILON {
            nearest
        } else {
            k
        }
    });
    (shapes != [1.0; 4]).then_some(shapes)
}

fn cost(values: Shapes) -> usize {
    values
        .iter()
        .map(|k| {
            if *k == 1.0 || *k >= 12.0 {
                0
            } else if *k == 0.0 || *k == -1.0 || *k <= -12.0 {
                1
            } else {
                SEGMENTS
            }
        })
        .sum::<usize>()
}

#[inline]
pub(super) fn shapes(
    fragment: &BoxFragment,
    style: &ComputedValues,
    radii: &BorderRadius,
) -> Option<Shapes> {
    if radii.is_zero() {
        return None;
    }
    let values = custom_shapes(style)?;
    fragment
        .rare_data
        .get()?
        .borrow()
        .custom_corners
        .then_some(values)
}

impl StackingContextTreeClipStore {
    pub(super) fn reserve_corners(&mut self, fragment: &BoxFragment, style: &ComputedValues) {
        let Some(values) = custom_shapes(style) else {
            return;
        };
        if fragment.border_radius().is_zero() {
            return;
        }
        // The border, padding and content clips are each cached by the box
        // builder. Overflow creates at most one more. Reserve all four together
        // so an over-budget box uses round corners everywhere, even before paint.
        let reservation = 4 * cost(values).max(1);
        if self.corner_pieces + reservation <= MAX_PIECES {
            fragment.ensure_rare_data().custom_corners = true;
            self.corner_pieces += reservation;
        }
    }

    pub(super) fn note_shapes(
        &mut self,
        id: ClipId,
        fragment: &BoxFragment,
        style: &ComputedValues,
    ) {
        if let Some(value) = shapes(fragment, style, &self.clips[id.0].radii) {
            let [a, b, c, d] = value;
            self.corners.push((id, StoredCorners(a, b, c, d)));
        }
    }

    #[inline]
    pub(super) fn shapes(&self, id: ClipId) -> Option<Shapes> {
        if self.corners.is_empty() {
            return None;
        }
        self.corners
            .binary_search_by_key(&id.0, |entry| entry.0.0)
            .ok()
            .map(|i| {
                let StoredCorners(a, b, c, d) = self.corners[i].1;
                [a, b, c, d]
            })
    }
}

// Parameterize a quadrant by intersecting a ray with its unit superellipse.
// Dividing by the larger component avoids underflow for near-square shapes.
// Negative K reflects the positive corner, as in CSS Borders Level 4.
pub(crate) fn sample(k: f32, step: usize) -> (f32, f32) {
    let t = step as f32 / SEGMENTS as f32;
    let (a, b) = (1.0 - t, t);
    let n = k.abs().exp2();
    let high = a.max(b);
    let scale = (1.0 + (a.min(b) / high).powf(n)).powf(-1.0 / n) / high;
    if k.is_sign_negative() {
        (b * scale, a * scale)
    } else {
        (1.0 - a * scale, 1.0 - b * scale)
    }
}

// A local, axis-aligned clip with just its inner corner rounded. Successive
// caps overlap in the excluded region and meet at each point of the curve.
// Using the same caps for hit tests keeps the exclusion boundary consistent.
struct Cap {
    right: f32,
    bottom: f32,
    rx: f32,
    ry: f32,
}

fn caps(k: f32, mut visit: impl FnMut(Cap)) {
    if k == 0.0 {
        // A shallow arc through (0,1) and (1,0) approximates the bevel.
        // Its midpoint error is under 0.002 of the radius on each axis.
        let q = 64.0f32;
        let r = q.hypot(q + 1.0);
        visit(Cap {
            right: r - q,
            bottom: r - q,
            rx: r,
            ry: r,
        });
        return;
    }
    let mut a = (0.0, 1.0);
    for i in 1..=SEGMENTS {
        let b = sample(k, i);
        if b.0 > a.0 && a.1 > b.1 {
            visit(Cap {
                right: b.0,
                bottom: a.1,
                rx: b.0 - a.0,
                ry: a.1 - b.1,
            });
        }
        a = b;
    }
}

pub(super) fn contains(k: f32, x: f32, y: f32) -> bool {
    if k >= 12.0 {
        return true;
    }
    if k <= -12.0 {
        return false;
    }
    if k == -1.0 {
        return x * x + y * y >= 1.0;
    }
    let mut inside = true;
    caps(k, |cap| {
        if x < cap.right && y < cap.bottom {
            let dx = (1.0 + (x - cap.right) / cap.rx).max(0.0);
            let dy = (1.0 + (y - cap.bottom) / cap.ry).max(0.0);
            inside &= dx * dx + dy * dy >= 1.0;
        }
    });
    inside
}

fn cut(
    builder: &mut wr::DisplayListBuilder,
    spatial_id: SpatialId,
    rect: LayoutRect,
    radii: BorderRadius,
) -> wr::ClipId {
    builder.define_clip_rounded_rect(
        spatial_id,
        ComplexClipRegion {
            rect,
            radii,
            mode: ClipMode::ClipOut,
        },
    )
}

impl DisplayListBuilder<'_> {
    pub(super) fn corner_clip(&mut self, clip: &Clip, values: Shapes) -> ClipChainId {
        let spatial = self.spatial_id(clip.parent_scroll_node_id);
        let parent = self.clip_chain_id(clip.parent_clip_id);
        let mut clips = Vec::with_capacity(cost(values) + 1);
        let rect = clip.rect;
        let mut radii = clip.radii;
        let builder = self.wr();
        for (k, (corner, radius, sx, sy)) in values.into_iter().zip([
            (rect.min, &mut radii.top_left, 1.0, 1.0),
            (
                LayoutPoint::new(rect.max.x, rect.min.y),
                &mut radii.top_right,
                -1.0,
                1.0,
            ),
            (rect.max, &mut radii.bottom_right, -1.0, -1.0),
            (
                LayoutPoint::new(rect.min.x, rect.max.y),
                &mut radii.bottom_left,
                1.0,
                -1.0,
            ),
        ]) {
            if k == 1.0 || k.is_nan() {
                continue;
            }
            let size = *radius;
            *radius = LayoutSize::new(0.0, 0.0);
            if k >= 12.0 || size.width <= 0.0 || size.height <= 0.0 {
                continue;
            }
            let x = sx * size.width;
            let y = sy * size.height;
            if k <= -12.0 {
                let start = LayoutPoint::new(corner.x + x.min(0.0), corner.y + y.min(0.0));
                clips.push(cut(
                    builder,
                    spatial,
                    LayoutRect::from_origin_and_size(start, size),
                    BorderRadius::zero(),
                ));
            } else if k == -1.0 {
                let start = LayoutPoint::new(corner.x - size.width, corner.y - size.height);
                let oval = BorderRadius {
                    top_left: size,
                    top_right: size,
                    bottom_left: size,
                    bottom_right: size,
                };
                clips.push(cut(
                    builder,
                    spatial,
                    LayoutRect::from_origin_and_size(start, size * 2.0),
                    oval,
                ));
            } else {
                caps(k, |cap| {
                    let size = LayoutSize::new(size.width * cap.rx, size.height * cap.ry);
                    if size.width <= 0.0 || size.height <= 0.0 {
                        return;
                    }
                    let mut arc = BorderRadius::zero();
                    *match (sx > 0.0, sy > 0.0) {
                        (true, true) => &mut arc.bottom_right,
                        (false, true) => &mut arc.bottom_left,
                        (true, false) => &mut arc.top_right,
                        (false, false) => &mut arc.top_left,
                    } = size;
                    let end = LayoutPoint::new(corner.x + x * cap.right, corner.y + y * cap.bottom);
                    let width = (x * cap.right).abs().max(size.width);
                    let height = (y * cap.bottom).abs().max(size.height);
                    let start = LayoutPoint::new(
                        if sx > 0.0 { end.x - width } else { end.x },
                        if sy > 0.0 { end.y - height } else { end.y },
                    );
                    clips.push(cut(
                        builder,
                        spatial,
                        LayoutRect::from_origin_and_size(start, LayoutSize::new(width, height)),
                        arc,
                    ));
                });
            }
        }
        clips.push(if radii.is_zero() {
            builder.define_clip_rect(spatial, rect)
        } else {
            builder.define_clip_rounded_rect(
                spatial,
                ComplexClipRegion {
                    rect,
                    radii,
                    mode: ClipMode::Clip,
                },
            )
        });
        builder.define_clip_chain(
            (parent != ClipChainId::INVALID).then_some(parent),
            clips.iter().copied(),
        )
    }
}
