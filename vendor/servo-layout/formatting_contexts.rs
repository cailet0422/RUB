/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use app_units::Au;
use atomic_refcell::AtomicRefCell;
use layout_api::LayoutNode;
use malloc_size_of_derive::MallocSizeOf;
use script::layout_dom::{MathOperatorContext, ServoDangerousStyleElement, ServoLayoutNode};
use servo_arc::Arc;
use style::context::SharedStyleContext;
use style::logical_geometry::LogicalAxis;
use style::properties::ComputedValues;
use style::selector_parser::PseudoElement;
use style::values::computed::LengthPercentage;

use crate::containing_block::{
    ConstraintSpace, ContainingBlock, ContainingBlockSize, IndefiniteContainingBlock,
};
use crate::context::LayoutContext;
use crate::dom::{LayoutBox, NodeExt, WeakLayoutBox};
use crate::dom_traversal::{Contents, NodeAndStyleInfo, NonReplacedContents};
use crate::flexbox::FlexContainer;
use crate::flow::inline::InlineFormattingContext;
use crate::flow::{BlockFormattingContext, ContentAlignment};
use crate::fragment_tree::{BaseFragmentInfo, FragmentFlags};
use crate::geom::LogicalVec2;
use crate::layout_box_base::{IndependentFormattingContextLayoutResult, LayoutBoxBase};
use crate::math_fraction::MathFraction;
use crate::positioned::{LayoutRootLayoutInputs, PositioningContext};
use crate::replaced::ReplacedContents;
use crate::sizing::{
    self, ComputeInlineContentSizes, ContentSizes, InlineContentSizesResult, LazySize,
    SizeConstraint,
};
use crate::style_ext::{
    AspectRatio, ComputedValuesExt, Display, DisplayGeneratingBox, DisplayInside,
    DisplayLayoutInternal, LayoutStyle,
};
use crate::table::Table;
use crate::taffy::TaffyContainer;
use crate::{ArcRefCell, PropagatedBoxTreeData};

/// <https://drafts.csswg.org/css-display/#independent-formatting-context>
#[derive(Debug, MallocSizeOf)]
pub(crate) struct IndependentFormattingContext {
    pub base: LayoutBoxBase,
    // Private so that code outside of this module cannot match variants; it should go
    // through methods instead. This reduces accidental layout-mode-specific behavior,
    // and avoids the risk of accidentally calling `layout()` on the inner contents,
    // which would bypass caching and be bad for performance.
    contents: IndependentFormattingContextContents,
    /// Data that was originally propagated down to this [`IndependentFormattingContext`]
    /// during creation. This is used during incremental layout.
    pub propagated_data: PropagatedBoxTreeData,
    /// If this [`IndependentFormattingContext`] was a layout root, this stores the data
    /// necessary to lay it out again.
    pub layout_root_layout_inputs: AtomicRefCell<Option<Box<LayoutRootLayoutInputs>>>,
}

#[derive(Debug, MallocSizeOf)]
pub(crate) enum IndependentFormattingContextContents {
    // Additionally to the replaced contents, replaced boxes may have an inner widget.
    Replaced(
        ReplacedContents,
        Option<ArcRefCell<IndependentFormattingContext>>,
    ),
    /// An empty MathML spacer whose requested baseline comes from its
    /// height attribute, independently of the used CSS block size.
    MathSpace { ascent: Au },
    MathFlow(BlockFormattingContext, MathLayout),
    Flow(BlockFormattingContext),
    Flex(FlexContainer),
    Grid(TaffyContainer),
    Table(Table),
    // Other layout modes go here
}

/// Extra data belongs only to formula boxes. Keep operator spacing
/// independent of fraction layout so an embellished fraction gets both.
#[derive(Debug, MallocSizeOf)]
pub(crate) struct MathLayout {
    #[ignore_malloc_size_of = "Inline direction and form"]
    operator_spacing: Option<MathOperatorContext>,
    #[ignore_malloc_size_of = "Stylo value uses its own allocator measurement trait"]
    fraction_rule: Option<LengthPercentage>,
}

impl MathLayout {
    fn fraction<'a>(&'a self, flow: &'a BlockFormattingContext) -> Option<MathFraction<'a>> {
        let rule = self.fraction_rule.as_ref()?;
        MathFraction::new(flow.inline_formatting_context()?.math_items(), rule)
    }
}

impl IndependentFormattingContextContents {
    fn with_operator_gaps(
        &self,
        context: &SharedStyleContext,
        node: &ServoLayoutNode,
        style: &Arc<ComputedValues>,
    ) -> Option<Arc<ComputedValues>> {
        let Self::MathFlow(_, math) = self else { return None };
        node.as_element()?.style_with_operator_gaps(context, style, math.operator_spacing?)
    }

    fn subtree_size(&self) -> usize {
        match self {
            Self::MathSpace { .. } => 0,
            IndependentFormattingContextContents::Replaced(_, widget) => widget
                .as_ref()
                .map_or(0, |widget| widget.borrow().subtree_size()),
            IndependentFormattingContextContents::MathFlow(block_formatting_context, _) |
            IndependentFormattingContextContents::Flow(block_formatting_context) => {
                block_formatting_context.contents.subtree_size()
            },
            IndependentFormattingContextContents::Flex(flex_container) => {
                flex_container.subtree_size()
            },
            IndependentFormattingContextContents::Grid(taffy_container) => {
                taffy_container.subtree_size()
            },
            IndependentFormattingContextContents::Table(table) => table.subtree_size(),
        }
    }
}

