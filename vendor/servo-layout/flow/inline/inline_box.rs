/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::cell::Cell;

use app_units::Au;
use fonts::FontRef;
use layout_api::LayoutNode;
use malloc_size_of_derive::MallocSizeOf;
use script::layout_dom::ServoLayoutNode;
use servo_arc::Arc as ServoArc;
use smallvec::SmallVec;
use style::Zero;
use style::computed_values::alignment_baseline::T as AlignmentBaseline;
use style::computed_values::baseline_source::T as BaselineSource;
use style::computed_values::box_decoration_break::T as BoxDecorationBreak;
use style::context::SharedStyleContext;
use style::properties::ComputedValues;
use style::values::computed::{BaselineShift, LengthPercentage};

use super::{
    InlineContainerState, InlineContainerStateFlags, SharedInlineStyles,
    inline_container_needs_strut,
};
use crate::cell::ArcRefCell;
use crate::containing_block::ContainingBlock;
use crate::context::LayoutContext;
use crate::dom_traversal::NodeAndStyleInfo;
use crate::fragment_tree::BaseFragmentInfo;
use crate::layout_box_base::LayoutBoxBase;
use crate::style_ext::{ComputedValuesExt, LayoutStyle, PaddingBorderMargin};

#[derive(Debug, MallocSizeOf)]
pub(crate) struct InlineBox {
    pub base: LayoutBoxBase,
    /// The [`SharedInlineStyles`] for this [`InlineBox`] that are used to share styles
    /// with all [`super::TextRun`] children.
    pub(super) shared_inline_styles: SharedInlineStyles,
    /// The identifier of this inline box in the containing [`super::InlineFormattingContext`].
    pub(super) identifier: InlineBoxIdentifier,
    /// The index of the default font in the [`super::InlineFormattingContext`]'s font metrics store.
    /// This is initialized during IFC shaping.
    pub default_font: Option<FontRef>,
    /// Whether or not this [`InlineBox`] breaks shaping at the start.
    pub breaks_shaping_at_start: bool,
    /// Whether or not this [`InlineBox`] breaks shaping at the end.
    pub breaks_shaping_at_end: bool,
}

impl InlineBox {
    pub(crate) fn new(info: &NodeAndStyleInfo, context: &LayoutContext) -> Self {
        let (breaks_shaping_at_start, breaks_shaping_at_end) =
            inline_box_style_breaks_shaping(&info.style);
        Self {
            base: LayoutBoxBase::new(info.into(), info.style.clone()),
            shared_inline_styles: SharedInlineStyles::from_info_and_context(info, context),
            // This will be assigned later, when the box is actually added to the IFC.
            identifier: InlineBoxIdentifier::default(),
            default_font: None,
            breaks_shaping_at_start,
            breaks_shaping_at_end,
        }
    }

    #[inline]
    pub(crate) fn layout_style(&self) -> LayoutStyle<'_> {
        LayoutStyle::Default(&self.base.style)
    }

    pub(crate) fn repair_style(
        &mut self,
        context: &SharedStyleContext,
        node: &ServoLayoutNode,
        new_style: &ServoArc<ComputedValues>,
    ) {
        (self.breaks_shaping_at_start, self.breaks_shaping_at_end) =
            inline_box_style_breaks_shaping(new_style);

        self.base.repair_style(new_style);
        *self.shared_inline_styles.style.borrow_mut() = new_style.clone();
        *self.shared_inline_styles.selected.borrow_mut() = node.selected_style(context);
    }
}

#[derive(Debug, MallocSizeOf)]
struct InlineBoxEntry {
    inline_box: ArcRefCell<InlineBox>,
    parent: Option<InlineBoxIdentifier>,
}

#[derive(Debug, Default, MallocSizeOf)]
pub(crate) struct InlineBoxes {
    entries: Vec<InlineBoxEntry>,
}

impl InlineBoxes {
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = &ArcRefCell<InlineBox>> {
        self.entries.iter().map(|entry| &entry.inline_box)
    }

    pub(super) fn get(&self, identifier: &InlineBoxIdentifier) -> &ArcRefCell<InlineBox> {
        &self.entries[identifier.index_in_inline_boxes as usize].inline_box
    }

    pub(super) fn start_inline_box(
        &mut self,
        inline_box: ArcRefCell<InlineBox>,
        parent: Option<InlineBoxIdentifier>,
    ) -> InlineBoxIdentifier {
        assert!(self.entries.len() <= u32::MAX as usize);
        let identifier = InlineBoxIdentifier {
            index_in_inline_boxes: self.entries.len() as u32,
        };
        inline_box.borrow_mut().identifier = identifier;
        self.entries.push(InlineBoxEntry { inline_box, parent });
        identifier
    }

    /// Return the number of containers to close and the containers to open
    /// in reverse order. Every parent was inserted before its descendants.
    /// Ascending the larger index therefore reaches the common ancestor
    /// without visiting unrelated siblings, even after bidi reordering.
    pub(super) fn get_path(
        &self,
        mut from: Option<InlineBoxIdentifier>,
        to: InlineBoxIdentifier,
    ) -> (usize, SmallVec<[InlineBoxIdentifier; 4]>) {
        let mut to = Some(to);
        let mut close = 0;
        let mut open = SmallVec::new();
        while from != to {
            if from > to {
                let id = from.unwrap();
                from = self.entries[id.index_in_inline_boxes as usize].parent;
                close += 1;
            } else {
                let id = to.unwrap();
                to = self.entries[id.index_in_inline_boxes as usize].parent;
                open.push(id);
            }
        }
        (close, open)
    }
}

/// Index of an inline box in the enclosing inline formatting context.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, MallocSizeOf, Ord, PartialEq, PartialOrd)]
pub(crate) struct InlineBoxIdentifier {
    pub index_in_inline_boxes: u32,
}

