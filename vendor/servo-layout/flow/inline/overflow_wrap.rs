/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Emergency line breaking for CSS Text. Normal line-break opportunities
//! remain authoritative. Only an overflowing token needs a grapheme scan.
//! <https://drafts.csswg.org/css-text/#overflow-wrap-property>
use std::ops::Range;
use std::sync::Arc;

use app_units::Au;
use fonts::ShapedTextSlice;
use icu_segmenter::GraphemeClusterSegmenter;
use servo_base::text::{Utf8CodeUnits, Utf32CodeUnits};
use style::computed_values::overflow_wrap::T as OverflowWrap;
use style::computed_values::text_wrap_mode::T as TextWrapMode;
use style::computed_values::word_break::T as WordBreak;
use style::properties::style_structs::InheritedText;

use super::text_run::{TextRun, TextRunSegment};
use super::{InlineFormattingContext, InlineFormattingContextLayout};

/// Only `anywhere` opportunities count for min-content. Legacy
/// `word-break: break-word` acts as `overflow-wrap: anywhere`.
pub(super) fn enabled(style: &InheritedText, intrinsic: bool) -> bool {
    style.overflow_wrap == OverflowWrap::Anywhere
        || style.word_break == WordBreak::BreakWord
        || (!intrinsic && style.overflow_wrap == OverflowWrap::BreakWord)
}

/// Whitespace at an inline boundary is governed by its common ancestor.
/// Keep the contents of a nowrap child indivisible, but if it overflows
/// the current unbroken segment the boundary can still wrap.
pub(super) fn start_segment<'a>(
    layout: &mut InlineFormattingContextLayout<'a>,
    segment: &TextRunSegment,
) -> Option<Breaks<'a>> {
    let style = layout
        .current_inline_container_state()
        .style
        .get_inherited_text();
    if !enabled(style, false) {
        return None;
    }
    if style.text_wrap_mode == TextWrapMode::Wrap {
        return Some(Breaks::new(segment, layout.ifc));
    }
    let pending = &layout.current_line_segment;
    if layout.text_wrap_mode == TextWrapMode::Wrap
        && pending.has_content
        && pending.hanging_and_removable_white_space_advance() == Au(0)
        && let Some(last) = segment.runs.last()
    {
        let width = segment
            .runs
            .iter()
            .fold(Au(0), |size, run| size + run.total_advance())
            - last.removable_advance()
            - last.hangable_advance();
        if pending.inline_size + width > layout.containing_block().inline_size() {
            layout.process_soft_wrap_opportunity();
        }
    }
    None
}

/// A forward-only cursor over transformed text in a single shaped segment.
/// Don't restart at the beginning of a paragraph for each overflowing run.
pub(super) struct Breaks<'a> {
    remaining: &'a str,
    position: Utf32CodeUnits,
}

impl<'a> Breaks<'a> {
    pub(super) fn new(segment: &TextRunSegment, ifc: &'a InlineFormattingContext) -> Self {
        Self {
            remaining: ifc
                .text_content()
                .get(Utf8CodeUnits::to_usize_range(&segment.byte_range))
                .unwrap_or_default(),
            position: segment.character_range.start,
        }
    }

