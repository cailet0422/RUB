/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use app_units::Au;
use bitflags::bitflags;
use fonts::{ShapedTextSlice, TrailingWhiteSpace};
use itertools::Either;
use servo_base::text::Utf32CodeUnits;
use smallvec::SmallVec;
use style::Zero;
use style::computed_values::position::T as Position;
use style::values::computed::BaselineShift;
use style::values::generics::box_::BaselineShiftKeyword;
use style::values::specified::align::AlignFlags;
use style::values::specified::box_::DisplayOutside;
use unicode_bidi::{BidiInfo, Level};

use super::inline_box::{InlineBoxContainerState, InlineBoxIdentifier};
use super::{InlineFormattingContextLayout, LineBlockSizes, line_height};
use crate::cell::ArcRefCell;
use crate::containing_block::ContainingBlock;
use crate::flow::inline::text_run::{FontAndScriptInfo, SharedTextRunData};
use crate::fragment_tree::{
    BaseFragment, BaseFragmentInfo, BoxFragment, Fragment, FragmentAndLogicalRect,
    FragmentChildren, FragmentFlags, PhysicalBoxSides, TextFragment, WithLogicalRect,
};
use crate::geom::{LogicalRect, LogicalSides, LogicalVec2, PhysicalRect};
use crate::positioned::{
    AbsolutelyPositionedBox, PositioningContext, PositioningContextLength, StaticPositionRect,
    relative_adjustement,
};

pub(super) struct LineMetrics {
    /// The block offset of the line start in the containing
    /// [`crate::flow::InlineFormattingContext`].
    pub block_offset: Au,

    /// The block size of this line.
    pub block_size: Au,

    /// The block offset of this line's baseline from [`Self::block_offset`].
    pub baseline_block_offset: Au,
}

bitflags! {
    struct LineLayoutInlineContainerFlags: u8 {
        /// The containing block's inline-start padding, border, and margin of this inline
        /// box were encoutered when processing this piece of the box.
        const HAD_INLINE_START_PBM = 1 << 2;
        /// The containing block's inline-end padding, border, and margin of this inline
        /// box were encoutered when processing this piece of the box.
        const HAD_INLINE_END_PBM = 1 << 3;
    }
}

/// The state used when laying out a collection of [`LineItem`]s into a line. This state is stored
/// per-inline container. For instance, when laying out the conents of a `<span>` a fresh
/// [`LineItemLayoutInlineContainerState`] is pushed onto [`LineItemLayout`]'s stack of states.
pub(super) struct LineItemLayoutInlineContainerState {
    /// If this inline container is not the root inline container, the identifier of the [`super::InlineBox`]
    /// that is currently being laid out.
    pub identifier: Option<InlineBoxIdentifier>,

    /// The fragments and their associated logical rectangles
    fragments_and_logical_rect: Vec<FragmentAndLogicalRect>,

    /// The current inline advance of the layout in the coordinates of this inline box.
    pub inline_advance: Au,

    /// Flags which track various features during layout.
    flags: LineLayoutInlineContainerFlags,

    /// The offset of the parent, relative to the start position of the line, including any block
    /// and leading padding, border, and margin (in the writing mode of the containing block).
    pub parent_offset: LogicalVec2<Au>,

    /// The block offset of the parent's baseline relative to the block start of the line. This
    /// is often the same as [`Self::parent_offset`], but can be different for the root
    /// element.
    pub baseline_offset: Au,

    /// The adjustment to this inline container's final position due to relative positioning.
    /// This is used to find the offset from the line start for floats, which are positioned
    /// relative to the inline formatting context itself.
    relative_offset: LogicalVec2<Au>,

    /// If this inline box establishes a containing block for positioned elements, this
    /// is a fresh positioning context to contain them. Otherwise, this holds the starting
    /// offset in the *parent* positioning context so that static positions can be updated
    /// at the end of layout.
    pub positioning_context_or_start_offset_in_parent:
        Either<PositioningContext, PositioningContextLength>,
}

impl LineItemLayoutInlineContainerState {
    fn new(
        identifier: Option<InlineBoxIdentifier>,
        parent_offset: LogicalVec2<Au>,
        relative_offset: LogicalVec2<Au>,
        baseline_offset: Au,
        positioning_context_or_start_offset_in_parent: Either<
            PositioningContext,
            PositioningContextLength,
        >,
        flags: LineLayoutInlineContainerFlags,
    ) -> Self {
        Self {
            identifier,
            fragments_and_logical_rect: Vec::new(),
            inline_advance: Au::zero(),
            flags,
            parent_offset,
            baseline_offset,
            relative_offset,
            positioning_context_or_start_offset_in_parent,
        }
    }

    fn root(starting_inline_advance: Au, baseline_offset: Au) -> Self {
        let mut state = Self::new(
            None,
            LogicalVec2::zero(),
            LogicalVec2::zero(),
            baseline_offset,
            Either::Right(PositioningContextLength::zero()),
            LineLayoutInlineContainerFlags::empty(),
        );
        state.inline_advance = starting_inline_advance;
        state
    }
}

