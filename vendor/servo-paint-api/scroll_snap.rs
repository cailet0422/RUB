/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! CSS Scroll Snap geometry shared by layout and asynchronous scrolling.
//! <https://drafts.csswg.org/css-scroll-snap-1/>

use euclid::SideOffsets2D;
use malloc_size_of_derive::MallocSizeOf;
use serde::{Deserialize, Serialize};
use style::logical_geometry::WritingMode;
use style::properties::ComputedValues;
use style::values::computed::{Length, ScrollSnapAxis, ScrollSnapStop, ScrollSnapStrictness};
use style::values::specified::box_::ScrollSnapAlignKeyword as Align;
use webrender_api::units::{LayoutPixel, LayoutRect, LayoutSize, LayoutVector2D};

/// Absolute scrolls can skip intermediate positions. Relative operations
/// have a direction and must respect scroll-snap-stop: always.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScrollIntent {
    Absolute,
    Relative,
    /// An in-progress smooth scroll. Snap at its destination only.
    Interpolate,
    /// A layout-resolved position mirrored into the compositor.
    Resolved,
    /// Fragment selected by scrollIntoView or focus navigation.
    Target(u64),
    /// Keep the offset but break ties in favour of a focused snap area.
    Focus(u64),
    /// Preserve each selected target on layout or style changes.
    Layout([Option<u64>; 2]),
}

pub fn scroll_padding(style: &ComputedValues, size: LayoutSize) -> SideOffsets2D<f32, LayoutPixel> {
    let p = style.get_padding();
    let width = Length::new(size.width).into();
    let height = Length::new(size.height).into();
    SideOffsets2D::new(
        p.scroll_padding_top
            .to_used_value(height)
            .unwrap_or_default()
            .to_f32_px(),
        p.scroll_padding_right
            .to_used_value(width)
            .unwrap_or_default()
            .to_f32_px(),
        p.scroll_padding_bottom
            .to_used_value(height)
            .unwrap_or_default()
            .to_f32_px(),
        p.scroll_padding_left
            .to_used_value(width)
            .unwrap_or_default()
            .to_f32_px(),
    )
}

pub fn scroll_margin(style: &ComputedValues) -> SideOffsets2D<f32, LayoutPixel> {
    let m = style.get_margin();
    SideOffsets2D::new(
        m.scroll_margin_top.px(),
        m.scroll_margin_right.px(),
        m.scroll_margin_bottom.px(),
        m.scroll_margin_left.px(),
    )
}

/// Distances from the edges of the snapport to the corresponding area
/// edges. Larger areas fully cover the port from `start` through `end`.
#[derive(Clone, Copy, Debug, Deserialize, MallocSizeOf, Serialize)]
struct Interval {
    start: f32,
    end: f32,
    aligned: Option<f32>,
}

impl Interval {
    fn visible(&self, offset: f32, port: f32) -> bool {
        self.start <= offset + port && self.end + port >= offset
    }

    fn position(
        &self,
        offset: f32,
        intent: ScrollIntent,
        intrusion: Option<(f32, f32)>,
    ) -> Option<f32> {
        // Oversized snap areas can be freely scrolled while they cover
        // the entire snapport, including the two boundary positions.
        let aligned = self.aligned?;
        if self.start >= self.end {
            return Some(aligned);
        }
        if offset < self.start || offset > self.end {
            // Initial and subsequent layouts use the closest covered
            // position. Only explicit target navigation prefers its edge.
            return Some(match intent {
                ScrollIntent::Target(_) => aligned,
                _ => offset.clamp(self.start, self.end),
            });
        }
        let Some((before, after)) = intrusion else {
            return Some(offset);
        };
        // Free scrolling within a larger target must not suppress the
        // positions of smaller targets inside it. Include the nearest
        // position that leaves the intervening area out of view.
        [before, after]
            .into_iter()
            .filter(|p| *p >= self.start && *p <= self.end)
            .min_by(|a, b| (offset - a).abs().total_cmp(&(offset - b).abs()))
            .or(Some(aligned))
    }
}

#[derive(Clone, Debug, Deserialize, MallocSizeOf, Serialize)]
struct SnapArea {
    id: u64,
    bounds: [Interval; 2],
    always: bool,
}

/// Only scroll nodes with a non-none snap type allocate this data.
#[derive(Clone, Debug, Deserialize, MallocSizeOf, Serialize)]
pub struct SnapContainer {
    port: LayoutRect,
    enabled: [bool; 2],
    mandatory: bool,
    pub(crate) smooth: bool,
    /// Monotone point positions with no orthogonal visibility changes or intervening stops.
    ordered: bool,
    oversized: [bool; 2],
    vertical: bool,
    reversed: [bool; 2],
    areas: Vec<SnapArea>,
    pub(crate) selected: [Option<u64>; 2],
    pub(crate) interpolating: bool,
}

