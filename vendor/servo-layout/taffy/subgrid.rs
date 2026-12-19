/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Share resolved tracks of in-flow grid items with their nested grids.
//! The input is the actual placed span, including any implicit tracks.
//! This does not feed grandchildren's intrinsic contributions back into
//! parent track sizing. See <https://drafts.csswg.org/css-grid-2/#subgrids>.

use malloc_size_of::{MallocSizeOf, MallocSizeOfOps};
use malloc_size_of_derive::MallocSizeOf;
use style::properties::ComputedValues;
use style::values::CustomIdent;
use style::values::computed::{CSSPixelLength, LengthPercentage};
use style::values::generics::grid::{
    LineNameList, LineNameListValue, RepeatCount, TrackBreadth, TrackListValue, TrackSize,
};
use style::values::specified::GenericGridTemplateComponent;
use style::{Atom, OwnedSlice};
use taffy::AbstractAxis;

use super::stylo_taffy::stylo::Gap;
use crate::style_ext::PaddingBorderMargin;

// A single element may share a large span with many overlapping siblings.
// Cap both the individual span and aggregate copied tracks/names per layout.
// Unsupported axes fall back to normal independent grid placement.
pub(super) const SHARE_BUDGET: usize = 65_536;
const MAX_TRACKS: usize = 1_024;
const MAX_NAMES: usize = 4_096;

#[derive(Debug, PartialEq, MallocSizeOf)]
struct Track {
    size: f32,
    gap_after: f32,
}

#[derive(Debug, PartialEq)]
pub(crate) struct SharedAxis {
    tracks: Vec<Track>,
    names: OwnedSlice<OwnedSlice<CustomIdent>>,
}

impl MallocSizeOf for SharedAxis {
    fn size_of(&self, ops: &mut MallocSizeOfOps) -> usize {
        // Stylo's owned slices use its own allocator reporting trait. Count
        // both buffers, excluding the interned strings shared with the DOM.
        self.tracks.size_of(ops) +
            std::mem::size_of_val(&self.names[..]) +
            self.names.iter().map(|line| std::mem::size_of_val(&line[..])).sum::<usize>()
    }
}

#[derive(Debug, Default, MallocSizeOf)]
pub(super) struct SharedTracks {
    pub columns: Option<SharedAxis>,
    pub rows: Option<SharedAxis>,
}

// Expanded names are constrained by the actual number of inherited lines.
// In particular, repeat(2147483647, ...) must not drive allocation or work.
pub(crate) fn explicit_names(list: &LineNameList<i32>, count: usize) -> Vec<&[CustomIdent]> {
    let mut lines = Vec::with_capacity(count);
    for item in list.line_names.iter().take(count + 1) {
        if lines.len() == count {
            break;
        }
        match item {
            LineNameListValue::LineNames(names) => lines.push(&names[..]),
            LineNameListValue::Repeat(repeat) if !repeat.line_names.is_empty() => {
                let repetitions = match repeat.count {
                    RepeatCount::Number(n) => n.max(0) as usize,
                    RepeatCount::AutoFill => {
                        count.saturating_sub(list.expanded_line_names_length)
                            / repeat.line_names.len()
                    },
                    RepeatCount::AutoFit => 0,
                };
                for _ in 0..repetitions.min(count - lines.len()) {
                    for names in repeat.line_names.iter() {
                        if lines.len() == count {
                            break;
                        }
                        lines.push(&names[..]);
                    }
                    if lines.len() == count {
                        break;
                    }
                }
            },
            _ => {},
        }
    }
    lines.resize(count, &[]);
    lines
}