/// The second phase of [`super::InlineFormattingContext`] layout: once items are gathered
/// for a line, we must lay them out and create fragments for them, properly positioning them
/// according to their baselines and also handling absolutely positioned children.
pub(super) struct LineItemLayout<'layout_data, 'layout> {
    /// The state of the overall [`super::InlineFormattingContext`] layout.
    layout: &'layout mut InlineFormattingContextLayout<'layout_data>,

    /// The set of [`LineItemLayoutInlineContainerState`] created while laying out items
    /// on this line. This does not include the current level of recursion.
    pub state_stack: Vec<LineItemLayoutInlineContainerState>,

    /// The current [`LineItemLayoutInlineContainerState`].
    pub current_state: LineItemLayoutInlineContainerState,

    /// The metrics of this line, which should remain constant throughout the
    /// layout process.
    pub line_metrics: LineMetrics,

    /// The amount of space to add to each justification opportunity in order to implement
    /// `text-align: justify`.
    pub justification_adjustment: Au,

    /// Whether this is a phantom line box.
    /// <https://drafts.csswg.org/css-inline-3/#invisible-line-boxes>
    is_phantom_line: bool,

    /// Whether this line contains only a block-level box.
    for_block_level: bool,

    /// The cumulative relative offset of all the current inline boxes due to relative positioning.
    cumulative_relative_offset: LogicalVec2<Au>,
}

impl LineItemLayout<'_, '_> {
    pub(super) fn layout_line_items(
        layout: &mut InlineFormattingContextLayout,
        line_items: Vec<LineItem>,
        start_position: LogicalVec2<Au>,
        effective_block_advance: &LineBlockSizes,
        justification_adjustment: Au,
        is_phantom_line: bool,
        for_block_level: bool,
    ) -> Vec<FragmentAndLogicalRect> {
        let baseline_offset = effective_block_advance.find_baseline_offset();
        LineItemLayout {
            layout,
            state_stack: Vec::new(),
            current_state: LineItemLayoutInlineContainerState::root(
                start_position.inline,
                baseline_offset,
            ),
            line_metrics: LineMetrics {
                block_offset: start_position.block,
                block_size: effective_block_advance.resolve(),
                baseline_block_offset: baseline_offset,
            },
            justification_adjustment,
            is_phantom_line,
            for_block_level,
            cumulative_relative_offset: LogicalVec2::zero(),
        }
        .layout(line_items)
    }

    /// Start and end inline boxes in tree order, so that it reflects the given inline box.
    fn prepare_layout_for_inline_box(&mut self, new_inline_box: Option<InlineBoxIdentifier>) {
        if new_inline_box == self.current_state.identifier {
            return;
        }
        // Optimize the case where we are moving to the root of the inline box stack.
        let Some(new_inline_box) = new_inline_box else {
            while !self.state_stack.is_empty() {
                self.end_inline_box();
            }
            return;
        };

        let (close, open) = self
            .layout
            .ifc
            .inline_boxes
            .get_path(self.current_state.identifier, new_inline_box);
        for _ in 0..close {
            self.end_inline_box();
        }
        for identifier in open.iter().rev() {
            self.start_inline_box(identifier);
        }
    }

    /// If the inline formatting context that this line is being laid out for had
    /// right-to-left content, reorder the line contents according to their pre-calculated
    /// BiDi levels.
    ///
    /// Returns an iterator over the line contents.
    fn reorder_line_items_for_bidi(
        &self,
        mut line_items: Vec<LineItem>,
    ) -> impl Iterator<Item = LineItem> + use<> {
        // UAX #9 L2 yields visual left-to-right order, whereas layout advances
        // from inline-start to inline-end. Combining the two directions lets a
        // uniform line use the existing vector in either direction.
        let line_is_rtl = !self.containing_block().style.writing_mode.is_bidi_ltr();
        let iterator = |items: Vec<LineItem>, visual_is_reversed: bool| {
            if line_is_rtl == visual_is_reversed {
                Either::Left(items.into_iter())
            } else {
                Either::Right(items.into_iter().rev())
            }
        };
        if !self.layout.ifc.has_right_to_left_content || line_items.len() < 2 {
            return iterator(line_items, false);
        }

        let mut last_level = Level::ltr();
        let item_levels = line_items.iter().map(|item| {
            let level = match item {
                LineItem::TextRun(_, text_run) => text_run.info.font_info.bidi_level,
                LineItem::Atomic(_, atomic) => atomic.bidi_level,
                LineItem::AbsolutelyPositioned(_, absolute) => {
                    absolute.bidi_level.unwrap_or(last_level)
                },
                LineItem::Tab { bidi_level, .. } => *bidi_level,
                // Keep markers neutral for L2. Resolve their physical edges
                // once the content permutation is known.
                LineItem::InlineStartBoxPaddingBorderMargin(_) |
                LineItem::InlineEndBoxPaddingBorderMargin(_) |
                LineItem::Float(..) |
                LineItem::BlockLevel(..) => last_level,
            };
            last_level = level;
            level
        });
        // Keep short runs on the stack. The full embedding levels are
        // required for mixed lines, even when two levels have equal parity.
        let mut inline = [Level::ltr(); 32];
        let heap;
        let levels = if line_items.len() <= inline.len() {
            for (slot, level) in inline.iter_mut().zip(item_levels) {
                *slot = level;
            }
            &inline[..line_items.len()]
        } else {
            heap = item_levels.collect::<Vec<_>>();
            &heap[..]
        };
        // L2 reverses a single-level line exactly when the level is odd.
        if levels.iter().all(|&level| level == levels[0]) {
            return iterator(line_items, levels[0].is_rtl());
        }
        let mut order = BidiInfo::reorder_visual(levels);
        place_bidi_inline_edges(&line_items, &mut order, line_is_rtl);
        sort_by_indices_in_place(&mut line_items, order);
        iterator(line_items, false)
    }