fn reversed(wm: WritingMode) -> [bool; 2] {
    if wm.is_vertical() {
        [!wm.is_vertical_lr(), !wm.is_inline_tb()]
    } else {
        [!wm.is_bidi_ltr(), false]
    }
}

impl SnapContainer {
    pub fn new(style: &ComputedValues, clip: LayoutRect) -> Option<Box<Self>> {
        let snap = style.get_box().scroll_snap_type;
        if snap.strictness == ScrollSnapStrictness::None {
            return None;
        }
        let vertical = style.writing_mode.is_vertical();
        let enabled = match snap.axis {
            ScrollSnapAxis::X => [true, false],
            ScrollSnapAxis::Y => [false, true],
            ScrollSnapAxis::Block => [vertical, !vertical],
            ScrollSnapAxis::Inline => [!vertical, vertical],
            ScrollSnapAxis::Both => [true, true],
        };
        let mut port = clip.inner_box(scroll_padding(style, clip.size()));
        port.max = port.max.max(port.min);
        Some(Box::new(Self {
            port,
            enabled,
            mandatory: snap.strictness == ScrollSnapStrictness::Mandatory,
            smooth: style.get_box().scroll_behavior == style::values::computed::ScrollBehavior::Smooth,
            ordered: enabled != [true, true],
            oversized: [false; 2],
            vertical,
            reversed: reversed(style.writing_mode),
            areas: vec![],
            selected: [None; 2],
            interpolating: false,
        }))
    }

    pub fn add_area(&mut self, id: u64, rect: LayoutRect, style: &ComputedValues) {
        let area = rect.outer_box(scroll_margin(style));
        let align = style.get_box().scroll_snap_align;
        let align = if self.vertical {
            [align.block, align.inline]
        } else {
            [align.inline, align.block]
        };
        let start = (area.min - self.port.min).to_array();
        let end = (area.max - self.port.max).to_array();
        let bounds = std::array::from_fn(|axis| {
            let (start, end) = (start[axis], end[axis]);
            let flip = if start < end {
                reversed(style.writing_mode)[axis]
            } else {
                self.reversed[axis]
            };
            let aligned = if self.enabled[axis] && start.is_finite() && end.is_finite() {
                match (align[axis], flip) {
                    (Align::None, _) => None,
                    (Align::Center, _) => Some(0.5 * start + 0.5 * end),
                    (Align::Start, false) | (Align::End, true) => Some(start),
                    _ => Some(end),
                }
            } else {
                None
            };
            Interval {
                start,
                end,
                aligned,
            }
        });
        if bounds.iter().any(|b| b.aligned.is_some()) {
            for (i, interval) in bounds.iter().enumerate() {
                self.oversized[i] |= interval.aligned.is_some() && interval.start < interval.end;
            }
            let always = style.get_box().scroll_snap_stop == ScrollSnapStop::Always;
            if self.ordered {
                let i = usize::from(self.enabled[1]);
                let cross_size = if i == 0 {
                    self.port.height()
                } else {
                    self.port.width()
                };
                self.ordered = !always
                    && bounds[i].aligned.is_some()
                    && bounds[i].start >= bounds[i].end
                    && bounds[1 - i].visible(0.0, cross_size)
                    && self.areas.last().is_none_or(|last| {
                        last.bounds[i]
                            .aligned
                            .zip(bounds[i].aligned)
                            .is_some_and(|(prev, next)| prev < next)
                    });
            }
            self.areas.push(SnapArea { id, bounds, always });
        }
    }

    pub(crate) fn snap(
        &mut self,
        current: LayoutVector2D,
        desired: LayoutVector2D,
        min: LayoutVector2D,
        max: LayoutVector2D,
        intent: ScrollIntent,
    ) -> LayoutVector2D {
        self.interpolating = intent == ScrollIntent::Interpolate;
        if self.interpolating {
            self.selected = [None; 2];
            return desired;
        }
        let (position, selected) = self.resolve(current, desired, min, max, intent);
        self.selected = selected;
        position
    }

