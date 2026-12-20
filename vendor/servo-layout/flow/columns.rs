/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! CSS Multi-column Layout. Lay out each run once at its used column width.
//! Balance by searching the measured break positions. Keep logical coordinates
//! until fragment conversion so RTL and vertical flows progress correctly.

use style::computed_values::box_decoration_break::T as BoxDecorationBreak;
use style::computed_values::contain::T as Contain;
use style::computed_values::position::T as Position;
use style::logical_geometry::WritingMode;
use style::properties::longhands::box_sizing::computed_value::T as BoxSizing;
use style::values::computed::box_::BreakBetween;
use style::values::computed::column::ColumnWrap;
use style::values::computed::length::NonNegativeLengthOrAuto;
use style::values::computed::{ColumnCount, ColumnFill, ColumnSpan};
use style::values::generics::length::LengthPercentageOrNormal;

use super::*;
use crate::dom::LayoutBox;
use crate::fragment_tree::{ColumnRow, SpecificLayoutInfo};
use crate::geom::PhysicalSides;

struct Columns {
    width: Au,
    gap: Au,
    count: i32,
}

fn specified(style: &ComputedValues) -> (Option<i32>, Option<Au>) {
    let count = match style.get_column().column_count {
        ColumnCount::Auto => None,
        // A UA may impose a limit on column-count. Never allocate by
        // author-supplied count, even if the available inline size is huge.
        ColumnCount::Integer(n) => Some(n.0.clamp(1, 1000)),
    };
    let width = match &style.get_column().column_width {
        NonNegativeLengthOrAuto::Auto => None,
        NonNegativeLengthOrAuto::LengthPercentage(px) => Some(Au::from(px.0).max(Au::from_px(1))),
    };
    (count, width)
}

fn gap(style: &ComputedValues, basis: Au) -> Au {
    match style.get_column_gap() {
        LengthPercentageOrNormal::Normal => style.get_font().font_size.computed_size().into(),
        LengthPercentageOrNormal::LengthPercentage(value) => value.to_used_value(basis),
    }
}

pub(super) fn intrinsic(style: &ComputedValues, sizes: &mut ContentSizes) {
    let (count, width) = specified(style);
    let n = count.unwrap_or(1);
    let gaps = gap(style, Au(0)).scale_by((n - 1) as f32);
    sizes.min_content = if let Some(width) = width {
        sizes.min_content.min(width)
    } else {
        sizes.min_content.scale_by(n as f32) + gaps
    };
    sizes.max_content = sizes
        .max_content
        .max(width.unwrap_or_default())
        .scale_by(n as f32)
        + gaps;
}

impl Columns {
    /// <https://drafts.csswg.org/css-multicol/#pseudo-algorithm>
    fn resolve(cb: &ContainingBlock) -> Self {
        let (count, width) = specified(cb.style);
        let inline = cb.inline_size();
        let gap = gap(cb.style, inline);
        let count = match width {
            Some(width) => ((inline + gap).0 / (width + gap).0).clamp(1, count.unwrap_or(1000)),
            None => count.unwrap_or(1),
        };
        let width = (inline - gap.scale_by((count - 1) as f32)).max(Au(0)) / count;
        Self { width, gap, count }
    }
}

/// A line or an atomic block in the unfragmented flow. Margins between
/// columns are discarded. Padding and borders follow their respective boxes.
struct Unit {
    start: Au,
    end: Au,
    forced: bool,
    edges: Option<Edges>,
    nested: Option<Box<Children>>,
}

fn forces_column(value: BreakBetween) -> bool {
    matches!(value, BreakBetween::Column | BreakBetween::Always)
}

/// Store break positions only for nested flows. Ordinary empty boxes
/// require neither a child scan nor additional allocations.
struct Children {
    leaves: Vec<Leaf>,
    cuts: Vec<Au>,
    /// If the children form monolithic rows, cuts are opportunities
    /// between complete rows, not forced breaks.
    atomic_rows: bool,
}