    pub(super) fn layout(&mut self, mut line_items: Vec<LineItem>) -> Vec<FragmentAndLogicalRect> {
        // Merge in logical order before bidi reordering. Only adjacent runs
        // sharing the same level can become one visual item.
        line_items.dedup_by(|next, previous| match (previous, next) {
            (LineItem::TextRun(a, first), LineItem::TextRun(b, last)) if a == b => {
                first.try_append_on_line(last)
            },
            _ => false,
        });
        let line_item_iterator = self.reorder_line_items_for_bidi(line_items);
        for item in line_item_iterator.into_iter().by_ref() {
            // When preparing to lay out a new line item, start and end inline boxes, so that the current
            // inline box state reflects the item's parent. Items in the line are not necessarily in tree
            // order due to BiDi and other reordering so the inline box of the item could potentially be
            // any in the inline formatting context.
            self.prepare_layout_for_inline_box(item.inline_box_identifier());

            match item {
                LineItem::InlineStartBoxPaddingBorderMargin(state) => {
                    if state.writing_direction_reversed {
                        self.current_state
                            .flags
                            .insert(LineLayoutInlineContainerFlags::HAD_INLINE_END_PBM);
                    }
                },
                LineItem::InlineEndBoxPaddingBorderMargin(state) => {
                    if !state.writing_direction_reversed {
                        self.current_state
                            .flags
                            .insert(LineLayoutInlineContainerFlags::HAD_INLINE_END_PBM);
                    }
                },
                LineItem::TextRun(_, text_run) => self.layout_text_run(text_run),
                LineItem::Atomic(_, atomic) => self.layout_atomic(atomic),
                LineItem::AbsolutelyPositioned(_, absolute) => self.layout_absolute(absolute),
                LineItem::Float(_, float) => self.layout_float(float),
                LineItem::BlockLevel(_, block_level) => self.layout_block_level(block_level),
                LineItem::Tab { advance, .. } => self.layout_tab(advance),
            }
        }

        // Move back to the root of the inline box tree, so that all boxes are ended.
        self.prepare_layout_for_inline_box(None);

        std::mem::take(&mut self.current_state.fragments_and_logical_rect)
    }

    fn current_positioning_context_mut(&mut self) -> &mut PositioningContext {
        if let Either::Left(ref mut positioning_context) = self
            .current_state
            .positioning_context_or_start_offset_in_parent
        {
            return positioning_context;
        }
        self.state_stack
            .iter_mut()
            .rev()
            .find_map(
                |state| match state.positioning_context_or_start_offset_in_parent {
                    Either::Left(ref mut positioning_context) => Some(positioning_context),
                    Either::Right(_) => None,
                },
            )
            .unwrap_or(self.layout.positioning_context)
    }

    fn start_inline_box(&mut self, identifier: &InlineBoxIdentifier) {
        let inline_box_state =
            &*self.layout.inline_box_states[identifier.index_in_inline_boxes as usize];
        let ifc = self.layout.ifc;
        let inline_box = ifc.inline_boxes.get(identifier);
        let inline_box = &*(inline_box.borrow());

        let space_above_baseline = inline_box_state.calculate_space_above_baseline();
        let block_start_offset =
            self.calculate_inline_box_block_start(inline_box_state, space_above_baseline);

        let leading_edge_on_line = inline_box_state.leading_edge_on_current_line.take();
        let flags = if leading_edge_on_line {
            LineLayoutInlineContainerFlags::HAD_INLINE_START_PBM
        } else {
            LineLayoutInlineContainerFlags::empty()
        };

        let apply_leading_edge_pbm =
            !self.for_block_level && (inline_box_state.should_clone_pbm() || leading_edge_on_line);
        let leading_pbm = if apply_leading_edge_pbm {
            inline_box_state.pbm_inline_start()
        } else {
            Au::zero()
        };

        let positioning_context_or_start_offset_in_parent =
            match PositioningContext::new_for_layout_box_base(&inline_box.base) {
                Some(positioning_context) => Either::Left(positioning_context),
                None => Either::Right(self.current_positioning_context_mut().len()),
            };

        let containing_block = self.layout.containing_block();
        let style = &inline_box.base.style;
        let relative_offset = if style.get_box().position == Position::Relative {
            relative_adjustement(style, containing_block)
        } else {
            LogicalVec2::zero()
        };

        let parent_offset = LogicalVec2 {
            inline: self.current_state.inline_advance +
                self.current_state.parent_offset.inline +
                leading_pbm,
            block: block_start_offset,
        };

        self.cumulative_relative_offset += relative_offset;
        let outer_state = std::mem::replace(
            &mut self.current_state,
            LineItemLayoutInlineContainerState::new(
                Some(*identifier),
                parent_offset,
                relative_offset,
                block_start_offset + space_above_baseline,
                positioning_context_or_start_offset_in_parent,
                flags,
            ),
        );

        self.state_stack.push(outer_state);
    }

