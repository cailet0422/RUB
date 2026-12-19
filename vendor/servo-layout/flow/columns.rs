/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! CSS Multi-column Layout. Lay out each run once at its used column width.
//! Balance by searching the measured break positions. Keep logical coordinates
//! until fragment conversion so RTL and vertical flows progress correctly.

use style::logical_geometry::WritingMode;
use style::values::computed::box_::BreakBetween;
use style::values::computed::column::ColumnWrap;
use style::values::computed::length::NonNegativeLengthOrAuto;
use style::values::computed::{ColumnCount, ColumnFill, ColumnSpan};
use style::values::generics::length::LengthPercentageOrNormal;

use super::*;
use crate::fragment_tree::{ColumnRow, SpecificLayoutInfo};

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
}

fn units(items: &[FragmentAndLogicalRect], mode: WritingMode) -> Vec<Unit> {
    let mut break_after = false;
    let force = |b: BreakBetween| matches!(b, BreakBetween::Column | BreakBetween::Always);
    items
        .iter()
        .map(|item| {
            let mut start = item.logical_rect.start_corner.block;
            let mut end = start + item.logical_rect.size.block;
            let mut forced = std::mem::take(&mut break_after);
            if let Some(b) = item.fragment.retrieve_box_fragment() {
                let sides = LogicalSides::from_physical(&(b.padding() + b.border()), mode);
                start -= sides.block_start;
                end += sides.block_end;
                let style = b.style();
                forced |= force(*style.get_break_before());
                break_after = force(*style.get_break_after());
            }
            Unit { start, end, forced }
        })
        .collect()
}

/// Record a break only before a subsequent item. An oversized first item
/// overflows a nonempty column and never generates a string of empty columns.
fn distribute(units: &[Unit], limit: Au, mut place: impl FnMut(usize, i32, Au)) -> (i32, Au) {
    let mut start = Au(0);
    let mut column = 0;
    let mut max_height = Au(0);
    let mut has_content = false;
    for (index, item) in units.iter().enumerate() {
        if has_content && (item.forced || item.end - start > limit) {
            start = item.start;
            column += 1;
            has_content = false;
        }
        max_height = max_height.max(item.end - start);
        has_content |= item.end > item.start;
        place(index, column, start);
    }
    (column + 1, max_height)
}

fn balance(units: &[Unit], count: i32, full: Au, cap: Option<Au>) -> Au {
    let mut high = cap.unwrap_or(full).min(full).max(Au(0));
    if count == 1 || units.len() <= 1 {
        return high;
    }
    let mut low = units
        .iter()
        .map(|u| u.end - u.start)
        .max()
        .unwrap_or_default()
        .max(Au(0))
        .min(high);
    // Probe just the break positions. Neither style nor layout is repeated.
    while low < high {
        let mid = low + (high - low) / 2;
        if distribute(units, mid, |_, _, _| {}).0 > count {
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
            let units = units(items, mode);
            let remaining =
                desired.or_else(|| cb.block_size().map(|size| (size - offset).max(Au(0))));
            let auto = c.column_fill == ColumnFill::Auto;
            let limit = match (auto, remaining) {
                (true, Some(size)) => size,
                _ => balance(&units, columns.count, full, remaining),
            };
            let step = remaining.unwrap_or(limit) + row_gap;
            let (used, measured) = distribute(&units, limit, |i, col, start| {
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
                items[i].logical_rect.start_corner += shift;
            });
            let height = if used == 1 { full } else { measured };
            let extra_rows = if wrap { (used - 1) / columns.count } else { 0 };
            let last = remaining.map_or(height, |max| {
                if auto || desired.is_some() || extra_rows > 0 {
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