/// The baselines of a layout or a [`crate::fragment_tree::BoxFragment`]. Some layout
/// uses the first and some layout uses the last.
#[derive(Clone, Copy, Default, MallocSizeOf)]
pub(crate) struct Baselines {
    pub first: Option<Au>,
    pub last: Option<Au>,
}

impl std::fmt::Debug for Baselines {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let as_string =
            |value: Option<Au>| value.map_or_else(|| "-".into(), |value| format!("{value:?}"));
        let first = as_string(self.first);
        let last = as_string(self.last);
        write!(f, "{first}/{last}")
    }
}

impl Baselines {
    pub(crate) fn offset(&self, block_offset: Au) -> Baselines {
        Self {
            first: self.first.map(|first| first + block_offset),
            last: self.last.map(|last| last + block_offset),
        }
    }
}

impl IndependentFormattingContext {
    /// Direct box candidate for a column continuation. The caller
    /// must validate the identity of the corresponding fragment.
    pub(crate) fn column_child_box(&self, index: usize) -> Option<LayoutBox> {
        match &self.contents {
            IndependentFormattingContextContents::Flow(flow) => flow.contents.column_child_box(index),
            IndependentFormattingContextContents::Flex(flex) => flex.column_child_box(index),
            IndependentFormattingContextContents::Grid(grid) => grid.column_child_box(index),
            _ => None,
        }
    }

    /// An undamaged operand can acquire a new form when its siblings
    /// change. Only reuse the atom when it still has the same context.
    pub(crate) fn can_reuse_in_math_row(&self, contents: &Contents) -> bool {
        let previous = match &self.contents {
            IndependentFormattingContextContents::MathFlow(_, math) => math.operator_spacing,
            IndependentFormattingContextContents::Flow(_) => None,
            _ => return true,
        };
        let current = match contents {
            Contents::NonReplaced(NonReplacedContents::MathOperand(spacing)) => Some(*spacing),
            _ => None,
        };
        previous == current
    }

    pub(crate) fn new(
        base: LayoutBoxBase,
        contents: IndependentFormattingContextContents,
        propagated_data: PropagatedBoxTreeData,
    ) -> Self {
        base.set_subtree_size(contents.subtree_size() + 1);
        Self {
            base,
            contents,
            propagated_data,
            layout_root_layout_inputs: None.into(),
        }
    }

    pub(crate) fn rebuild(
        &mut self,
        layout_context: &LayoutContext,
        node_and_style_info: &NodeAndStyleInfo,
    ) {
        let mut contents = Contents::for_element(node_and_style_info.node, layout_context);
        if let IndependentFormattingContextContents::MathFlow(_, math) = &self.contents &&
            let Some(spacing) = math.operator_spacing &&
            matches!(&contents, Contents::NonReplaced(NonReplacedContents::OfElement))
        {
            contents = Contents::NonReplaced(NonReplacedContents::MathOperand(spacing));
        }
        let display = match Display::from(node_and_style_info.style.get_box().display) {
            Display::None | Display::Contents => {
                unreachable!("Should never try to rebuild IndependentFormattingContext with no box")
            },
            Display::GeneratingBox(display) => {
                display.used_value_for_contents(&contents, node_and_style_info)
            },
        };

        // This ensures that the `FragmentFlags` of this `BaseFragmentInfo` reflect the
        // current layout and not the set that was calculated during previous layouts.
        self.base.base_fragment_info = node_and_style_info.into();

        // Table cells and captions both map to flow-root. Keep the cell's
        // special alignment and sizing rules when rebuilding just its contents.
        let is_table_cell = display ==
            DisplayGeneratingBox::LayoutInternal(DisplayLayoutInternal::TableCell);
        self.contents = Self::construct_contents(
            layout_context,
            node_and_style_info,
            &mut self.base.base_fragment_info,
            display.display_inside(),
            is_table_cell,
            contents,
            self.propagated_data,
        );

        self.base.clear_fragments_and_dirty_fragment_cache();
        *self.base.cached_inline_content_size.borrow_mut() = None;
        let adjusted = self.contents.with_operator_gaps(
            &layout_context.style_context,
            &node_and_style_info.node,
            &node_and_style_info.style,
        );
        self.base.repair_style(adjusted.as_ref().unwrap_or(&node_and_style_info.style));
    }

    pub(crate) fn construct(
        context: &LayoutContext,
        node_and_style_info: &NodeAndStyleInfo,
        display_inside: DisplayInside,
        contents: Contents,
        propagated_data: PropagatedBoxTreeData,
    ) -> Self {
        let mut base_fragment_info: BaseFragmentInfo = node_and_style_info.into();
        let contents = Self::construct_contents(
            context,
            node_and_style_info,
            &mut base_fragment_info,
            display_inside,
            false, /* is_table_cell: new cells use TableRowBuilder */
            contents,
            propagated_data,
        );

        let style = contents.with_operator_gaps(
            &context.style_context,
            &node_and_style_info.node,
            &node_and_style_info.style,
        ).unwrap_or_else(|| node_and_style_info.style.clone());
        let base = LayoutBoxBase::new(base_fragment_info, style);
        base.set_subtree_size(contents.subtree_size() + 1);

        Self {
            base,
            contents,
            propagated_data,
            layout_root_layout_inputs: None.into(),
        }
    }