    fn end_inline_box(&mut self) {
        let outer_state = self.state_stack.pop().expect("Ended unknown inline box");
        let inner_state = std::mem::replace(&mut self.current_state, outer_state);
        self.cumulative_relative_offset -= inner_state.relative_offset;

        let identifier = inner_state.identifier.expect("Ended unknown inline box");
        let inline_box_state =
            &*self.layout.inline_box_states[identifier.index_in_inline_boxes as usize];
        let ifc = self.layout.ifc;
        let inline_box = ifc.inline_boxes.get(&identifier);
        let inline_box = &*(inline_box.borrow());

        let containing_block = self.layout.containing_block();
        let containing_block_writing_mode = containing_block.style.writing_mode;

        let mut padding = inline_box_state.pbm.padding;
        let mut border = inline_box_state.pbm.border;
        let mut margin = inline_box_state.pbm.margin.auto_is(Au::zero);
        // PBM must not be cloned onto lines that exist only to support a block-level box.
        // See https://github.com/w3c/csswg-drafts/issues/14104
        if self.for_block_level {
            padding = LogicalSides::zero();
            border = LogicalSides::zero();
            margin = LogicalSides::zero();
        } else if !inline_box_state.should_clone_pbm() {
            let had_start = inner_state
                .flags
                .contains(LineLayoutInlineContainerFlags::HAD_INLINE_START_PBM);
            let had_end = inner_state
                .flags
                .contains(LineLayoutInlineContainerFlags::HAD_INLINE_END_PBM);

            if !had_start {
                padding.inline_start = Au::zero();
                border.inline_start = Au::zero();
                margin.inline_start = Au::zero();
            }
            if !had_end {
                padding.inline_end = Au::zero();
                border.inline_end = Au::zero();
                margin.inline_end = Au::zero();
            }
        }
        let pbm_sums = padding + border + margin;

        // Make `content_rect` relative to the parent Fragment.
        let content_rect = LogicalRect {
            start_corner: LogicalVec2 {
                inline: self.current_state.inline_advance + pbm_sums.inline_start,
                block: inner_state.parent_offset.block - self.current_state.parent_offset.block,
            } + inner_state.relative_offset,
            size: LogicalVec2 {
                inline: inner_state.inline_advance,
                block: if self.is_phantom_line {
                    Au::zero()
                } else {
                    inline_box_state.base.font_metrics.line_gap
                },
            },
        };

        let mut fragment = BoxFragment::new_with_writing_mode_override(
            inline_box.base.base_fragment_info,
            inline_box.base.style.clone(),
            FragmentChildren::Logical(inner_state.fragments_and_logical_rect),
            // Previously all the fragment's children were positioned relative to the linebox,
            // but they need to be made relative to this fragment.
            content_rect.as_physical_deprecated(containing_block),
            PhysicalBoxSides::from_logical(padding, border, margin, containing_block_writing_mode),
            None, /* specific_layout_info */
            containing_block_writing_mode,
        );
        if self.for_block_level {
            fragment.base.flags.insert(FragmentFlags::DO_NOT_PAINT);
        }

        match inner_state.positioning_context_or_start_offset_in_parent {
            Either::Left(mut positioning_context) => {
                positioning_context
                    .layout_collected_children(self.layout.layout_context, &mut fragment);
                positioning_context.adjust_static_position_of_hoisted_fragments(
                    &content_rect,
                    containing_block_writing_mode,
                    PositioningContextLength::zero(),
                );
                self.current_positioning_context_mut()
                    .append(positioning_context);
            },
            Either::Right(start_offset) => {
                self.current_positioning_context_mut()
                    .adjust_static_position_of_hoisted_fragments(
                        &content_rect,
                        containing_block_writing_mode,
                        start_offset,
                    );
            },
        }

        self.current_state.inline_advance += inner_state.inline_advance + pbm_sums.inline_sum();

        let fragment = Fragment::Box(Arc::new(fragment));
        inline_box.base.add_fragment(fragment.clone());
        self.current_state
            .fragments_and_logical_rect
            .push(FragmentAndLogicalRect::new(fragment, content_rect));
    }

    fn calculate_inline_box_block_start(
        &self,
        inline_box_state: &InlineBoxContainerState,
        space_above_baseline: Au,
    ) -> Au {
        if self.is_phantom_line {
            return Au::zero();
        };
        let font_metrics = &inline_box_state.base.font_metrics;
        let style = &inline_box_state.base.style;
        let line_gap = font_metrics.line_gap;

        // The baseline offset that we have in `Self::baseline_offset` is relative to the line
        // baseline, so we need to make it relative to the line block start.
        match inline_box_state.base.style.get_baseline_shift() {
            BaselineShift::Keyword(BaselineShiftKeyword::Top) => {
                let line_height = line_height(style, font_metrics, &inline_box_state.base.flags);
                (line_height - line_gap).scale_by(0.5)
            },
            BaselineShift::Keyword(BaselineShiftKeyword::Center) => {
                (self.line_metrics.block_size - line_gap).scale_by(0.5)
            },
            BaselineShift::Keyword(BaselineShiftKeyword::Bottom) => {
                let line_height = line_height(style, font_metrics, &inline_box_state.base.flags);
                let half_leading = (line_height - line_gap).scale_by(0.5);
                self.line_metrics.block_size - line_height + half_leading
            },
            _ => {
                self.line_metrics.baseline_block_offset + inline_box_state.base.baseline_offset -
                    space_above_baseline
            },
        }
    }