impl SharedAxis {
    pub(super) fn new<'a>(
        sizes: impl ExactSizeIterator<Item = (f32, f32)>,
        lines: impl ExactSizeIterator<Item = &'a [Atom]>,
        axis: AbstractAxis,
        style: &ComputedValues,
        parent: &ComputedValues,
        remaining: &mut usize,
    ) -> Option<Self> {
        let count = sizes.len();
        if !(1..=MAX_TRACKS).contains(&count) || lines.len() != count + 1 {
            return None;
        }
        *remaining = remaining.checked_sub(count + 1)?;
        let position = style.get_position();
        let template = match axis {
            AbstractAxis::Inline => &position.grid_template_columns,
            AbstractAxis::Block => &position.grid_template_rows,
        };
        let GenericGridTemplateComponent::Subgrid(list) = template else {
            return None;
        };
        let mut tracks = Vec::with_capacity(count);
        for (size, gap_after) in sizes {
            if !size.is_finite() || !gap_after.is_finite() || size < 0.0 || gap_after < 0.0 {
                return None;
            }
            tracks.push(Track { size, gap_after });
        }
        let mut lines: Vec<_> = lines.collect();
        if axis == AbstractAxis::Inline
            && style.writing_mode.is_bidi_ltr() != parent.writing_mode.is_bidi_ltr()
        {
            lines.reverse();
            tracks.reverse();
            for i in 0..count {
                tracks[i].gap_after = tracks.get(i + 1).map_or(0.0, |t| t.gap_after);
            }
        }
        let names = if list.line_names.is_empty() && lines.iter().all(|line| line.is_empty()) {
            OwnedSlice::default()
        } else {
            let mut result = Vec::with_capacity(lines.len());
            let mut allowance = MAX_NAMES;
            for (inherited, local) in lines.into_iter().zip(explicit_names(list, count + 1)) {
                let length = inherited.len().checked_add(local.len())?;
                allowance = allowance.checked_sub(length)?;
                *remaining = remaining.checked_sub(length)?;
                let combined: Vec<_> = inherited
                    .iter()
                    .cloned()
                    .map(CustomIdent)
                    .chain(local.iter().cloned())
                    .collect();
                result.push(combined.into());
            }
            result.into()
        };
        Some(Self { tracks, names })
    }

    fn resolve(&self, gap: &Gap, start: f32, end: f32) -> ResolvedAxis<'_> {
        let mut gap_inset = 0.0;
        let gap = match gap {
            Gap::Normal => self.tracks.first().map_or(0.0, |track| track.gap_after),
            Gap::LengthPercentage(value) => {
                // Taffy tracks cannot have a negative size. Capping the
                // used gap at the first exhausted track keeps internal
                // line centres and the outside edges in place, even for
                // gaps larger than the parent. Apply any remaining half
                // gap to each item's internal edges during placement.
                let mut span = 0.0;
                let mut limit = f32::MAX;
                for (i, track) in self.tracks.iter().enumerate() {
                    span += track.size + track.gap_after;
                    let last = i + 1 == self.tracks.len();
                    let room = match (i == 0, last) {
                        (true, true) => continue,
                        (true, false) => 2.0 * (track.size - start) + track.gap_after,
                        (false, true) => 2.0 * (track.size - end) + self.tracks[i - 1].gap_after,
                        (false, false) => {
                            track.size + (self.tracks[i - 1].gap_after + track.gap_after) * 0.5
                        },
                    };
                    limit = limit.min(room);
                }
                let requested = value
                    .0
                    .resolve(CSSPixelLength::new((span - start - end).max(0.0)))
                    .px()
                    .max(0.0);
                let used = requested.min(limit.max(0.0));
                if requested.is_finite() {
                    gap_inset = (requested - used) * 0.5;
                }
                used
            },
        };
        // An explicit gap changes each side of its internal grid line by
        // half the difference. Charge edge decorations to the outer tracks.
        let values = self
            .tracks
            .iter()
            .enumerate()
            .map(|(i, track)| {
                let before = if i == 0 {
                    -start
                } else {
                    (self.tracks[i - 1].gap_after - gap) * 0.5
                };
                let after = if i + 1 == self.tracks.len() {
                    -end
                } else {
                    (track.gap_after - gap) * 0.5
                };
                let size = (track.size + before + after).max(0.0);
                TrackListValue::TrackSize(TrackSize::Breadth(TrackBreadth::Breadth(
                    LengthPercentage::new_length(CSSPixelLength::new(size)),
                )))
            })
            .collect();
        ResolvedAxis {
            values,
            gap,
            gap_inset,
            names: &self.names,
        }
    }
}

pub(super) struct ResolvedAxis<'a> {
    pub values: Vec<TrackListValue<LengthPercentage, i32>>,
    pub gap: f32,
    pub gap_inset: f32,
    pub names: &'a OwnedSlice<OwnedSlice<CustomIdent>>,
}

pub(super) struct ResolvedTracks<'a> {
    pub columns: Option<ResolvedAxis<'a>>,
    pub rows: Option<ResolvedAxis<'a>>,
}

impl SharedTracks {
    pub(super) fn resolve(
        &self,
        style: &ComputedValues,
        pbm: &PaddingBorderMargin,
    ) -> ResolvedTracks<'_> {
        let position = style.get_position();
        // The outer grid already positioned the child inside its margins.
        // Charge these insets to the outer tracks alongside padding and border.
        let margin = pbm.margin.auto_is(|| app_units::Au(0));
        ResolvedTracks {
            columns: self.columns.as_ref().map(|axis| {
                axis.resolve(
                    &position.column_gap,
                    (pbm.padding.inline_start + pbm.border.inline_start + margin.inline_start)
                        .to_f32_px(),
                    (pbm.padding.inline_end + pbm.border.inline_end + margin.inline_end)
                        .to_f32_px(),
                )
            }),
            rows: self.rows.as_ref().map(|axis| {
                axis.resolve(
                    &position.row_gap,
                    (pbm.padding.block_start + pbm.border.block_start + margin.block_start)
                        .to_f32_px(),
                    (pbm.padding.block_end + pbm.border.block_end + margin.block_end)
                        .to_f32_px(),
                )
            }),
        }
    }
}