    fn construct_contents(
        context: &LayoutContext,
        node_and_style_info: &NodeAndStyleInfo,
        base_fragment_info: &mut BaseFragmentInfo,
        display_inside: DisplayInside,
        is_table_cell: bool,
        contents: Contents,
        propagated_data: PropagatedBoxTreeData,
    ) -> IndependentFormattingContextContents {
        let non_replaced_contents = match contents {
            Contents::Replaced(contents) => {
                base_fragment_info.flags.insert(FragmentFlags::IS_REPLACED);

                // Some replaced elements can have inner widgets, e.g. `<video controls>`.
                let node = node_and_style_info.node;
                let should_make_widget = node.pseudo_element_chain().is_empty() &&
                    node.is_root_of_user_agent_widget() &&
                    !contents.is_content_replacement;
                let widget = should_make_widget.then(|| {
                    Self::construct_for_widget(context, node_and_style_info, propagated_data)
                });

                return IndependentFormattingContextContents::Replaced(contents, widget);
            },
            Contents::Widget(non_replaced_contents) => {
                base_fragment_info.flags.insert(FragmentFlags::IS_WIDGET);
                non_replaced_contents
            },
            Contents::NonReplaced(non_replaced_contents) => non_replaced_contents,
        };

        match display_inside {
            DisplayInside::Flow { is_list_item } | DisplayInside::FlowRoot { is_list_item } => {
                let mut fraction_rule = None;
                if node_and_style_info.style.get_box().display.inside() ==
                    style::values::specified::box_::DisplayInside::Math &&
                    let Some(element) = node_and_style_info.node.as_element()
                {
                    let shared = &context.style_context;
                    let style = &node_and_style_info.style;
                    if let Some(ascent) = element.math_space_ascent(shared, style) {
                        return IndependentFormattingContextContents::MathSpace { ascent };
                    }
                    fraction_rule = element.math_fraction_rule(shared, style);
                }
                let operator_spacing = match &non_replaced_contents {
                    NonReplacedContents::MathOperand(spacing) => Some(*spacing),
                    _ => None,
                };
                let flow = BlockFormattingContext::construct(
                    context,
                    node_and_style_info,
                    non_replaced_contents,
                    propagated_data,
                    is_list_item,
                    is_table_cell,
                );
                if operator_spacing.is_some() || fraction_rule.is_some() {
                    IndependentFormattingContextContents::MathFlow(flow, MathLayout {
                        operator_spacing,
                        fraction_rule,
                    })
                } else {
                    IndependentFormattingContextContents::Flow(flow)
                }
            },
            DisplayInside::Grid => {
                IndependentFormattingContextContents::Grid(TaffyContainer::construct(
                    context,
                    node_and_style_info,
                    non_replaced_contents,
                    propagated_data,
                    base_fragment_info.flags,
                ))
            },
            DisplayInside::Flex => {
                IndependentFormattingContextContents::Flex(FlexContainer::construct(
                    context,
                    node_and_style_info,
                    non_replaced_contents,
                    propagated_data,
                ))
            },
            DisplayInside::Table => {
                let table_grid_style = context
                    .style_context
                    .stylist
                    .style_for_anonymous::<ServoDangerousStyleElement>(
                        &context.style_context.guards,
                        &PseudoElement::ServoTableGrid,
                        &node_and_style_info.style,
                    );
                base_fragment_info.flags.insert(FragmentFlags::DO_NOT_PAINT);
                IndependentFormattingContextContents::Table(Table::construct(
                    context,
                    node_and_style_info,
                    table_grid_style,
                    non_replaced_contents,
                    propagated_data,
                ))
            },
        }
    }

    fn construct_for_widget(
        context: &LayoutContext,
        node_and_style_info: &NodeAndStyleInfo,
        propagated_data: PropagatedBoxTreeData,
    ) -> ArcRefCell<IndependentFormattingContext> {
        let widget_info = node_and_style_info
            .with_pseudo_element(context, PseudoElement::ServoAnonymousBox)
            .expect("Should always be able to construct info for anonymous boxes.");
        // Use a block formatting context for the widget, since the display inside is always flow.
        let widget_contents =
            IndependentFormattingContextContents::Flow(BlockFormattingContext::construct(
                context,
                &widget_info,
                NonReplacedContents::OfElement,
                propagated_data,
                false, /* is_list_item */
                false, /* is_table_cell */
            ));

        let box_slot = widget_info.node.box_slot();
        let widget_base = LayoutBoxBase::new((&widget_info).into(), widget_info.style);
        let widget = ArcRefCell::new(Self::new(widget_base, widget_contents, propagated_data));
        box_slot.set(LayoutBox::Widget(widget.clone()));
        widget
    }

    #[inline]
    pub fn style(&self) -> &Arc<ComputedValues> {
        &self.base.style
    }

    #[inline]
    pub fn base_fragment_info(&self) -> BaseFragmentInfo {
        self.base.base_fragment_info
    }

    pub(crate) fn inline_content_sizes(
        &self,
        layout_context: &LayoutContext,
        constraint_space: &ConstraintSpace,
    ) -> InlineContentSizesResult {
        self.base
            .inline_content_sizes(layout_context, constraint_space, &self.contents)
    }