    fn advance_to(&mut self, end: Utf32CodeUnits) -> &'a str {
        let count = (end - self.position).0 as usize;
        let bytes = self
            .remaining
            .char_indices()
            .nth(count)
            .map_or(self.remaining.len(), |(offset, _)| offset);
        let (consumed, rest) = self.remaining.split_at(bytes);
        self.remaining = rest;
        self.position = end;
        consumed
    }

    /// Visit logical ranges that are both grapheme and glyph boundaries.
    /// A ligature may cover multiple graphemes. Combining marks and other
    /// zero-count glyphs stay with their base, even in RTL stores.
    pub(super) fn clusters(
        &mut self,
        run: &ShapedTextSlice,
        start: Utf32CodeUnits,
        mut visit: impl FnMut(Range<usize>, Au),
    ) {
        self.advance_to(start);
        let text = self.advance_to(start + run.character_count());
        let ascii = text.is_ascii();
        let mut boundaries = GraphemeClusterSegmenter::new().segment_str(text).skip(1);
        let (mut last_byte, mut next_break, mut chars) = (0, 0, 0);
        let (mut first, mut width) = (0, Au(0));
        let mut glyph = |(index, glyph): (usize, fonts::GlyphInfo<'_>)| {
            let count = glyph.character_count().0 as usize;
            if count > 0 && chars > 0 {
                while !ascii && next_break < chars {
                    let Some(end) = boundaries.next() else {
                        next_break = usize::MAX;
                        break;
                    };
                    next_break += text[last_byte..end].chars().count();
                    last_byte = end;
                }
                if ascii || chars == next_break {
                    visit(first..index, width);
                    first = index;
                    width = Au(0);
                }
            }
            chars += count;
            width += glyph.advance();
        };
        let content = run.content_glyph_count();
        if run.is_rtl() {
            run.glyphs()
                .rev()
                .take(content)
                .enumerate()
                .for_each(&mut glyph);
        } else {
            run.glyphs().take(content).enumerate().for_each(&mut glyph);
        }
        visit(first..run.glyph_count(), width);
    }

    pub(super) fn wrap(
        &mut self,
        layout: &mut InlineFormattingContextLayout,
        text: &TextRun,
        segment: &TextRunSegment,
        run: &Arc<ShapedTextSlice>,
        start: Utf32CodeUnits,
    ) -> bool {
        if !run.has_non_hangable_non_removable_content() {
            return false;
        }
        let available = layout.containing_block().inline_size();
        let available = layout
            .current_line
            .placement_among_floats
            .get()
            .map_or(available, |placement| available.min(placement.size.inline));
        let edges = &layout.cloneable_inline_box_pbm_size;
        let subsequent = available - edges.start - edges.end;
        let mut limit = available - layout.current_line_segment.inline_size - edges.end;
        if !layout.current_line.has_content {
            limit -= layout.current_line.inline_position;
        }
        let advance = run.total_advance() - run.hangable_advance() - run.removable_advance();
        let leading = if !layout.current_line.has_content && !layout.current_line_segment.has_content {
            run.leading_space_advance()
        } else {
            None
        };
        if advance - leading.unwrap_or(Au(0)) <= limit {
            return false;
        }
        // A collapsed space at line start must not occupy a separate line
        // when emergency wrapping considers individual grapheme clusters.
        let mut trimmed;
        let (run, start) = if leading.is_some() {
            trimmed = run.clone();
            let _ = trimmed.trim_leading_space();
            (&trimmed, start + Utf32CodeUnits(1))
        } else {
            (run, start)
        };
        let mut chars = start - text.run_data.character_range_in_ifc_text.start;
        let mut push = |layout: &mut InlineFormattingContextLayout, range: Range<usize>| {
            let part = if range.len() == run.glyph_count() {
                run.clone()
            } else {
                run.logical_subslice(range)
            };
            let end = chars + part.character_count();
            layout.push_shaped_text_slice_to_unbreakable_segment(
                part,
                text,
                &segment.info,
                chars..end,
            );
            chars = end;
        };
        let (mut first, mut width) = (0, Au(0));
        self.clusters(run, start, |range, advance| {
            if width + advance > limit {
                if first != range.start {
                    push(layout, first..range.start);
                    layout.process_soft_wrap_opportunity();
                    first = range.start;
                    width = Au(0);
                    limit = subsequent;
                } else if layout.current_line_segment.has_content {
                    layout.process_soft_wrap_opportunity();
                    limit = subsequent;
                }
            }
            width += advance;
        });
        push(layout, first..run.glyph_count());
        true
    }
}