    fn layout_text_run(&mut self, text_item: TextRunLineItem) {
        let inline_advance = if let Some(slice) = &text_item.text {
            let mut advance = slice.total_advance();
            if !self.justification_adjustment.is_zero() {
                advance += self
                    .justification_adjustment
                    .scale_by(slice.total_word_separators() as f32);
            }
            advance
        } else if text_item.is_empty_for_text_cursor {
            Au::zero()
        } else {
            return;
        };

        // The block start of the TextRun is often zero (meaning it has the same font metrics as the
        // inline box's strut), but for children of the inline formatting context root or for
        // fallback fonts that use baseline relative alignment, it might be different.
        let font_metrics = text_item.info.font_info.font.metrics();
        let start_corner = LogicalVec2 {
            inline: self.current_state.inline_advance,
            block: self.current_state.baseline_offset -
                font_metrics.ascent -
                self.current_state.parent_offset.block,
        };
        let content_rect = LogicalRect {
            start_corner,
            size: LogicalVec2 {
                block: font_metrics.line_gap,
                inline: inline_advance,
            },
        };

        let font_key = text_item.info.font_info.font.key(
            self.layout.layout_context.painter_id,
            &self.layout.layout_context.font_context,
        );

        self.current_state.inline_advance += inline_advance;
        self.current_state
            .fragments_and_logical_rect
            .push(FragmentAndLogicalRect::new(
                Fragment::Text(Arc::new(TextFragment {
                    base: BaseFragment::new(text_item.base_fragment_info, PhysicalRect::zero()),
                    run_data: text_item.text_fragment_run_data,
                    font_metrics: font_metrics.clone(),
                    font_key,
                    upright_glyphs: text_item.info.upright_glyphs,
                    glyphs: text_item.text,
                    justification_adjustment: self.justification_adjustment,
                    character_range_in_dom_node: text_item.character_range_in_dom_node,
                    is_empty_for_text_cursor: text_item.is_empty_for_text_cursor,
                })),
                content_rect,
            ));
    }

    fn layout_atomic(&mut self, atomic: AtomicLineItem) {
        // The initial `start_corner` of the Fragment is only the PaddingBorderMargin sum start
        // offset, which is the sum of the start component of the padding, border, and margin.
        // This needs to be added to the calculated block and inline positions.
        // Make the final result relative to the parent box.
        let containing_block = self.containing_block();
        let ifc_writing_mode = containing_block.style.writing_mode;
        let content_rect = {
            let atomic_fragment = &atomic.fragment;
            let block_start = atomic.calculate_block_start(&self.line_metrics);
            let padding_border_margin_sides = LogicalSides::from_physical(
                &atomic_fragment.padding_border_margin(),
                ifc_writing_mode,
            );

            let mut atomic_offset = LogicalVec2 {
                inline: self.current_state.inline_advance +
                    padding_border_margin_sides.inline_start,
                block: block_start - self.current_state.parent_offset.block +
                    padding_border_margin_sides.block_start,
            };

            let style = atomic_fragment.style();
            if style.get_box().position == Position::Relative {
                atomic_offset += relative_adjustement(&style, containing_block);
            }

            // Reconstruct a logical rectangle relative to the inline box container that will be used
            // after the inline box is processed to find a final physical rectangle.
            LogicalRect {
                start_corner: atomic_offset,
                size: LogicalVec2::from_physical_size(
                    &atomic_fragment.content_rect().size,
                    ifc_writing_mode,
                ),
            }
        };

        let mut positioning_context = atomic.positioning_context;
        positioning_context.adjust_static_position_of_hoisted_fragments(
            &content_rect,
            containing_block.style.writing_mode,
            PositioningContextLength::zero(),
        );
        self.current_positioning_context_mut()
            .append(positioning_context);

        self.current_state.inline_advance += atomic.size.inline;

        self.current_state
            .fragments_and_logical_rect
            .push(FragmentAndLogicalRect::new(
                Fragment::Box(atomic.fragment),
                content_rect,
            ));
    }

