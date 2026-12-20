/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! <https://w3c.github.io/mathml-core/#fractions-mfrac>

use std::sync::Arc;

use app_units::Au;
use fonts::MathFractionMetrics;
use style::Zero;
use style::computed_values::position::T as Position;
use style::values::computed::LengthPercentage;
use style::values::specified::MathStyle;

use crate::ArcRefCell;
use crate::containing_block::{ConstraintSpace, ContainingBlock};
use crate::context::LayoutContext;
use crate::flow::IndependentFloatOrAtomicLayoutResult;
use crate::formatting_contexts::{Baselines, IndependentFormattingContext};
use crate::fragment_tree::{
    CollapsedBlockMargins, Fragment, FragmentAndLogicalRect, FragmentChildren, FragmentFlags,
    SpecificLayoutInfo, WithLogicalRect,
};
use crate::geom::LogicalVec2;
use crate::layout_box_base::IndependentFormattingContextLayoutResult;
use crate::positioned::{PositioningContext, PositioningContextLength, relative_adjustement};
use crate::sizing::InlineContentSizesResult;
use crate::style_ext::ComputedValuesExt;

pub(crate) struct MathFraction<'a> {
    pub children: [&'a ArcRefCell<IndependentFormattingContext>; 2],
    pub rule: &'a LengthPercentage,
}

impl MathFraction<'_> {
    pub fn inline_content_sizes(
        &self,
        context: &LayoutContext,
        space: &ConstraintSpace,
    ) -> InlineContentSizesResult {
        let [num, den] = self.children.map(|child| {
            child.borrow().outer_inline_content_sizes(
                context,
                &space.into(),
                &LogicalVec2::zero(),
                false, /* auto_block_size_stretches_to_containing_block */
                false, /* skippable_for_block_percentage_quirk */
            )
        });
        InlineContentSizesResult {
            sizes: num.sizes.max(den.sizes),
            depends_on_block_constraints: num.depends_on_block_constraints
                || den.depends_on_block_constraints,
        }
    }

    pub fn layout(
        &self,
        context: &LayoutContext,
        positioning: &mut PositioningContext,
        containing_block: &ContainingBlock,
    ) -> IndependentFormattingContextLayoutResult {
        let style = containing_block.style;
        let display = *style.get_font().get_math_style() == MathStyle::Normal;
        let metrics = context
            .font_context
            .font_group(style.clone_font())
            .first(&context.font_context)
            .map(|font| font.math_fraction_metrics(display))
            .unwrap_or_default();
        let rule = self.rule.to_used_value(metrics.rule).max(Au(0));
        let [num, den] = self
            .children
            .map(|child| Operand::layout(child, context, containing_block));
        let (up, down) = shifts(&metrics, rule, num.descent, den.ascent);
        let mut ascent = (up + num.ascent).max(den.ascent - down);
        let mut descent = (num.descent - up).max(down + den.descent).max(Au(0));
        let specific_layout_info = if rule > Au(0) {
            let above = metrics.axis + rule / 2;
            ascent = ascent.max(above);
            descent = descent.max(rule - above);
            Some(SpecificLayoutInfo::MathFraction {
                top: ascent - above,
                thickness: rule,
            })
        } else {
            None
        };

        let depends_on_block_constraints =
            num.depends_on_block_constraints || den.depends_on_block_constraints;
        let numerator = num.place(positioning, containing_block, ascent - up);
        let denominator = den.place(positioning, containing_block, ascent + down);
        IndependentFormattingContextLayoutResult {
            fragments: FragmentChildren::Logical(vec![numerator, denominator]),
            content_block_size: (ascent + descent).max(Au(0)),
            collapsible_margins_in_children: CollapsedBlockMargins::zero(),
            content_inline_size_for_table: None,
            baselines: Baselines {
                first: Some(ascent),
                last: Some(ascent),
            },
            depends_on_block_constraints,
            specific_layout_info,
        }
    }
}

/// Distances of the two baselines above and below the fraction's baseline.
fn shifts(metrics: &MathFractionMetrics, rule: Au, num_descent: Au, den_ascent: Au) -> (Au, Au) {
    if rule > Au(0) {
        let above = metrics.axis + rule / 2;
        return (
            metrics
                .numerator_shift
                .max(above + metrics.numerator_gap + num_descent),
            metrics
                .denominator_shift
                .max(rule - above + metrics.denominator_gap + den_ascent),
        );
    }
    // A zero-thickness fraction is a stack. Increase both shifts by equal
    // amounts until the gap is no shorter than the font's minimum.
    let gap = metrics.stack_top_shift + metrics.stack_bottom_shift - num_descent - den_ascent;
    let extra = (metrics.stack_gap - gap).max(Au(0));
    (
        metrics.stack_top_shift + extra / 2,
        metrics.stack_bottom_shift + (extra - extra / 2),
    )
}

/// Layout once using the same box, positioning and sizing machinery as
/// ordinary atomic inlines, then place it after both baselines are known.
struct Operand {
    fragment: FragmentAndLogicalRect,
    positioning: PositioningContext,
    ascent: Au,
    descent: Au,
    depends_on_block_constraints: bool,
}

impl Operand {
    fn layout(
        child: &ArcRefCell<IndependentFormattingContext>,
        context: &LayoutContext,
        containing_block: &ContainingBlock,
    ) -> Self {
        let child = child.borrow();
        let mut positioning = PositioningContext::default();
        let IndependentFloatOrAtomicLayoutResult {
            fragment:
                WithLogicalRect {
                    fragment,
                    mut logical_rect,
                },
            baselines,
            pbm_sums,
        } = child.layout_float_or_atomic_inline(context, &mut positioning, containing_block);
        let mut fragment = fragment.with_baselines(baselines);
        if fragment
            .style()
            .establishes_containing_block_for_absolute_descendants(fragment.base.flags)
        {
            positioning.layout_collected_children(context, &mut fragment);
        }
        let depends_on_block_constraints = fragment.base.flags.contains(
            FragmentFlags::SIZE_DEPENDS_ON_BLOCK_CONSTRAINTS_AND_CAN_BE_CHILD_OF_FLEX_ITEM,
        );
        let size = logical_rect.size + pbm_sums.sum();
        let ascent = fragment
            .baselines(containing_block.style.writing_mode)
            .last
            .map_or(size.block, |baseline| pbm_sums.block_start + baseline);
        logical_rect.start_corner = pbm_sums.start_offset();
        logical_rect.start_corner.inline += (containing_block.inline_size() - size.inline) / 2;
        if child.style().get_box().position == Position::Relative {
            logical_rect.start_corner += relative_adjustement(child.style(), containing_block);
        }
        let fragment = Fragment::Box(Arc::new(fragment));
        child.base.set_fragment(fragment.clone());
        Self {
            fragment: WithLogicalRect::new(fragment, logical_rect),
            positioning,
            ascent,
            descent: size.block - ascent,
            depends_on_block_constraints,
        }
    }

    fn place(
        mut self,
        parent: &mut PositioningContext,
        containing_block: &ContainingBlock,
        baseline: Au,
    ) -> FragmentAndLogicalRect {
        self.fragment.logical_rect.start_corner.block += baseline - self.ascent;
        self.positioning
            .adjust_static_position_of_hoisted_fragments(
                &self.fragment.logical_rect,
                containing_block.style.writing_mode,
                PositioningContextLength::zero(),
            );
        parent.append(self.positioning);
        self.fragment
    }
}