    /// Preview a destination without changing the selected targets or
    /// copying the snap areas. Intermediate frames reuse this endpoint.
    pub(crate) fn resolve(
        &self,
        current: LayoutVector2D,
        desired: LayoutVector2D,
        min: LayoutVector2D,
        max: LayoutVector2D,
        intent: ScrollIntent,
    ) -> (LayoutVector2D, [Option<u64>; 2]) {
        let current = current.to_array();
        let desired = desired.to_array();
        let min = min.to_array();
        let max = max.to_array();
        let port = [self.port.width(), self.port.height()];
        if let ScrollIntent::Focus(id) = intent {
            let mut selected = self.selected;
            for area in self.areas.iter().filter(|area| area.id == id) {
                for i in 0..2 {
                    if self.selected[i].is_some()
                        && area.bounds[1 - i].visible(current[1 - i], port[1 - i])
                        && area.bounds[i].position(current[i], intent, None)
                            .is_some_and(|p| p.clamp(min[i], max[i]) == current[i])
                    {
                        selected[i] = Some(id);
                    }
                }
            }
            return (LayoutVector2D::new(current[0], current[1]), selected);
        }
        let mut result = desired;
        let mut selected = [None; 2];
        // Bound the search to two passes, even for interdependent axes.
        // A second pass handles targets revealed by snapping the other axis.
        for pass in 0..2 {
            let before = result;
            // If the two chosen areas cannot both be seen, reconsider
            // the axis that moved farther from its intended position first.
            let y_first =
                pass != 0 && (before[1] - desired[1]).abs() > (before[0] - desired[0]).abs();
            for i in if y_first { [1, 0] } else { [0, 1] } {
                if !self.enabled[i] {
                    continue;
                }
                let cross = 1 - i;
                let direction = (desired[i] - current[i]).signum();
                let relative = intent == ScrollIntent::Relative && current[i] != desired[i];
                let preferred = match intent {
                    ScrollIntent::Layout(ids) => ids[i],
                    ScrollIntent::Target(id) => Some(id),
                    _ => None,
                };
                let mut best = f32::INFINITY;
                let mut stop = f32::INFINITY;
                let mut fallback = None;
                let mut chosen = None;
                // In a long list with strictly increasing positions, the two
                // neighbours of the desired offset suffice. Keep full scans for
                // target identity, cross-axis movement and irregular snap areas.
                let mut candidates = self.areas.as_slice();
                if self.ordered
                    && preferred.is_none()
                    && result[cross] == 0.0
                    && candidates.len() > 8
                    && candidates[0].bounds[i].aligned.is_some_and(|p| p >= min[i])
                {
                    let insertion = candidates.partition_point(|a| {
                        a.bounds[i]
                            .aligned
                            .is_some_and(|p| p.clamp(min[i], max[i]) < desired[i])
                    });
                    candidates = &candidates
                        [insertion.saturating_sub(1)..(insertion + 1).min(candidates.len())];
                }
                // Aggregate potential obstructions once per axis. Do not
                // search all other areas separately for every oversized one.
                let mut intrusion: Option<(f32, f32)> = None;
                if self.oversized[i] {
                    for area in candidates {
                        let bounds = area.bounds[i];
                        let (lo, hi) = (bounds.start - port[i], bounds.end + port[i]);
                        if bounds.aligned.is_some()
                            && bounds.start > bounds.end
                            && lo < desired[i]
                            && desired[i] < hi
                            && area.bounds[cross].visible(result[cross], port[cross])
                        {
                            intrusion =
                                Some(intrusion.map_or((lo, hi), |(a, b)| (lo.min(a), hi.max(b))));
                        }
                    }
                }
                for area in candidates {
                    let Some(position) = area.bounds[i].position(desired[i], intent, intrusion)
                    else {
                        continue;
                    };
                    let position = position.clamp(min[i], max[i]);
                    let visible = area.bounds[cross].visible(result[cross], port[cross]);
                    if !visible
                        && (pass != 0
                            || !self.enabled[cross]
                            || !area.bounds[cross].aligned.is_some_and(|v| {
                                area.bounds[cross]
                                    .visible(v.clamp(min[cross], max[cross]), port[cross])
                            }))
                    {
                        continue;
                    }
                    let distance = (position - desired[i]).abs();
                    if relative {
                        let travel = (position - current[i]) * direction;
                        if travel <= 0.0 {
                            if position == current[i] {
                                fallback = Some((area.id, position));
                            }
                            continue;
                        }
                        if area.always && travel <= (desired[i] - current[i]).abs() && travel < stop
                        {
                            stop = travel;
                            chosen = Some((area.id, position));
                        }
                    }
                    if !self.mandatory && distance > port[i] / 3.0 {
                        continue;
                    }
                    if preferred == Some(area.id) {
                        chosen = Some((area.id, position));
                        break;
                    }
                    if distance < best && !stop.is_finite() {
                        chosen = Some((area.id, position));
                        best = distance;
                    }
                }
                if self.mandatory && chosen.is_none() {
                    chosen = fallback;
                }
                selected[i] = chosen.map(|(id, _)| id);
                result[i] = chosen.map_or(desired[i], |(_, offset)| offset);
            }
            if self.enabled != [true, true] || before == result {
                break;
            }
        }
        (LayoutVector2D::new(result[0], result[1]), selected)
    }
}