    /// Computes the tentative intrinsic block sizes that may be needed while computing
    /// the intrinsic inline sizes. Therefore, this ignores the values of the sizing
    /// properties in both axes.
    /// A return value of `None` indicates that there is no suitable tentative intrinsic
    /// block size, so intrinsic keywords in the block sizing properties will be ignored,
    /// possibly resulting in an indefinite [`SizeConstraint`] for computing the intrinsic
    /// inline sizes and laying out the contents.
    /// A return value of `Some` indicates that intrinsic keywords in the block sizing
    /// properties will be resolved as the contained value, guaranteeing a definite amount
    /// for computing the intrinsic inline sizes and laying out the contents.
    pub(crate) fn tentative_block_content_size(
        &self,
        preferred_aspect_ratio: Option<AspectRatio>,
        inline_stretch_size: Option<Au>,
    ) -> Option<ContentSizes> {
        let result = self.tentative_block_content_size_with_dependency(
            preferred_aspect_ratio,
            inline_stretch_size,
        );
        Some(result?.0)
    }

    /// Same as [`Self::tentative_block_content_size()`], but if there is a tentative intrinsic
    /// block size, it also includes a bool which will be true if the former depends on
    /// the provided `inline_stretch_size`.
    pub(crate) fn tentative_block_content_size_with_dependency(
        &self,
        preferred_aspect_ratio: Option<AspectRatio>,
        inline_stretch_size: Option<Au>,
    ) -> Option<(ContentSizes, bool)> {
        // See <https://github.com/w3c/csswg-drafts/issues/12333> regarding the difference
        // in behavior for the replaced and non-replaced cases.
        match &self.contents {
            IndependentFormattingContextContents::Replaced(contents, _) => {
                // For replaced elements with no ratio, the returned value doesn't matter.
                let ratio = preferred_aspect_ratio?;
                let writing_mode = self.style().writing_mode;
                let natural_sizes = contents.logical_natural_sizes(writing_mode);
                let (block_size, depends_on_inline_stretch_size) =
                    match (natural_sizes.block, natural_sizes.inline) {
                        (Some(block_size), None) => (block_size, false),
                        (_, Some(inline_size)) => (
                            ratio.compute_dependent_size(LogicalAxis::Block, inline_size),
                            false,
                        ),
                        (None, None) => (
                            ratio.compute_dependent_size(
                                LogicalAxis::Block,
                                inline_stretch_size.unwrap_or_default(),
                            ),
                            true,
                        ),
                    };
                Some((block_size.into(), depends_on_inline_stretch_size))
            },
            _ => None,
        }
    }

    pub(crate) fn outer_inline_content_sizes(
        &self,
        layout_context: &LayoutContext,
        containing_block: &IndefiniteContainingBlock,
        auto_minimum: &LogicalVec2<Au>,
        auto_block_size_stretches_to_containing_block: bool,
        skippable_for_block_percentage_quirk: bool,
    ) -> InlineContentSizesResult {
        sizing::outer_inline(
            &self.base,
            &self.layout_style(),
            containing_block,
            auto_minimum,
            auto_block_size_stretches_to_containing_block,
            self.is_replaced(),
            true, /* establishes_containing_block */
            skippable_for_block_percentage_quirk,
            |padding_border_sums| self.preferred_aspect_ratio(padding_border_sums),
            |constraint_space| self.inline_content_sizes(layout_context, constraint_space),
            |preferred_aspect_ratio| {
                self.tentative_block_content_size(preferred_aspect_ratio, None)
            },
        )
    }

    pub(crate) fn repair_style(
        &mut self,
        context: &SharedStyleContext,
        node: &ServoLayoutNode,
        new_style: &Arc<ComputedValues>,
    ) {
        let adjusted = self.contents.with_operator_gaps(context, node, new_style);
        self.base.repair_style(adjusted.as_ref().unwrap_or(new_style));
        match &mut self.contents {
            IndependentFormattingContextContents::MathSpace { ascent } => {
                if let Some(updated) = node
                    .as_element()
                    .and_then(|element| element.math_space_ascent(context, new_style))
                {
                    *ascent = updated;
                }
            },
            IndependentFormattingContextContents::Replaced(replaced, ..) => {
                *replaced.selected_style.borrow_mut() = node.selected_style(context);
            },
            IndependentFormattingContextContents::MathFlow(flow, math) => {
                if math.fraction_rule.is_some() {
                    math.fraction_rule = node.as_element().and_then(|element| {
                        element.math_fraction_rule(context, new_style)
                    });
                }
                flow.repair_style(context, node, new_style);
            },
            IndependentFormattingContextContents::Flow(block_formatting_context) => {
                block_formatting_context.repair_style(context, node, new_style);
            },
            IndependentFormattingContextContents::Flex(flex_container) => {
                flex_container.repair_style(new_style)
            },
            IndependentFormattingContextContents::Grid(taffy_container) => {
                taffy_container.repair_style(new_style)
            },
            IndependentFormattingContextContents::Table(table) => {
                table.repair_style(context, new_style, &self.base)
            },
        }
    }

    #[inline]
    pub(crate) fn is_block_container(&self) -> bool {
        matches!(
            self.contents,
            IndependentFormattingContextContents::Flow(_) |
                IndependentFormattingContextContents::MathFlow(..)
        )
    }

    #[inline]
    pub(crate) fn is_replaced(&self) -> bool {
        matches!(
            self.contents,
            IndependentFormattingContextContents::Replaced(_, _)
        )
    }

    #[inline]
    pub(crate) fn is_table(&self) -> bool {
        matches!(
            &self.contents,
            IndependentFormattingContextContents::Table(_)
        )
    }