    fn layout_absolute(&mut self, absolute: AbsolutelyPositionedLineItem) {
        let absolutely_positioned_box = (*absolute.absolutely_positioned_box).borrow();
        let style = absolutely_positioned_box.context.style();

        // From https://drafts.csswg.org/css2/#abs-non-replaced-width
        // > The static-position containing block is the containing block of a
        // > hypothetical box that would have been the first box of the element if its
        // > specified position value had been static and its specified float had been
        // > none. (Note that due to the rules in section 9.7 this hypothetical
        // > calculation might require also assuming a different computed value for
        // > display.)
        //
        // This box is different based on the original `display` value of the
        // absolutely positioned element. If it's `inline` it would be placed inline
        // at the top of the line, but if it's block it would be placed in a new
        // block position after the linebox established by this line.
        let block_position = self.layout.placement_state.current_margin.solve() -
            self.current_state.parent_offset.block;
        let initial_start_corner =
            if style.get_box().original_display.outside() == DisplayOutside::Inline {
                // Top of the line at the current inline position.
                LogicalVec2 {
                    inline: self.current_state.inline_advance,
                    block: block_position,
                }
            } else {
                // After the bottom of the line at the start of the inline formatting context.
                // Note that phantom lines are treated as being zero-height for this purpose.
                // <https://drafts.csswg.org/css-inline-3/#invisible-line-boxes>
                LogicalVec2 {
                    inline: -self.current_state.parent_offset.inline,
                    block: if absolute.preceding_line_content_would_produce_phantom_line {
                        block_position
                    } else {
                        block_position + self.line_metrics.block_size
                    },
                }
            };

        // A block-level hypothetical child can occur after inline content.
        // Its static rectangle still spans the block container's inline axis.
        let containing_block = self.containing_block();
        let block_level = style.get_box().original_display.outside() != DisplayOutside::Inline;
        let containing_block_writing_mode = containing_block.style.writing_mode;
        let static_position_rect = LogicalRect {
            start_corner: initial_start_corner,
            size: LogicalVec2 {
                inline: if block_level { containing_block.inline_size() } else { Au::zero() },
                block: Au::zero(),
            },
        };

        let hoisted_box = AbsolutelyPositionedBox::to_hoisted(
            absolute.absolutely_positioned_box.clone(),
            StaticPositionRect::new(static_position_rect, containing_block_writing_mode),
            (!block_level).then_some(LogicalVec2 {
                inline: AlignFlags::START,
                block: AlignFlags::START,
            }),
            containing_block_writing_mode,
        );

        let hoisted_fragment = hoisted_box.fragment.clone();
        self.current_positioning_context_mut().push(hoisted_box);
        self.current_state
            .fragments_and_logical_rect
            .push(FragmentAndLogicalRect::new(
                Fragment::AbsoluteOrFixedPositionedPlaceholder(hoisted_fragment),
                LogicalRect::zero(),
            ));
    }

    fn layout_float(&mut self, mut float: FloatLineItem) {
        // The `BoxFragment` for this float is positioned relative to the IFC, so we need
        // to move it to be positioned relative to our parent InlineBox line item. Float
        // fragments are children of these InlineBoxes and not children of the inline
        // formatting context, so that they are parented properly for StackingContext
        // properties such as opacity & filters.
        let offset = LogicalVec2 {
            inline: Au::zero(),
            block: -self.line_metrics.block_offset,
        } - self.current_state.parent_offset -
            self.cumulative_relative_offset;
        float.fragment.logical_rect.start_corner += offset;

        self.current_state
            .fragments_and_logical_rect
            .push(float.fragment.map_fragment(Fragment::Float));
    }

    fn layout_block_level(&mut self, mut block_level: FragmentAndLogicalRect) {
        let content_rect = &mut block_level.logical_rect;
        // Block-level boxes are always placed at the logical origin of the line.
        content_rect.start_corner.inline -= self.current_state.parent_offset.inline;
        content_rect.start_corner.block -= self.line_metrics.block_offset;
        self.current_state
            .fragments_and_logical_rect
            .push(block_level);
    }

    #[inline]
    fn containing_block(&self) -> &ContainingBlock<'_> {
        self.layout.containing_block()
    }

    fn layout_tab(&mut self, advance: Au) {
        self.current_state.inline_advance += advance;
    }
}

pub(super) enum LineItem {
    InlineStartBoxPaddingBorderMargin(Rc<InlineBoxContainerState>),
    InlineEndBoxPaddingBorderMargin(Rc<InlineBoxContainerState>),
    TextRun(Option<InlineBoxIdentifier>, TextRunLineItem),
    Atomic(Option<InlineBoxIdentifier>, AtomicLineItem),
    AbsolutelyPositioned(Option<InlineBoxIdentifier>, AbsolutelyPositionedLineItem),
    Float(Option<InlineBoxIdentifier>, FloatLineItem),
    BlockLevel(Option<InlineBoxIdentifier>, FragmentAndLogicalRect),
    Tab {
        inline_box_identifier: Option<InlineBoxIdentifier>,
        advance: Au,
        bidi_level: Level,
        conditionally_hangs: bool,
    },
}

impl LineItem {
    pub(crate) fn is_in_flow_content(&self) -> bool {
        matches!(
            self,
            Self::TextRun(..) | Self::Atomic(..) | Self::BlockLevel(..)
        )
    }

    fn inline_box_identifier(&self) -> Option<InlineBoxIdentifier> {
        match self {
            LineItem::InlineStartBoxPaddingBorderMargin(state) => Some(state.identifier),
            LineItem::InlineEndBoxPaddingBorderMargin(state) => Some(state.identifier),
            LineItem::TextRun(identifier, _) => *identifier,
            LineItem::Atomic(identifier, _) => *identifier,
            LineItem::AbsolutelyPositioned(identifier, _) => *identifier,
            LineItem::Float(identifier, _) => *identifier,
            LineItem::BlockLevel(identifier, _) => *identifier,
            LineItem::Tab {
                inline_box_identifier,
                ..
            } => *inline_box_identifier,
        }
    }