impl Children {
    fn new(
        owner: &BlockLevelBox,
        container: &BoxFragment,
        size: LogicalVec2<Au>,
        mode: WritingMode,
        block_edges: Au,
    ) -> Option<Box<Self>> {
        let mut leaves = Vec::new();
        let mut hints = Vec::new();
        for (index, fragment) in container.children.iter().enumerate() {
            leaves.push(Leaf::new(owner, index, fragment, size, mode, &mut hints)?);
        }

        let mut cuts = Vec::new();
        let atomic_rows = leaves.iter().any(|leaf| leaf.monolithic);
        if atomic_rows {
            // Item positions with parallel overflow or a mixture of
            // splittable and monolithic rows require a separate layout.
            if block_edges != Au(0)
                || !hints.is_empty()
                || leaves.iter().any(|leaf| !leaf.monolithic)
            {
                return None;
            }
            let mut end = Au(0);
            let mut row = Au(0);
            for leaf in &leaves {
                let top = leaf.rect.start_corner.block;
                let bottom = top + leaf.rect.size.block;
                if top == row && bottom == end {
                    continue;
                }
                if top != end {
                    return None;
                }
                if top > Au(0) {
                    cuts.push(top);
                }
                row = top;
                end = bottom;
            }
            if end != size.block {
                return None;
            }
        } else if !hints.is_empty() {
            // A forced break expands an automatic parent to the end of
            // this column. Definite sizes can produce parallel overflow.
            if block_edges != Au(0) || !container.style().box_size(mode).block.is_initial() {
                return None;
            }
            // A forced break wins over avoidance at the same boundary.
            // Do not split items that extend across a requested row break.
            hints.sort_unstable_by_key(|&(offset, force)| (offset, !force));
            hints.dedup_by_key(|hint| hint.0);
            for (offset, force) in hints {
                if !force || offset == Au(0) || offset == size.block {
                    return None;
                }
                cuts.push(offset);
            }
            for leaf in &leaves {
                let top = leaf.rect.start_corner.block;
                let next = cuts.partition_point(|cut| *cut <= top);
                if cuts
                    .get(next)
                    .is_some_and(|cut| *cut < top + leaf.rect.size.block)
                {
                    return None;
                }
            }
        }
        Some(Box::new(Self {
            leaves,
            cuts,
            atomic_rows,
        }))
    }
}

impl BlockContainer {
    pub(crate) fn column_child_box(&self, index: usize) -> Option<LayoutBox> {
        let BlockContainer::BlockLevelBoxes(children) = self else {
            return None;
        };
        let child = children.get(index)?;
        Some(LayoutBox::BlockLevel(child.clone()))
    }
}

/// Simple in-flow boxes in a block, flex or grid container can be
/// continued together when their geometry is fully determined before
/// fragmentation. Keep original fragments for incremental cache reuse.
struct Leaf {
    owner: LayoutBox,
    fragment: Arc<BoxFragment>,
    rect: LogicalRect<Au>,
    monolithic: bool,
}