pub(super) struct InlineBoxContainerState {
    /// The container state common to both [`InlineBox`] and the root of the
    /// [`super::InlineFormattingContext`].
    pub base: InlineContainerState,

    /// The [`InlineBoxIdentifier`] of this inline container state. If this is the root
    /// the identifier is [`None`].
    pub identifier: InlineBoxIdentifier,

    /// The [`BaseFragmentInfo`] of the [`InlineBox`] that this state tracks.
    pub base_fragment_info: BaseFragmentInfo,

    /// The [`PaddingBorderMargin`] of the [`InlineBox`] that this state tracks.
    pub pbm: PaddingBorderMargin,

    /// Whether or not the leading edge (the side facing the start of the line) of
    /// the inline box is pending during the line layout phase of inline layout.
    pub leading_edge_on_current_line: Cell<bool>,

    /// True if the writing direction of this inline box is reversed from that of
    /// the containing inline formatting context.
    pub writing_direction_reversed: bool,
}

impl InlineBoxContainerState {
    pub(super) fn new(
        inline_box: &InlineBox,
        containing_block: &ContainingBlock,
        layout_context: &LayoutContext,
        parent_container: &InlineContainerState,
        default_font: Option<FontRef>,
    ) -> Self {
        let style = inline_box.base.style.clone();
        let pbm = inline_box
            .layout_style()
            .padding_border_margin(containing_block);

        let mut flags = InlineContainerStateFlags::empty();
        if inline_container_needs_strut(&style, layout_context, Some(&pbm)) {
            flags.insert(InlineContainerStateFlags::CREATE_STRUT);
        }
        let writing_direction_reversed =
            style.writing_mode.is_bidi_ltr() != containing_block.style.writing_mode.is_bidi_ltr();

        Self {
            base: InlineContainerState::new(style, flags, Some(parent_container), default_font),
            identifier: inline_box.identifier,
            base_fragment_info: inline_box.base.base_fragment_info,
            pbm,
            leading_edge_on_current_line: Cell::new(false),
            writing_direction_reversed,
        }
    }

    pub(super) fn calculate_space_above_baseline(&self) -> Au {
        let font_metrics = &self.base.font_metrics;
        let (ascent, descent, line_gap) = (
            font_metrics.ascent,
            font_metrics.descent,
            font_metrics.line_gap,
        );
        let leading = line_gap - (ascent + descent);
        leading.scale_by(0.5) + ascent
    }

    pub(super) fn should_clone_pbm(&self) -> bool {
        self.base.style.get_border().box_decoration_break == BoxDecorationBreak::Clone
    }

    pub(super) fn pbm_inline_start(&self) -> Au {
        self.pbm.padding.inline_start +
            self.pbm.border.inline_start +
            self.pbm.margin.inline_start.auto_is(Au::zero)
    }

    pub(super) fn pbm_inline_end(&self) -> Au {
        self.pbm.padding.inline_end +
            self.pbm.border.inline_end +
            self.pbm.margin.inline_end.auto_is(Au::zero)
    }

    /// Whether or not this inline box had any non-zero starting padding, border, or
    /// margin. This is different from the sum of these values, because margin can be
    /// negative.
    pub(super) fn has_pbm_inline_start(&self) -> bool {
        !self.pbm.padding.inline_start.is_zero() ||
            !self.pbm.border.inline_start.is_zero() ||
            !self.pbm.margin.inline_start.auto_is(Au::zero).is_zero()
    }

    /// Whether or not this inline box had any non-zero ending padding, border, or
    /// margin. This is different from the sum of these values, because margin can be
    /// negative.
    pub(super) fn has_pbm_inline_end(&self) -> bool {
        !self.pbm.padding.inline_end.is_zero() ||
            !self.pbm.border.inline_end.is_zero() ||
            !self.pbm.margin.inline_end.auto_is(Au::zero).is_zero()
    }
}

/// Whether or not an inline box style breaks shaping at the start and end.
/// The return value is `(breaks_shaping_at_start, breaks_shaping_at_end)`.
///
/// From <https://drafts.csswg.org/css-text/#boundary-shaping>
/// > Text shaping must be broken at inline box boundaries when any of the
/// > following are true for any box whose boundary separates the two typographic
/// > character units:
/// > - Any of margin/border/padding separating the two typographic character units
/// >   in the inline axis is non-zero.
/// > - `vertical-align` is not `baseline`.
/// > - The boundary is a bidi isolation boundary.
fn inline_box_style_breaks_shaping(style: &ComputedValues) -> (bool, bool) {
    // Note: These steps are reordered for performance reasons and bidi isolation is handled
    // intrinsically by the fact that bidi isolation inserts bidi characters into the inline
    // formatting context text content. This leads to non-contiguous character offsets between
    // shaping queue entries.
    if style.get_baseline_shift() != &BaselineShift::zero() ||
        style.get_baseline_source() != &BaselineSource::Auto ||
        style.get_alignment_baseline() != &AlignmentBaseline::Baseline
    {
        return (true, true);
    }

    let layout_style = LayoutStyle::Default(style);
    let border_widths = layout_style.border_width(style.writing_mode);
    let padding = layout_style.padding(style.writing_mode);
    let margin = style.margin(style.writing_mode);

    (
        !border_widths.inline_start.is_zero() ||
            !padding.inline_start.is_zero() ||
            !margin
                .inline_start
                .non_auto()
                .is_none_or(LengthPercentage::is_zero),
        !border_widths.inline_end.is_zero() ||
            !padding.inline_end.is_zero() ||
            !margin
                .inline_end
                .non_auto()
                .is_none_or(LengthPercentage::is_zero),
    )
}