    pub(super) fn trim_whitespace_at_start(&mut self, whitespace_trimmed: &mut Au) -> bool {
        match self {
            LineItem::InlineStartBoxPaddingBorderMargin(_) => true,
            LineItem::InlineEndBoxPaddingBorderMargin(_) => true,
            LineItem::TextRun(_, item) => item.trim_whitespace_at_start(whitespace_trimmed),
            LineItem::Atomic(..) => false,
            LineItem::AbsolutelyPositioned(..) => true,
            LineItem::Float(..) => true,
            LineItem::BlockLevel(..) => true,
            LineItem::Tab { .. } => false,
        }
    }
}

pub(super) struct TextRunLineItem {
    pub text_fragment_run_data: Arc<SharedTextRunData>,
    pub info: FontAndScriptInfo,
    pub base_fragment_info: BaseFragmentInfo,
    /// One unbreakable slice per item. Trimming can remove the slice,
    /// and an empty caret placeholder never has one.
    pub text: Option<Arc<ShapedTextSlice>>,
    /// The range of characters this [`TextRunLineItem`] represents within the text of its
    /// original DOM node (modified by text transformation).
    pub character_range_in_dom_node: Range<Utf32CodeUnits>,
    /// Whether or not this [`TextFragment`] is an empty fragment added for the
    /// benefit of placing a text cursor on an otherwise empty editable line.
    pub is_empty_for_text_cursor: bool,
}

impl TextRunLineItem {
    /// A soft wrap opportunity inside a line need not create another text
    /// fragment. Identity checks keep DOM nodes, fonts, transforms, bidi
    /// levels, inline decorations and selection coordinates separate.
    fn try_append_on_line(&mut self, next: &Self) -> bool {
        if !Arc::ptr_eq(&self.text_fragment_run_data, &next.text_fragment_run_data) ||
            !Arc::ptr_eq(&self.info.font_info, &next.info.font_info) ||
            self.info.script != next.info.script ||
            self.info.upright_glyphs != next.info.upright_glyphs ||
            self.character_range_in_dom_node.end != next.character_range_in_dom_node.start ||
            self.info.font_info.letter_spacing.is_some_and(|spacing| spacing < Au::zero()) ||
            self.info.font_info.word_spacing.is_some_and(|spacing| spacing < Au::zero())
        {
            return false;
        }
        let (Some(first), Some(last)) = (&mut self.text, &next.text) else {
            return false;
        };
        if first.is_rtl() != self.info.font_info.bidi_level.is_rtl() ||
            !first.try_append_on_line(last)
        {
            return false;
        }
        self.character_range_in_dom_node.end = next.character_range_in_dom_node.end;
        true
    }

    /// Trim the removable white space at the end of this line item.
    pub(crate) fn trim_removable_white_space_at_end(&mut self) {
        if let Some(slice) = &mut self.text {
            if slice.all_removable() {
                self.text = None;
            } else {
                slice.trim_removable_white_space();
            }
        }
    }

    fn trim_whitespace_at_start(&mut self, whitespace_trimmed: &mut Au) -> bool {
        let Some(slice) = &mut self.text else {
            return true;
        };
        if slice.all_removable() {
            *whitespace_trimmed += slice.total_advance();
            self.text = None;
            return true;
        }
        if let Some(advance) = slice.trim_leading_space() {
            *whitespace_trimmed += advance;
            // The offset map expands this one transformed space back to
            // the original sequence of DOM characters.
            self.character_range_in_dom_node.start += Utf32CodeUnits(1);
            if slice.glyph_count() == 0 {
                self.text = None;
                return true;
            }
        }
        false
    }

    /// Return trailing advances and whether any preceding content remains.
    pub(crate) fn trailing_white_space(&self) -> (TrailingWhiteSpace<Au>, bool) {
        let Some(slice) = &self.text else {
            return (TrailingWhiteSpace { hangable: Au(0), removable: Au(0) }, false);
        };
        (
            TrailingWhiteSpace {
                hangable: slice.hangable_advance(),
                removable: slice.removable_advance(),
            },
            slice.has_non_hangable_non_removable_content(),
        )
    }
}

pub(super) struct AtomicLineItem {
    pub fragment: Arc<BoxFragment>,
    pub size: LogicalVec2<Au>,
    pub positioning_context: PositioningContext,

    /// The block offset of this items' baseline relative to the baseline of the line.
    /// This will be zero for boxes with `vertical-align: top` and `vertical-align:
    /// bottom` since their baselines are calculated late in layout.
    pub baseline_offset_in_parent: Au,

    /// The offset of the baseline inside this item.
    pub baseline_offset_in_item: Au,

    /// The BiDi level of this [`AtomicLineItem`] to enable reordering.
    pub bidi_level: Level,
}

impl AtomicLineItem {
    /// Given the metrics for a line, our vertical alignment, and our block size, find a block start
    /// position relative to the top of the line.
    fn calculate_block_start(&self, line_metrics: &LineMetrics) -> Au {
        match self.fragment.style().get_baseline_shift() {
            BaselineShift::Keyword(BaselineShiftKeyword::Top) => Au::zero(),
            BaselineShift::Keyword(BaselineShiftKeyword::Center) => {
                (line_metrics.block_size - self.size.block).scale_by(0.5)
            },
            BaselineShift::Keyword(BaselineShiftKeyword::Bottom) => {
                line_metrics.block_size - self.size.block
            },

            // This covers all baseline-relative vertical alignment.
            _ => {
                let baseline = line_metrics.baseline_block_offset + self.baseline_offset_in_parent;
                baseline - self.baseline_offset_in_item
            },
        }
    }
}