impl Leaf {
    fn new(
        owner: &BlockLevelBox,
        index: usize,
        fragment: &Fragment,
        size: LogicalVec2<Au>,
        mode: WritingMode,
        hints: &mut Vec<(Au, bool)>,
    ) -> Option<Self> {
        use style::values::computed::BreakWithin;
        let Fragment::Box(child) = fragment else {
            return None;
        };
        let style = child.style();
        if !child.children.is_empty()
            || child.specific_layout_info().is_some()
            || child
                .base
                .flags
                .intersects(FragmentFlags::IS_REPLACED | FragmentFlags::IS_WIDGET)
            || !matches!(*style.get_display(), Display::Block | Display::FlowRoot)
            || style.get_box().position != Position::Static
            || style.writing_mode.is_vertical() != mode.is_vertical()
            || !matches!(
                style.get_break_inside(),
                BreakWithin::Auto | BreakWithin::AvoidPage
            )
            || style.establishes_scroll_container(child.base.flags)
        {
            return None;
        }
        let edges = LogicalSides::from_physical(&(child.padding() + child.border()), mode);
        let rect = LogicalRect::from_physical(child.content_rect(), mode, size);
        if edges.block_start != Au(0)
            || edges.block_end != Au(0)
            || rect.size.block <= Au(0)
            || rect.start_corner.block < Au(0)
            || rect.start_corner.block + rect.size.block > size.block
        {
            return None;
        }
        let start = rect.start_corner.block;
        for (position, value) in [
            (start, *style.get_break_before()),
            (start + rect.size.block, *style.get_break_after()),
        ] {
            if !matches!(value, BreakBetween::Auto | BreakBetween::AvoidPage) {
                hints.push((position, forces_column(value)));
            }
        }
        let owner = match owner {
            BlockLevelBox::SameFormattingContextBlock(block) => {
                block.contents.column_child_box(index)
            }
            BlockLevelBox::Independent(block) => block.column_child_box(index),
            _ => None,
        }?;
        let tag = child.base.tag?;
        if owner.with_base(|base| base.base_fragment_info.tag)? != Some(tag) {
            return None;
        }
        Some(Self {
            owner,
            fragment: child.clone(),
            rect,
            // Orthogonal children were excluded above. Only block-axis
            // containment prevents fragmentation in this writing mode.
            monolithic: style
                .effective_containment(child.base.flags)
                .contains(Contain::BLOCK_SIZE),
        })
    }

    fn restore(&self) {
        self.owner.with_base(|base| {
            if !matches!(base.fragments().as_slice(), [Fragment::Box(old)] if Arc::ptr_eq(old, &self.fragment)) {
                base.set_fragment(Fragment::Box(self.fragment.clone()));
            }
        });
    }

    fn slice(
        &self,
        mode: WritingMode,
        start: Au,
        end: Au,
        decoration: Edges,
    ) -> Option<FragmentAndLogicalRect> {
        // Intersect with the part of the parent's original content box
        // in this column. Cloned edges use space in every fragment.
        let offset = decoration.before - decoration.repeated;
        let start = (start - offset).max(Au(0));
        let end = end - offset - decoration.repeated;
        let top = self.rect.start_corner.block;
        let bottom = top + self.rect.size.block;
        let first = top.max(start);
        let last = bottom.min(end);
        if first >= last {
            return None;
        }
        let mut rect = self.rect;
        rect.start_corner.block = first - start;
        rect.size.block = last - first;
        let sliced = slice_box(
            &self.fragment,
            rect,
            mode,
            first == top,
            last == bottom,
            FragmentChildren::default(),
        );
        self.owner.with_base(|base| {
            if first == top {
                base.clear_fragments();
            }
            base.add_fragment(sliced.fragment.clone());
        });
        Some(sliced)
    }
}

/// Amount of unbreakable border and padding at each edge of a box.
/// Repeated edges consume extra space when the specified size applies
/// to content. A definite border-box size already includes decoration.
#[derive(Clone, Copy)]
struct Edges {
    before: Au,
    after: Au,
    repeated: Au,
    avoid: bool,
}

impl Edges {
    fn minimum(self) -> Au {
        self.before.max(self.after).max(Au(1))
    }
}

impl Unit {
    fn leaves(&self) -> &[Leaf] {
        self.nested
            .as_ref()
            .map_or(&[], |children| children.leaves.as_slice())
    }

    fn cuts(&self) -> &[Au] {
        self.nested
            .as_ref()
            .map_or(&[], |children| children.cuts.as_slice())
    }

    fn children_for_part(&self, mode: WritingMode, piece: Piece) -> FragmentChildren {
        let Some(edges) = self.edges else {
            return FragmentChildren::default();
        };
        FragmentChildren::Logical(
            self.leaves()
                .iter()
                .filter_map(|leaf| {
                    leaf.slice(
                        mode,
                        piece.start - self.start,
                        piece.end - self.start,
                        edges,
                    )
                })
                .collect(),
        )
    }