    /// Equal containing block sizes need not imply equal inherited tracks.
    /// Invalidate both caches if a parent resized or renamed a grid line.
    pub(crate) fn set_subgrid_axis(
        &mut self,
        axis: taffy::AbstractAxis,
        tracks: Option<crate::taffy::subgrid::SharedAxis>,
    ) {
        if let IndependentFormattingContextContents::Grid(grid) = &mut self.contents &&
            grid.set_inherited_axis(axis, tracks)
        {
            self.base.clear_fragments_and_dirty_fragment_cache();
            *self.base.cached_inline_content_size.borrow_mut() = None;
        }
    }

    #[inline]
    pub(crate) fn is_grid(&self) -> bool {
        matches!(
            &self.contents,
            IndependentFormattingContextContents::Grid(_)
        )
    }

    /// Resolve auto dimensions on the child's own axes. For orthogonal
    /// blocks these are the opposite of the containing block's axes.
    pub(crate) fn auto_size_axes(parent: &ContainingBlock, subject: &ContainingBlock) -> LogicalVec2<bool> {
        use style::values::specified::align::AlignFlags;
        // The subject carries the actual insets and dimensions chosen for
        // this positioning attempt. The CSSOM style can still contain
        // unresolved anchor() queries, which look like auto at this point.
        let style = subject.style;
        let mut auto = LogicalVec2::from_physical_size(
            &crate::geom::PhysicalSize::new(style.get_width().is_auto(), style.get_height().is_auto()),
            style.writing_mode,
        );
        // A positioned flow box with two explicit insets can receive a
        // definite size from the containing block. Do not replace that size
        // with its children's extent. The solvers operate in the parent's
        // axes, which are exchanged at this orthogonal boundary.
        if style.get_box().get_position().is_absolutely_positioned() {
            let stretches = |align: AlignFlags| {
                matches!(align.value(), AlignFlags::STRETCH | AlignFlags::NORMAL | AlignFlags::AUTO)
            };
            let offsets = style.box_offsets(parent.style.writing_mode);
            auto.inline &= offsets.block_sides().either_auto() || !stretches(style.get_align_self().0);
            auto.block &= offsets.inline_sides().either_auto() || !stretches(style.get_justify_self().0);
        }
        auto
    }