pub(super) struct AbsolutelyPositionedLineItem {
    pub absolutely_positioned_box: ArcRefCell<AbsolutelyPositionedBox>,
    /// Level of the hypothetical inline box, if the paragraph requires bidi.
    pub bidi_level: Option<Level>,
    /// Whether the line would be phantom if it were to end before the abspos.
    /// This is used when computing the static position (in the block axis) of
    /// an abspos whose original display had a block outer display type.
    pub preceding_line_content_would_produce_phantom_line: bool,
}

pub(super) struct FloatLineItem {
    pub fragment: WithLogicalRect<Arc<BoxFragment>>,
    /// Whether or not this float Fragment has been placed yet. Fragments that
    /// do not fit on a line need to be placed after the hypothetical block start
    /// of the next line.
    pub needs_placement: bool,
    /// The range of indices of the absolutes that escaped this `FloatBox`.
    /// This is used to adjust their static positioning rect once the final
    /// position of this float is known.
    pub range: Range<PositioningContextLength>,
}

/// An inline split by bidi gets one set of inline edges on the line.
/// Attach those edges to the outermost visual fragments, not necessarily
/// to the fragments containing the first and last logical characters.
/// <https://drafts.csswg.org/css-break-3/#break-decoration>
fn place_bidi_inline_edges(items: &[LineItem], order: &mut [usize], line_is_rtl: bool) {
    if !items.iter().any(|item| match item {
        LineItem::InlineStartBoxPaddingBorderMargin(state) |
        LineItem::InlineEndBoxPaddingBorderMargin(state) => {
            state.has_pbm_inline_start() || state.has_pbm_inline_end()
        },
        _ => false,
    }) {
        return;
    }

    // The permutation is still in physical left-to-right order. Group edges
    // with their visual content, visiting ancestors first on the left and
    // descendants first on the right. Content never changes relative order.
    #[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
    enum Side {
        Left,
        Content,
        Right,
    }
    type VisualKey = (usize, Side, u32);
    let mut keys = SmallVec::<[VisualKey; 24]>::new();
    keys.resize(items.len(), (0, Side::Content, 0));
    for (visual, &logical) in order.iter().enumerate() {
        keys[logical].0 = visual;
    }

    let empty = items.len()..0;
    let mut extent = empty.clone();
    let mut stack = SmallVec::<[(usize, Range<usize>); 4]>::new();
    let close = |keys: &mut [VisualKey],
                 start: Option<usize>,
                 end: Option<usize>,
                 extent: &mut Range<usize>| {
        // An empty inline has no content to anchor to. Preserve its original
        // place and include it in the visual extent of its parent.
        let empty = extent.start >= extent.end;
        for index in [start, end].into_iter().flatten() {
            if empty {
                extent.start = extent.start.min(keys[index].0);
                extent.end = extent.end.max(keys[index].0 + 1);
                continue;
            }
            let (state, is_end) = match &items[index] {
                LineItem::InlineStartBoxPaddingBorderMargin(state) => (state, false),
                LineItem::InlineEndBoxPaddingBorderMargin(state) => (state, true),
                _ => unreachable!(),
            };
            let id = state.identifier.index_in_inline_boxes;
            keys[index] = if is_end ^ line_is_rtl ^ state.writing_direction_reversed {
                (extent.end - 1, Side::Right, !id)
            } else {
                (extent.start, Side::Left, id)
            };
        }
    };

    // A wrapped line may begin or end inside an inline, so either edge can
    // be absent. Fold each visual extent into the parent as we leave it.
    for (index, item) in items.iter().enumerate() {
        match item {
            LineItem::InlineStartBoxPaddingBorderMargin(_) => {
                stack.push((index, extent));
                extent = empty.clone();
            },
            LineItem::InlineEndBoxPaddingBorderMargin(_) => {
                let (start, outer) = stack.pop().unzip();
                close(&mut keys, start, Some(index), &mut extent);
                if let Some(outer) = outer {
                    extent.start = extent.start.min(outer.start);
                    extent.end = extent.end.max(outer.end);
                }
            },
            _ => {
                extent.start = extent.start.min(keys[index].0);
                extent.end = extent.end.max(keys[index].0 + 1);
            },
        }
    }
    for (start, outer) in stack.into_iter().rev() {
        close(&mut keys, Some(start), None, &mut extent);
        extent.start = extent.start.min(outer.start);
        extent.end = extent.end.max(outer.end);
    }
    order.sort_unstable_by_key(|&i| keys[i]);
}

/// Sort a mutable slice by the given indices array in place, reording the slice so that final
/// value of `slice[x]` is `slice[indices[x]]`.
fn sort_by_indices_in_place<T>(data: &mut [T], mut indices: Vec<usize>) {
    for idx in 0..data.len() {
        if indices[idx] == idx {
            continue;
        }

        let mut current_idx = idx;
        loop {
            let target_idx = indices[current_idx];
            indices[current_idx] = current_idx;
            if indices[target_idx] == target_idx {
                break;
            }
            data.swap(current_idx, target_idx);
            current_idx = target_idx;
        }
    }
}