    fn atomic_rows(&self) -> bool {
        self.nested.as_ref().is_some_and(|c| c.atomic_rows)
    }

    fn minimum(&self) -> Au {
        if self.atomic_rows() {
            return self
                .leaves()
                .iter()
                .map(|leaf| leaf.rect.size.block)
                .max()
                .unwrap_or_default();
        }
        self.edges
            .filter(|e| !e.avoid)
            .map_or(self.end - self.start, Edges::minimum)
    }
}

fn units(
    items: &[FragmentAndLogicalRect],
    mode: WritingMode,
    owners: Option<&[ArcRefCell<BlockLevelBox>]>,
) -> Vec<Unit> {
    let mut break_after = false;
    items
        .iter()
        .enumerate()
        .map(|(i, item)| {
            let mut nested = None;
            let mut start = item.logical_rect.start_corner.block;
            let mut end = start + item.logical_rect.size.block;
            let mut forced = std::mem::take(&mut break_after);
            let mut edges = None;
            if let Some(b) = item.fragment.retrieve_box_fragment() {
                let sides = LogicalSides::from_physical(&(b.padding() + b.border()), mode);
                start -= sides.block_start;
                end += sides.block_end;
                let style = b.style();
                forced |= forces_column(*style.get_break_before());
                break_after = forces_column(*style.get_break_after());
                // Containers with multiple tracks or children need
                // their own continuation layout.
                use style::values::computed::BreakWithin;
                if let Some(owners) = owners
                    && matches!(item.fragment, Fragment::Box(_))
                    && matches!(
                        *style.get_display(),
                        Display::Block | Display::FlowRoot | Display::Flex | Display::Grid
                    )
                    && !b
                        .base
                        .flags
                        .intersects(FragmentFlags::IS_REPLACED | FragmentFlags::IS_WIDGET)
                    && !style.establishes_scroll_container(b.base.flags)
                    && b.children.len() < MAX_SLICES as usize
                    && style.writing_mode.is_vertical() == mode.is_vertical()
                    && !style
                        .effective_containment(b.base.flags)
                        .contains(Contain::BLOCK_SIZE)
                    && match b.specific_layout_info().as_deref() {
                        None => true,
                        Some(SpecificLayoutInfo::Grid(grid)) => {
                            let count = b.children.len() + 1;
                            grid.info.rows.positions.len() <= count
                                && grid.info.columns.positions.len() <= count
                        }
                        Some(SpecificLayoutInfo::FlexRules(lines)) => lines.is_empty(),
                        _ => false,
                    }
                {
                    let clone =
                        style.get_border().box_decoration_break == BoxDecorationBreak::Clone;
                    let total = sides.block_start + sides.block_end;
                    let repeated =
                        if clone && style.get_position().box_sizing == BoxSizing::ContentBox {
                            total
                        } else {
                            Au(0)
                        };
                    let decoration = Edges {
                        before: if clone { total } else { sides.block_start },
                        after: if clone { total } else { sides.block_end },
                        repeated,
                        avoid: !matches!(
                            style.get_break_inside(),
                            BreakWithin::Auto | BreakWithin::AvoidPage
                        ),
                    };
                    if !b.children.is_empty()
                        && style.writing_mode == mode
                        && (!clone || total == repeated)
                    {
                        let owner = owners[i].borrow();
                        // Reject the entire run if any fragment needs a
                        // fresh layout, or the box order does not match.
                        nested = Children::new(&owner, &b, item.logical_rect.size, mode, total);
                    }
                    if b.children.is_empty() || nested.is_some() {
                        edges = Some(decoration);
                    }
                }
            }
            Unit {
                start,
                end,
                forced,
                edges,
                nested,
            }
        })
        .collect()
}