    #[servo_tracing::instrument(
        name = "IndependentFormattingContext::layout_without_caching",
        skip_all
    )]
    fn layout_without_caching(
        &self,
        layout_context: &LayoutContext,
        positioning_context: &mut PositioningContext,
        containing_block_for_children: &ContainingBlock,
        containing_block: &ContainingBlock,
        preferred_aspect_ratio: Option<AspectRatio>,
        lazy_block_size: &LazySize,
    ) -> IndependentFormattingContextLayoutResult {
        match &self.contents {
            IndependentFormattingContextContents::MathSpace { ascent } => {
                IndependentFormattingContextLayoutResult {
                    fragments: Default::default(),
                    content_block_size: Au(0),
                    collapsible_margins_in_children: crate::fragment_tree::CollapsedBlockMargins::zero(),
                    content_inline_size_for_table: None,
                    baselines: Baselines { first: Some(*ascent), last: Some(*ascent) },
                    depends_on_block_constraints: false,
                    specific_layout_info: None,
                }
            },
            IndependentFormattingContextContents::Replaced(replaced, widget) => {
                let mut replaced_layout = replaced.layout(
                    layout_context,
                    containing_block_for_children,
                    preferred_aspect_ratio,
                    &self.base,
                    lazy_block_size,
                );
                // Widget should know the size of the replaced contents.
                let resolved_block_size =
                    lazy_block_size.resolve(|| replaced_layout.content_block_size);
                let widget_containing_block = ContainingBlock {
                    size: ContainingBlockSize::new(
                        containing_block_for_children.inline_size(),
                        SizeConstraint::Definite(resolved_block_size),
                    ),
                    style: &self.base.style,
                };
                if let Some(widget) = widget {
                    let widget_layout = widget.borrow().layout(
                        layout_context,
                        positioning_context,
                        &widget_containing_block,
                        &widget_containing_block,
                        None,
                        &LazySize::intrinsic(),
                    );

                    replaced_layout.fragments.append(widget_layout.fragments);
                }
                replaced_layout
            },
            // The outer flow, margins and absolute offsets use the parent's
            // axes. Descendants of an orthogonal block use its own inline
            // and block sizes. Never export a perpendicular baseline.
            IndependentFormattingContextContents::MathFlow(bfc, _) |
            IndependentFormattingContextContents::Flow(bfc)
                if containing_block_for_children.style.writing_mode.is_horizontal() !=
                    containing_block.style.writing_mode.is_horizontal() &&
                    !self.base.base_fragment_info.flags.intersects(
                        FragmentFlags::IS_ROOT_ELEMENT |
                            FragmentFlags::IS_BODY_ELEMENT_OF_HTML_ELEMENT_ROOT,
                    ) &&
                    containing_block_for_children.block_size().is_some() =>
            {
                let outer_inline = containing_block_for_children.inline_size();
                let outer_block = containing_block_for_children.block_size().unwrap();
                // Measure the child block extent once using its own BFC.
                let auto = Self::auto_size_axes(containing_block, containing_block_for_children);
                let auto_block = auto.block;
                let (constraint, lazy_inner_block) = if auto_block {
                    (SizeConstraint::default(), LazySize::intrinsic())
                } else {
                    (SizeConstraint::Definite(outer_inline), LazySize::from(outer_inline))
                };
                let inner = ContainingBlock {
                    size: ContainingBlockSize::new(outer_block, constraint),
                    style: containing_block_for_children.style,
                };
                let mut result = bfc.layout(
                    layout_context,
                    positioning_context,
                    &inner,
                    &lazy_inner_block,
                    Some(&self.base),
                );
                if auto_block {
                    result.content_inline_size_for_table = Some(result.content_block_size.max(Au(0)));
                }
                // For an auto inline size made up entirely of perpendicular
                // blocks, their measured block extents are the actual inline
                // contributions. The earlier intrinsic pass can only see
                // their inline extents. Use the already placed children, never
                // a second recursive layout of the same subtree.
                result.content_block_size = outer_block;
                if auto.inline && !result.fragments.is_empty() {
                    let vertical = self.style().writing_mode.is_vertical();
                    let extent = result.fragments.fragments().try_fold(Au(0), |max, child| {
                        let crate::fragment_tree::Fragment::Box(child) = child else {
                            return None;
                        };
                        if child.style().writing_mode.is_vertical() == vertical {
                            return None;
                        }
                        let size = child.margin_rect().size;
                        Some(max.max(if vertical { size.height } else { size.width }))
                    });
                    if let Some(extent) = extent {
                        result.content_block_size = extent;
                    }
                }
                result.baselines = Baselines::default();
                result.depends_on_block_constraints = true;
                result
            },
            IndependentFormattingContextContents::MathFlow(bfc, math)
                if math.fraction_rule.is_some() => {
                if let Some(fraction) = math.fraction(bfc) {
                    return fraction.layout(layout_context, positioning_context, containing_block_for_children);
                }
                bfc.layout(
                    layout_context,
                    positioning_context,
                    containing_block_for_children,
                    lazy_block_size,
                    Some(&self.base),
                )
            },
            IndependentFormattingContextContents::MathFlow(bfc, _) |
            IndependentFormattingContextContents::Flow(bfc) => bfc.layout(
                layout_context,
                positioning_context,
                containing_block_for_children,
                lazy_block_size,
                Some(&self.base),
            ),
            IndependentFormattingContextContents::Flex(fc)
                if containing_block_for_children.style.writing_mode.is_vertical() !=
                    containing_block.style.writing_mode.is_vertical() &&
                    !self.style().get_width().is_auto() &&
                    !self.style().get_height().is_auto() &&
                    let Some(outer_block) = containing_block_for_children.block_size() =>
            {
                // Only the inner flex layout uses the child's axes. The
                // principal box and its margins remain in the outer flow.
                let outer_inline = containing_block_for_children.inline_size();
                let inner = ContainingBlock {
                    size: ContainingBlockSize::new(outer_block, SizeConstraint::Definite(outer_inline)),
                    style: containing_block_for_children.style,
                };
                let mut result = fc.layout(
                    layout_context,
                    positioning_context,
                    &inner,
                    &LazySize::from(outer_inline),
                );
                result.content_block_size = outer_block;
                result.baselines = Baselines::default();
                result.depends_on_block_constraints = true;
                result
            },
            IndependentFormattingContextContents::Flex(fc) => fc.layout(
                layout_context,
                positioning_context,
                containing_block_for_children,
                lazy_block_size,
            ),
            IndependentFormattingContextContents::Grid(fc) => fc.layout(
                layout_context,
                positioning_context,
                containing_block_for_children,
                containing_block,
            ),
            IndependentFormattingContextContents::Table(table) => table.layout(
                layout_context,
                positioning_context,
                containing_block_for_children,
                containing_block,
            ),
        }
    }

    pub(crate) fn layout_and_is_cached(
        &self,
        layout_context: &LayoutContext,
        positioning_context: &mut PositioningContext,
        containing_block_for_children: &ContainingBlock,
        containing_block: &ContainingBlock,
        preferred_aspect_ratio: Option<AspectRatio>,
        lazy_block_size: &LazySize,
        positioned_block_space: Option<Au>,
    ) -> (IndependentFormattingContextLayoutResult, bool) {
        use style::values::computed::Size as StyleSize;

        // Resolve the child's intrinsic inline extent before probing the
        // layout cache. In the parent it is a physical block constraint.
        // https://drafts.csswg.org/css-writing-modes-4/#orthogonal-auto
        let adjusted;
        let vertical = containing_block_for_children.style.writing_mode.is_vertical();
        let orthogonal = vertical != containing_block.style.writing_mode.is_vertical() &&
            self.is_block_container() &&
            !self.base.base_fragment_info.flags.intersects(
                FragmentFlags::IS_ROOT_ELEMENT | FragmentFlags::IS_BODY_ELEMENT_OF_HTML_ELEMENT_ROOT,
            );
        let intrinsic = orthogonal.then(|| {
            let subject = containing_block_for_children;
            let size = if vertical { subject.style.get_height() } else { subject.style.get_width() };
            (size, Self::auto_size_axes(containing_block, subject))
        }).filter(|(size, auto)| {
            auto.inline ||
                matches!(size, StyleSize::MinContent | StyleSize::MaxContent | StyleSize::FitContent)
        });
        let containing_block_for_children = if let Some((inline_size, auto)) = intrinsic {
            let block = if auto.block {
                SizeConstraint::default()
            } else {
                SizeConstraint::Definite(containing_block_for_children.inline_size())
            };
            // Intrinsic measurement descends through the child tree only.
            // Do not recursively lay out an indefinite parent to size it.
            let sizes = self.inline_content_sizes(
                layout_context,
                &ConstraintSpace::new(block, self.style(), None),
            ).sizes;
            let inline = match (inline_size, positioned_block_space) {
                (StyleSize::MinContent, _) => sizes.min_content,
                (StyleSize::MaxContent, _) => sizes.max_content,
                (_, Some(available)) => sizes.shrink_to_fit(available),
                _ => {
                    let available = containing_block.block_size().unwrap_or_else(|| {
                        let viewport = layout_context.style_context.stylist.device().au_viewport_size();
                        if vertical { viewport.height } else { viewport.width }
                    });
                    let pbm = self.layout_style().padding_border_margin(containing_block)
                        .sums_auto_is_zero(crate::geom::LogicalSides1D::new(false, false));
                    sizes.shrink_to_fit((available - pbm.block).max(Au(0)))
                },
            };
            adjusted = ContainingBlock {
                size: ContainingBlockSize::new(
                    containing_block_for_children.inline_size(),
                    SizeConstraint::Definite(inline),
                ),
                style: containing_block_for_children.style,
            };
            &adjusted
        } else {
            containing_block_for_children
        };
        let content_block_size_under_default_constraint = match self
            .base
            .cached_independent_formatting_context_layout_if_applicable(
                positioning_context,
                containing_block_for_children,
            ) {
            Ok(cached_layout_result) => return (cached_layout_result, true),
            Err(v) => v,
        };

        #[cfg(feature = "tracing")]
        tracing::debug!(
            name: "IndependentFormattingContext::layout cache miss",
            required = ?containing_block_for_children.size,
        );
        let mut child_positioning_context = PositioningContext::default();
        // Resolve the outer block constraint against empty content first.
        // Children still lay out and paint normally (including overflow).
        let contained_size = self.base.style.effective_containment(self.base.base_fragment_info.flags)
            .contains(style::computed_values::contain::T::BLOCK_SIZE)
            .then(|| lazy_block_size.resolve(|| self.base.style.containment_placeholder(false)));
        let contained_block = contained_size.map(|block| ContainingBlock {
            size: ContainingBlockSize::new(containing_block_for_children.inline_size(), SizeConstraint::Definite(block)),
            style: containing_block_for_children.style,
        });
        // Keep the principal box, margins and decoration, but do not
        // produce line boxes, image fragments or positioned descendants
        // for skipped content. A visibility change rebuilds the box tree.
        let hidden = *self.base.style.get_box().get_content_visibility() ==
            style::values::computed::ContentVisibility::Hidden && contained_size.is_some() &&
            !self.base.style.flags.contains(style::computed_value_flags::ComputedValueFlags::FORCE_SKIPPED_GEOMETRY);
        let mut result = if hidden {
            IndependentFormattingContextLayoutResult {
                fragments: Default::default(),
                content_block_size: contained_size.unwrap_or_default(),
                content_inline_size_for_table: None,
                collapsible_margins_in_children: crate::fragment_tree::CollapsedBlockMargins::zero(),
                baselines: Default::default(),
                depends_on_block_constraints: true,
                specific_layout_info: None,
            }
        } else {
            self.layout_without_caching(
                layout_context,
                &mut child_positioning_context,
                contained_block.as_ref().unwrap_or(containing_block_for_children),
                containing_block,
                preferred_aspect_ratio,
                lazy_block_size,
            )
        };
        if let Some(size) = contained_size {
            result.content_block_size = size;
        }
        self.base.cache_independent_formatting_context_layout(
            containing_block_for_children,
            &child_positioning_context,
            content_block_size_under_default_constraint,
            &result,
        );
        positioning_context.append(child_positioning_context);
        (result, false)
    }

    pub(crate) fn layout(
        &self,
        layout_context: &LayoutContext,
        positioning_context: &mut PositioningContext,
        containing_block_for_children: &ContainingBlock,
        containing_block: &ContainingBlock,
        preferred_aspect_ratio: Option<AspectRatio>,
        lazy_block_size: &LazySize,
    ) -> IndependentFormattingContextLayoutResult {
        self.layout_and_is_cached(
            layout_context,
            positioning_context,
            containing_block_for_children,
            containing_block,
            preferred_aspect_ratio,
            lazy_block_size,
            None,
        )
        .0
    }

    pub(crate) fn content_block_size_under_default_constraint(
        &self,
        layout_context: &LayoutContext,
        positioning_context: &mut PositioningContext,
        inline_size: Au,
        containing_block: &ContainingBlock,
        preferred_aspect_ratio: Option<AspectRatio>,
        lazy_block_size: &LazySize,
    ) -> Au {
        if let Some(content_block_size) = self
            .base
            .cached_content_block_size_under_default_constraint_if_applicable(inline_size)
        {
            return content_block_size;
        }
        self.layout(
            layout_context,
            positioning_context,
            &ContainingBlock {
                size: ContainingBlockSize::new(
                    inline_size,
                    SizeConstraint::default(), /* block_size */
                ),
                style: self.style(),
            },
            containing_block,
            preferred_aspect_ratio,
            lazy_block_size,
        )
        .content_block_size
    }

    #[inline]
    pub(crate) fn layout_style(&self) -> LayoutStyle<'_> {
        match &self.contents {
            IndependentFormattingContextContents::Replaced(replaced, _) => {
                replaced.layout_style(&self.base)
            },
            IndependentFormattingContextContents::MathSpace { .. } => LayoutStyle::Default(self.style()),
            IndependentFormattingContextContents::MathFlow(fc, _) |
            IndependentFormattingContextContents::Flow(fc) => fc.layout_style(&self.base),
            IndependentFormattingContextContents::Flex(fc) => fc.layout_style(),
            IndependentFormattingContextContents::Grid(fc) => fc.layout_style(),
            IndependentFormattingContextContents::Table(fc) => fc.layout_style(None),
        }
    }

    #[inline]
    pub(crate) fn preferred_aspect_ratio(
        &self,
        padding_border_sums: &LogicalVec2<Au>,
    ) -> Option<AspectRatio> {
        match &self.contents {
            IndependentFormattingContextContents::Replaced(replaced, _) => {
                replaced.preferred_aspect_ratio(self.style(), padding_border_sums)
            },
            // `aspect-ratio` doesn't apply to internal table boxes.
            // Note: Widgets ignore `display`, so check whether this actually is a
            // table cell in layout instead of checking the computed `display`.
            IndependentFormattingContextContents::MathFlow(bfc, _) |
            IndependentFormattingContextContents::Flow(bfc) if bfc.is_table_cell => None,
            // Aspect ratio on tables is underspecified.
            // https://github.com/w3c/csswg-drafts/issues/11419
            IndependentFormattingContextContents::Table(_) => None,
            IndependentFormattingContextContents::MathSpace { .. } |
            IndependentFormattingContextContents::MathFlow(_, _) |
            IndependentFormattingContextContents::Flow(_) |
            IndependentFormattingContextContents::Flex(_) |
            IndependentFormattingContextContents::Grid(_) => self
                .style()
                .preferred_aspect_ratio_for_non_replaced(padding_border_sums),
        }
    }

    pub(crate) fn attached_to_tree(&self, layout_box: WeakLayoutBox) {
        match &self.contents {
            IndependentFormattingContextContents::Replaced(_, widget) => {
                if let Some(widget) = widget {
                    widget.borrow_mut().base.parent_box.replace(layout_box);
                }
            },
            IndependentFormattingContextContents::MathSpace { .. } => {},
            IndependentFormattingContextContents::MathFlow(contents, _) |
            IndependentFormattingContextContents::Flow(contents) => {
                contents.attached_to_tree(layout_box)
            },
            IndependentFormattingContextContents::Flex(contents) => {
                contents.attached_to_tree(layout_box)
            },
            IndependentFormattingContextContents::Grid(contents) => {
                contents.attached_to_tree(layout_box)
            },
            IndependentFormattingContextContents::Table(contents) => {
                contents.attached_to_tree(layout_box)
            },
        }
    }

    pub(crate) fn subtree_size(&self) -> usize {
        self.base.subtree_size()
    }

    /// Set whether this [`IndependentFormattingContext`] is selected. Returns `true` if
    /// anything changed.
    pub(crate) fn set_selection(&self, selected: bool) -> bool {
        match &self.contents {
            IndependentFormattingContextContents::Replaced(replaced_contents, ..) => {
                replaced_contents.set_selection(selected)
            },
            _ => false,
        }
    }

    pub(crate) fn inline_formatting_context(&self) -> Option<&InlineFormattingContext> {
        match &self.contents {
            IndependentFormattingContextContents::MathFlow(block_formatting_context, _) |
            IndependentFormattingContextContents::Flow(block_formatting_context) => {
                block_formatting_context.inline_formatting_context()
            },
            _ => None,
        }
    }

    pub(crate) fn content_alignment_for_block_formatting_context(&self) -> ContentAlignment {
        match &self.contents {
            IndependentFormattingContextContents::MathFlow(block_formatting_context, _) |
            IndependentFormattingContextContents::Flow(block_formatting_context) => {
                block_formatting_context.content_alignment(&self.base)
            },
            _ => panic!("Not a block formattign context"),
        }
    }
}

impl ComputeInlineContentSizes for IndependentFormattingContextContents {
    fn compute_inline_content_sizes(
        &self,
        layout_context: &LayoutContext,
        constraint_space: &ConstraintSpace,
    ) -> InlineContentSizesResult {
        match self {
            Self::Replaced(inner, _) => {
                inner.compute_inline_content_sizes(layout_context, constraint_space)
            },
            Self::MathSpace { .. } => InlineContentSizesResult {
                sizes: ContentSizes::default(),
                depends_on_block_constraints: false,
            },
            Self::MathFlow(inner, math) => {
                if let Some(fraction) = math.fraction(inner) {
                    return fraction.inline_content_sizes(layout_context, constraint_space);
                }
                inner.compute_inline_content_sizes(layout_context, constraint_space)
            },
            Self::Flow(inner) => {
                inner.compute_inline_content_sizes(layout_context, constraint_space)
            },
            Self::Flex(inner) => {
                inner.compute_inline_content_sizes(layout_context, constraint_space)
            },
            Self::Grid(inner) => {
                inner.compute_inline_content_sizes(layout_context, constraint_space)
            },
            Self::Table(inner) => {
                inner.compute_inline_content_sizes(layout_context, constraint_space)
            },
        }
    }
}
