/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Shared geometry for DOM Range, selection backgrounds and insertion carets.

use std::ops::Range;

use app_units::Au;
use itertools::Either;
use servo_base::text::Utf32CodeUnits;
use style::logical_geometry::WritingMode;

use super::TextFragment;
use crate::geom::PhysicalRect;

impl TextFragment {
    /// Map an intersecting, transformed character interval to physical layout
    /// coordinates. A collapsed range has zero length along the inline axis.
    pub(crate) fn rect_for_text_range(
        &self,
        range: &Range<Utf32CodeUnits>,
        mode: WritingMode,
    ) -> PhysicalRect<Au> {
        let mut rect = self.base.rect();
        let run = &self.character_range_in_dom_node;
        if range.start <= run.start && range.end >= run.end && !range.is_empty() {
            return rect;
        }

        let rtl = self.glyphs.first().is_some_and(|slice| slice.is_rtl());
        let (origin, size) = if mode.is_vertical() {
            (&mut rect.origin.y, &mut rect.size.height)
        } else {
            (&mut rect.origin.x, &mut rect.size.width)
        };
        let (start, end) = self.range_advances(range, rtl, *size);
        *origin += if Self::reverses_advance(mode, rtl) {
            *size - end
        } else {
            start
        };
        *size = end - start;
        rect
    }

    /// Resolve both edges in a single logical-order walk. Skip whole shaped
    /// stores using cached advances, including spacing added by justification.
    /// Only the stores containing the boundaries need a glyph walk.
    fn range_advances(&self, range: &Range<Utf32CodeUnits>, rtl: bool, extent: Au) -> (Au, Au) {
        let run = &self.character_range_in_dom_node;
        if range.end <= run.start {
            return (Au(0), Au(0));
        }
        if range.start >= run.end {
            return (extent, extent);
        }
        let mut start = (range.start <= run.start).then_some(Au(0));
        let through_end = range.end >= run.end;
        let mut position = run.start;
        let mut advance = Au(0);
        let slices = self.glyphs.iter();
        let slices = if rtl {
            Either::Left(slices.rev())
        } else {
            Either::Right(slices)
        };
        for slice in slices {
            let next = position + slice.character_count();
            if next <= range.start || (start.is_some() && next <= range.end) {
                advance += slice.total_advance()
                    + self.justification_adjustment * slice.total_word_separators() as i32;
                position = next;
                continue;
            }
            let glyphs = slice.glyphs();
            let glyphs = if rtl {
                Either::Left(glyphs.rev())
            } else {
                Either::Right(glyphs)
            };
            for glyph in glyphs {
                let count = glyph.character_count();
                let next = position + count;
                let mut width = glyph.advance();
                if glyph.char_is_word_separator() {
                    width += self.justification_adjustment;
                }
                // Test strict inequality to include zero-count glyphs that
                // belong to the preceding cluster, and never divide by zero.
                let edge = |offset: Utf32CodeUnits| {
                    advance + width.scale_by((offset - position).0 as f32 / count.0 as f32)
                };
                if start.is_none() && next > range.start {
                    let first = edge(range.start);
                    if through_end {
                        return (first, extent);
                    }
                    start = Some(first);
                }
                if next > range.end {
                    let end = edge(range.end);
                    return (start.unwrap_or(end), end);
                }
                advance += width;
                position = next;
            }
        }
        (
            start.unwrap_or(advance),
            if through_end { extent } else { advance },
        )
    }
}