// This cap is for additional fragments, never for existing DOM nodes.
const MAX_SLICES: i32 = 4096;

#[derive(Clone, Copy)]
struct Piece {
    column: i32,
    column_start: Au,
    start: Au,
    end: Au,
    fill: Au,
}

/// Probe and commit use the same break calculations. Computing the number of
/// whole intermediate columns is O(1) even in a binary-search balance probe.
fn distribute(units: &[Unit], limit: Au, mut place: Option<impl FnMut(usize, Piece)>) -> (i32, Au) {
    let mut column_start = Au(0);
    let mut column = 0;
    let mut max_height = Au(0);
    let mut has_content = false;
    let mut budget = MAX_SLICES;
    for (index, item) in units.iter().enumerate() {
        // Charge each copied child, including fragments at forced
        // breaks. Budgeting before emission bounds both work and memory.
        let cost = 1 + item.leaves().len() as i32;
        let mut cuts = item.cuts();
        let charge = cuts.len() as i32 * cost;
        if charge > budget {
            cuts = &[];
        } else {
            budget -= charge;
        }
        let atomic = item.atomic_rows();
        let mut previous = item.start;
        for (row, end) in cuts
            .iter()
            .map(|cut| item.start + *cut)
            .chain(std::iter::once(item.end))
            .enumerate()
        {
            if atomic && row < cuts.len() {
                // Pack as many complete rows as fit. An oversized first
                // row overflows its fragmentainer without being clipped.
                let first = item.start + cuts[0];
                let start =
                    if previous == item.start && !item.forced && first - column_start <= limit {
                        column_start
                    } else {
                        previous
                    };
                let next = cuts.get(row + 1).map_or(item.end, |cut| item.start + *cut);
                if next - start <= limit {
                    continue;
                }
            }
            let from = std::mem::replace(&mut previous, end);
            let forced = from != item.start || item.forced;
            // Keep avoid boxes together unless the entire column is too
            // small. Drop avoidance before overflowing the content.
            let split = item.edges.filter(|edges| {
                !atomic
                    && budget >= cost
                    && from >= column_start
                    && end - from > edges.after
                    && limit > edges.before
                    && limit >= edges.after
                    && (!edges.avoid || end - from > limit)
            });
            if has_content
                && (forced
                    || (end - column_start > limit
                        && split.is_none_or(|e| from - column_start + e.before >= limit)))
            {
                column_start = from;
                column += 1;
                has_content = false;
            }
            let mut start = from;
            if let Some(edges) = split
                && end - column_start > limit
            {
                // Successive cuts advance by the usable space. Reserve the
                // final border and padding together if the last cut is close.
                let stride = limit - edges.repeated;
                let capacity = (end - column_start - limit).0;
                let extra = (1 + (capacity - 1) / stride.0).min(budget / cost);
                let last_cut = end - edges.after;
                if let Some(emit) = place.as_mut() {
                    for _ in 0..extra {
                        let next = (column_start + stride).min(last_cut);
                        emit(
                            index,
                            Piece {
                                column,
                                column_start,
                                start,
                                end: next + edges.repeated,
                                fill: Au(0),
                            },
                        );
                        column += 1;
                        start = next;
                        column_start = next;
                    }
                } else {
                    column += extra;
                    column_start = (column_start + stride * extra).min(last_cut);
                }
                budget -= cost * extra;
                max_height = max_height.max(limit);
            }
            max_height = max_height.max(end - column_start);
            has_content |= end > from;
            if let Some(emit) = place.as_mut() {
                emit(
                    index,
                    Piece {
                        column,
                        column_start,
                        start,
                        end,
                        fill: if end < item.end {
                            (column_start + limit - end).max(Au(0))
                        } else {
                            Au(0)
                        },
                    },
                );
            }
        }
    }
    (column + 1, max_height)
}

/// Give every slice its own physical rect and retain the common DOM tag for
/// getClientRects, painting and hit testing. Never modify the cached original.
fn slice_box(
    source: &BoxFragment,
    mut logical_rect: LogicalRect<Au>,
    mode: WritingMode,
    first: bool,
    last: bool,
    children: FragmentChildren,
) -> FragmentAndLogicalRect {
    let style = source.style().clone();
    let clone = style.get_border().box_decoration_break == BoxDecorationBreak::Clone;
    let trim = |sides: PhysicalSides<Au>, repeat: bool| {
        if repeat {
            return sides;
        }
        let mut logical = LogicalSides::from_physical(&sides, mode);
        if !first {
            logical.block_start = Au(0);
        }
        if !last {
            logical.block_end = Au(0);
        }
        logical.to_physical(mode)
    };
    let sides = PhysicalBoxSides {
        padding: trim(source.padding(), clone),
        border: trim(source.border(), clone),
        margin: trim(source.margin(), false),
    };
    // Breaks are in border-box coordinates. The fragment tree stores content
    // rects, including when the last piece consists only of end decoration.
    let edges = LogicalSides::from_physical(&(sides.padding + sides.border), mode);
    logical_rect.start_corner.block += edges.block_start;
    logical_rect.size.block =
        (logical_rect.size.block - edges.block_start - edges.block_end).max(Au(0));
    let content = PhysicalRect::new(
        PhysicalPoint::zero(),
        logical_rect.size.to_physical_size(style.writing_mode),
    );
    let mut part = BoxFragment::new(
        BaseFragmentInfo {
            tag: source.base.tag,
            flags: source.base.flags,
        },
        style,
        children,
        content,
        sides,
        // Preserve the first fragment's CSSOM grid information without
        // multiplying track metadata by the number of continuations.
        if first {
            source.specific_layout_info().as_deref().cloned()
        } else {
            None
        },
    );
    part.position_hidden = source.position_hidden;
    part.background_mode = source.background_mode.clone();
    FragmentAndLogicalRect::new(Fragment::Box(Arc::new(part)), logical_rect)
}

fn balance(units: &[Unit], count: i32, full: Au, cap: Option<Au>) -> Au {
    let mut high = cap.unwrap_or(full).min(full).max(Au(0));
    if count == 1 || units.is_empty() || (units.len() == 1 && units[0].edges.is_none()) {
        return high;
    }
    let mut low = units
        .iter()
        .map(Unit::minimum)
        .max()
        .unwrap_or_default()
        .max(Au(0))
        .min(high);
    // Probe just the break positions. Neither style nor layout is repeated.
    while low < high {
        let mid = low + (high - low) / 2;
        if distribute(units, mid, None::<fn(usize, Piece)>).0 > count {
            low = mid + Au(1);
        } else {
            high = mid;
        }
    }
    high
}

enum Run<'a> {
    Blocks(&'a [ArcRefCell<BlockLevelBox>]),
    Lines(&'a InlineFormattingContext),
}

pub(super) fn layout(
    context: &BlockFormattingContext,
    layout: &LayoutContext,
    positioned: &mut PositioningContext,
    cb: &ContainingBlock,
) -> IndependentFormattingContextLayoutResult {
    let mode = cb.style.writing_mode;
    let columns = Columns::resolve(cb);
    let c = cb.style.get_column();
    let desired = match &c.column_height {
        NonNegativeLengthOrAuto::Auto => None,
        NonNegativeLengthOrAuto::LengthPercentage(px) => Some(Au::from(px.0)),
    };
    let wrap = match c.column_wrap {
        ColumnWrap::Auto => desired.is_some(),
        ColumnWrap::Wrap => true,
        ColumnWrap::Nowrap => false,
    };
    let row_gap = if wrap {
        match cb.style.get_row_gap() {
            LengthPercentageOrNormal::Normal => {
                cb.style.get_font().font_size.computed_size().into()
            }
            LengthPercentageOrNormal::LengthPercentage(v) => {
                v.to_used_value(cb.block_size().unwrap_or_default())
            }
        }
    } else {
        Au(0)
    };
    let paint = !c.column_rule_style.none_or_hidden() || !c.row_rule_style.none_or_hidden();
    let mut fragments = FragmentChildren::default();
    let mut offset = Au(0);
    let mut baselines = Baselines::default();
    let mut rules = Vec::new();
    let mut add_run = |run: Run<'_>, span: bool| {
        let width = if span {
            cb.inline_size()
        } else {
            columns.width
        };
        let run_cb = ContainingBlock {
            style: cb.style,
            size: ContainingBlockSize {
                inline_size: width,
                ..cb.size.clone()
            },
        };
        let mut state = (context.contains_floats || !layout.allow_parallel_layout)
            .then(|| SequentialLayoutState::new(width));
        let before = positioned.len();
        let collapse = CollapsibleWithParentStartMargin(false);
        let ignore = LogicalSides1D::new(false, false);
        let blocks = match &run {
            Run::Blocks(boxes) => Some(*boxes),
            _ => None,
        };
        let mut result = match run {
            Run::Blocks(boxes) => layout_block_level_children(
                layout,
                positioned,
                boxes,
                &run_cb,
                state.as_mut(),
                collapse,
                ignore,
            ),
            Run::Lines(ifc) => ifc.layout(
                layout,
                positioned,
                &run_cb,
                state.as_mut(),
                collapse,
                ignore,
            ),
        };
        let clearance =
            state.and_then(|s| s.calculate_clearance(Clear::Both, &CollapsedMargin::zero()));
        let full = result.content_block_size
            + result.collapsible_margins_in_children.end.solve()
            + clearance.unwrap_or_default();
        let FragmentChildren::Logical(ref mut items) = result.fragments;
        let mut starts = Vec::new();
        let stride = columns.width + columns.gap;
        let mut last_start = Au(0);
        let mut row_height = Au(0);
        let (used, height) = if span {
            for item in items {
                item.logical_rect.start_corner.block += offset;
            }
            (1, full)
        } else {
            let owners = blocks.filter(|v| v.len() == items.len());
            let units = units(items, mode, owners);
            let remaining =
                desired.or_else(|| cb.block_size().map(|size| (size - offset).max(Au(0))));
            // A definite max-block-size constrains column filling without
            // forcing a short run to grow to the size of its container.
            let cap = remaining.or_else(|| match cb.size.maybe_quirky_block_size {
                crate::sizing::SizeConstraint::MinMax(min, Some(max)) => {
                    Some((max.max(min) - offset).max(Au(0)))
                }
                _ => None,
            });
            let auto = c.column_fill == ColumnFill::Auto;
            let limit = match (auto, cap) {
                (true, Some(size)) => size,
                _ => balance(&units, columns.count, full, cap),
            };
            let step = remaining.unwrap_or(limit) + row_gap;
            let mut split_items: Option<Vec<FragmentAndLogicalRect>> = None;
            let (used, measured) = distribute(
                &units,
                limit,
                Some(|i: usize, part: Piece| {
                    let col = part.column;
                    let start = part.column_start;
                    let (row, slot) = if wrap {
                        (col / columns.count, col % columns.count)
                    } else {
                        (0, col)
                    };
                    let shift = LogicalVec2 {
                        inline: stride.scale_by(slot as f32),
                        block: offset + step.scale_by(row as f32) - start,
                    };
                    if before != positioned.len() && start != last_start {
                        starts.push((start, shift));
                    }
                    last_start = start;
                    if (part.start != units[i].start || part.end != units[i].end)
                        && let Some(owners) = owners
                        && let Fragment::Box(source) = &items[i].fragment
                    {
                        let out = split_items.get_or_insert_with(|| {
                            let mut out = Vec::with_capacity(items.len());
                            out.extend_from_slice(&items[..i]);
                            out
                        });
                        let mut rect = items[i].logical_rect;
                        rect.start_corner.block = part.start;
                        rect.start_corner += shift;
                        rect.size.block = part.end - part.start + part.fill;
                        let new = slice_box(
                            source,
                            rect,
                            mode,
                            part.start == units[i].start,
                            part.end == units[i].end,
                            units[i].children_for_part(mode, part),
                        );
                        owners[i].borrow().with_base(|base| {
                            if part.start == units[i].start {
                                base.clear_fragments();
                            }
                            base.add_fragment(new.fragment.clone());
                        });
                        out.push(new);
                    } else {
                        for leaf in units[i].leaves() {
                            leaf.restore();
                        }
                        items[i].logical_rect.start_corner += shift;
                        if let Some(out) = split_items.as_mut() {
                            out.push(items[i].clone());
                        }
                    }
                }),
            );
            if let Some(split) = split_items {
                *items = split;
            }
            let height = if used == 1 { full } else { measured };
            let extra_rows = if wrap { (used - 1) / columns.count } else { 0 };
            let last = cap.map_or(height, |max| {
                if (auto && remaining.is_some()) || desired.is_some() || extra_rows > 0 {
                    max
                } else {
                    height.min(max)
                }
            });
            row_height = if extra_rows > 0 { step - row_gap } else { last };
            (used, step.scale_by(extra_rows as f32) + last)
        };
        if before != positioned.len() {
            positioned.adjust_for_columns(
                before,
                mode,
                LogicalVec2 {
                    inline: width,
                    block: full,
                },
                offset,
                &starts,
            );
        }
        if baselines.first.is_none() {
            baselines.first = result.baselines.first.map(|baseline| baseline + offset);
        }
        if let Some(last) = result.baselines.last {
            let row = if wrap && !span {
                (used - 1) / columns.count
            } else {
                0
            };
            baselines.last =
                Some(last + offset + (row_height + row_gap).scale_by(row as f32) - last_start);
        }
        if paint && !span {
            let count = if wrap {
                columns.count
            } else {
                columns.count.max(used)
            };
            let rows = 1 + (used - 1) / count;
            for row in 0..rows.min(4096) {
                if rules.len() >= 4096 {
                    break;
                }
                let start = offset + (row_height + row_gap).scale_by(row as f32);
                let end = if desired.is_none() && row == 0 && rows == 1 && offset == Au(0) {
                    cb.block_size().unwrap_or(row_height)
                } else {
                    start + row_height
                };
                rules.push(ColumnRow {
                    start,
                    end,
                    stride,
                    gap: columns.gap,
                    slots: count as usize,
                    used: (used - row * count).min(count) as usize,
                    wrapped: row > 0,
                });
            }
        }
        fragments.append(result.fragments);
        offset += height;
    };
    match &context.contents {
        BlockContainer::InlineFormattingContext(ifc) => add_run(Run::Lines(ifc), false),
        BlockContainer::BlockLevelBoxes(boxes) => {
            let mut first = 0;
            for (index, item) in boxes.iter().enumerate() {
                let spans = item.borrow().with_base(|b| {
                    b.style.get_column().column_span == ColumnSpan::All
                        && !b.style.get_box().position.is_absolutely_positioned()
                });
                if !spans {
                    continue;
                }
                if first < index {
                    add_run(Run::Blocks(&boxes[first..index]), false);
                }
                add_run(Run::Blocks(&boxes[index..=index]), true);
                first = index + 1;
            }
            if first < boxes.len() {
                add_run(Run::Blocks(&boxes[first..]), false);
            }
        }
    }
    IndependentFormattingContextLayoutResult {
        fragments,
        baselines,
        depends_on_block_constraints: true,
        content_block_size: offset,
        content_inline_size_for_table: None,
        specific_layout_info: (!rules.is_empty())
            .then(|| SpecificLayoutInfo::Columns(rules.into_boxed_slice())),
        collapsible_margins_in_children: CollapsedBlockMargins::zero(),
    }
}
