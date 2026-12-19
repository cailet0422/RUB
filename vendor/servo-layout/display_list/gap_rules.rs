/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! CSS Gap Decorations. Work in the content box's logical coordinates so the
//! rule endpoints follow writing direction. Share the final stroke between
//! grid, multi-column layout and flex lines.

use style::values::computed::column::{GapInset, RuleBreak, RuleOverlap, RuleVisibility};

use super::*;
use crate::geom::{LogicalRect, LogicalSides, LogicalVec2};

const MAX_RULES: usize = 8192;
const MAX_CELLS: usize = 65536;

#[derive(Clone, Copy)]
struct Pen {
    side: wr::BorderSide,
    width: Au,
}

#[derive(Clone, Copy)]
struct End {
    position: Au,
    // None denotes the outer edge, Some(0) a zero-sized gap.
    gap: Option<Au>,
}

impl End {
    fn cap(position: Au) -> Self {
        Self {
            position,
            gap: None,
        }
    }

    fn junction(position: Au, gap: Au) -> Self {
        Self {
            position,
            gap: Some(gap.max(Au(0))),
        }
    }

    fn inset(self, cap: &GapInset, junction: &GapInset, other: Au) -> Au {
        let value = if self.gap.is_some() { junction } else { cap };
        match value {
            GapInset::LengthPercentage(v) => v.to_used_value(self.gap.unwrap_or(Au(0))),
            GapInset::OverlapJoin => self.gap.map_or(Au(0), |gap| -(gap + other) / 2),
        }
    }
}

#[derive(Default)]
struct Cells {
    entries: Vec<u8>,
    columns: usize,
}

impl Cells {
    const USED: u8 = 1;
    const CROSS_COLUMN: u8 = 2;
    const CROSS_ROW: u8 = 4;

    // Never allocate proportional to an unbounded implicit grid or iterate
    // over arbitrarily many overlapping spans.
    fn new(grid: &crate::taffy::SpecificTaffyGridInfo) -> Self {
        let g = &grid.info;
        let columns = g.columns.positions.len();
        let rows = g.rows.positions.len();
        let size = rows.saturating_mul(columns);
        if size > MAX_CELLS || g.items.is_empty() {
            return Self::default();
        }
        let mut entries = vec![0; size];
        let mut budget = MAX_CELLS * 4;
        for item in &g.items {
            let x = item.column_start.saturating_sub(1) as usize;
            let y = item.row_start.saturating_sub(1) as usize;
            let right = (item.column_end.saturating_sub(1) as usize).min(columns);
            let bottom = (item.row_end.saturating_sub(1) as usize).min(rows);
            let cost = right
                .saturating_sub(x)
                .saturating_mul(bottom.saturating_sub(y));
            if cost > budget {
                return Self::default();
            }
            budget -= cost;
            for r in y..bottom {
                for c in x..right {
                    let mut flags = Self::USED;
                    if c > x {
                        flags |= Self::CROSS_COLUMN;
                    }
                    if r > y {
                        flags |= Self::CROSS_ROW;
                    }
                    entries[r * columns + c] |= flags;
                }
            }
        }
        Self { entries, columns }
    }

    fn visible(&self, column: bool, line: usize, track: usize, visibility: RuleVisibility) -> bool {
        if self.entries.is_empty() {
            return !matches!(visibility, RuleVisibility::Between | RuleVisibility::Around);
        }
        let (i, delta, bit) = if column {
            (track * self.columns + line, 1, Self::CROSS_COLUMN)
        } else {
            (line * self.columns + track, self.columns, Self::CROSS_ROW)
        };
        if self.entries[i] & bit != 0 {
            return false;
        }
        let before = self.entries[i - delta] & Self::USED != 0;
        let after = self.entries[i] & Self::USED != 0;
        match visibility {
            RuleVisibility::Between => before && after,
            RuleVisibility::Around => before || after,
            _ => true,
        }
    }
}

impl BuilderForBoxFragment<'_> {
    pub(super) fn build_gap_rules(&self, builder: &mut DisplayListBuilder, state: &TraversalState) {
        let style = self.fragment.style();
        let c = style.get_column();
        if c.column_rule_style.none_or_hidden() && c.row_rule_style.none_or_hidden() {
            return;
        }
        let info = self.fragment.specific_layout_info();
        let Some(info) = info.as_deref() else { return };
        let content = self.fragment.content_rect();
        let mode = style.writing_mode;
        let size = LogicalVec2::from_physical_size(&content.size, mode);
        let origin = content.origin.to_vector() + self.containing_block_origin.to_vector();
        let cells = match info {
            SpecificLayoutInfo::Grid(g) => Cells::new(g),
            _ => Cells::default(),
        };
        let first_column = matches!(c.rule_overlap, RuleOverlap::RowOverColumn);
        let mut remaining = MAX_RULES;
        for column in [first_column, !first_column] {
            let (
                kind,
                color,
                width,
                other,
                breaks,
                visibility,
                cap_start,
                cap_end,
                join_start,
                join_end,
            ) = if column {
                (
                    &c.column_rule_style,
                    &c.column_rule_color,
                    &c.column_rule_width,
                    &c.row_rule_width,
                    c.column_rule_break,
                    c.column_rule_visibility_items,
                    &c.column_rule_inset_cap_start,
                    &c.column_rule_inset_cap_end,
                    &c.column_rule_inset_junction_start,
                    &c.column_rule_inset_junction_end,
                )
            } else {
                (
                    &c.row_rule_style,
                    &c.row_rule_color,
                    &c.row_rule_width,
                    &c.column_rule_width,
                    c.row_rule_break,
                    c.row_rule_visibility_items,
                    &c.row_rule_inset_cap_start,
                    &c.row_rule_inset_cap_end,
                    &c.row_rule_inset_junction_start,
                    &c.row_rule_inset_junction_end,
                )
            };
            if kind.none_or_hidden() {
                continue;
            }
            let pens = |count: usize| {
                kind.for_gaps(count)
                    .zip(color.for_gaps(count))
                    .zip(width.for_gaps(count))
                    .map(|((&kind, color), width)| {
                        if kind.none_or_hidden() || width.0 <= Au(0) {
                            return None;
                        }
                        let kind = match kind {
                            BorderStyle::Inset => BorderStyle::Ridge,
                            BorderStyle::Outset => BorderStyle::Groove,
                            v => v,
                        };
                        let side = self.build_border_side(BorderStyleColor::new(
                            kind,
                            style.resolve_color(color),
                        ));
                        Some(Pen {
                            side,
                            width: width.0,
                        })
                    })
            };
            let other = other.for_gaps(1).next().map_or(Au(0), |v| v.0);
            let extent = if column { size.block } else { size.inline };
            let mut stroke = |pen: Option<Pen>, mid: Au, a: End, b: End| {
                let Some(Pen { side, width }) = pen else {
                    return;
                };
                if remaining == 0 {
                    return;
                }
                remaining -= 1;
                let begin = a.position + a.inset(cap_start, join_start, other);
                let end = b.position - b.inset(cap_end, join_end, other);
                if end <= begin {
                    return;
                }
                let mut widths = PhysicalSides::new(Au(0), Au(0), Au(0), Au(0));
                if mode.is_horizontal() == column {
                    widths.left = width
                } else {
                    widths.top = width
                }
                let details = wr::BorderDetails::Normal(wr::NormalBorder {
                    top: side,
                    right: side,
                    bottom: side,
                    left: side,
                    radius: wr::BorderRadius::default(),
                    do_aa: true,
                });
                let corner = mid - width / 2;
                let line = if column {
                    LogicalRect {
                        start_corner: LogicalVec2 {
                            inline: corner,
                            block: begin,
                        },
                        size: LogicalVec2 {
                            inline: width,
                            block: end - begin,
                        },
                    }
                } else {
                    LogicalRect {
                        start_corner: LogicalVec2 {
                            inline: begin,
                            block: corner,
                        },
                        size: LogicalVec2 {
                            inline: end - begin,
                            block: width,
                        },
                    }
                };
                let rect = line
                    .as_physical(mode, size)
                    .translate(origin)
                    .to_webrender();
                let common = builder.common_properties(state, rect, style);
                builder
                    .wr()
                    .push_border(&common, rect, widths.to_webrender(), details);
            };
            match info {
                SpecificLayoutInfo::Columns(rows) => {
                    let mut row_pens = pens(rows.iter().filter(|row| row.wrapped).count());
                    let mut budget = MAX_RULES;
                    for (index, row) in rows.iter().enumerate() {
                        if budget == 0 {
                            break;
                        }
                        let previous = index
                            .checked_sub(1)
                            .and_then(|i| rows.get(i))
                            .filter(|_| row.wrapped);
                        if !column {
                            let Some(prev) = previous else { continue };
                            let pen = row_pens.next().flatten();
                            let mid = (row.start + prev.end) / 2;
                            if !matches!(breaks, RuleBreak::Intersection)
                                && !matches!(
                                    visibility,
                                    RuleVisibility::Between | RuleVisibility::Around
                                )
                            {
                                stroke(pen, mid, End::cap(Au(0)), End::cap(extent));
                                budget -= 1;
                                continue;
                            }
                            let used = match visibility {
                                RuleVisibility::Between => row.used.min(prev.used),
                                RuleVisibility::Around => row.used.max(prev.used),
                                _ => row.slots,
                            };
                            let mut start = End::cap(Au(0));
                            let slots = if matches!(breaks, RuleBreak::Intersection) {
                                used
                            } else {
                                1
                            };
                            for slot in 1..=slots.min(budget) {
                                let end_slot = if slot == slots { used } else { slot };
                                let edge = row.stride.scale_by(end_slot as f32);
                                let end = if end_slot == row.slots {
                                    End::cap(extent)
                                } else {
                                    End::junction(edge - row.gap, row.gap)
                                };
                                stroke(pen, mid, start, end);
                                start = End::junction(edge, row.gap);
                                budget -= 1;
                            }
                            continue;
                        }
                        let slots = match visibility {
                            RuleVisibility::All => row.slots,
                            RuleVisibility::Around => row.used.saturating_add(1).min(row.slots),
                            _ => row.used,
                        };
                        let count = slots.saturating_sub(1);
                        let a = previous.map_or(End::cap(row.start), |prev| {
                            End::junction(row.start, row.start - prev.end)
                        });
                        let b = rows
                            .get(index + 1)
                            .filter(|next| next.wrapped)
                            .map_or(End::cap(row.end), |next| {
                                End::junction(row.end, next.start - row.end)
                            });
                        for (slot, pen) in pens(count).take(budget).enumerate() {
                            stroke(
                                pen,
                                row.stride.scale_by((slot + 1) as f32) - row.gap / 2,
                                a,
                                b,
                            );
                        }
                        budget = budget.saturating_sub(count);
                    }
                }
                SpecificLayoutInfo::Grid(grid) => {
                    let g = &grid.info;
                    let (tracks, cross) = if column {
                        (&g.columns.positions, &g.rows.positions)
                    } else {
                        (&g.rows.positions, &g.columns.positions)
                    };
                    let padding = LogicalSides::from_physical(
                        &(self.fragment.border() + self.fragment.padding()),
                        mode,
                    );
                    let (offset, other_offset) = if column {
                        (padding.inline_start, padding.block_start)
                    } else {
                        (padding.block_start, padding.inline_start)
                    };
                    let split = matches!(breaks, RuleBreak::Intersection);
                    let continuous = !split
                        && cells.entries.is_empty()
                        && !matches!(visibility, RuleVisibility::Between | RuleVisibility::Around);
                    let mut budget = MAX_CELLS * 2;
                    let count = tracks.len().saturating_sub(1);
                    for (n, (pair, pen)) in tracks
                        .windows(2)
                        .zip(pens(count))
                        .take(MAX_RULES)
                        .enumerate()
                    {
                        if pen.is_none() {
                            continue;
                        }
                        let mid = Au::from_f32_px((pair[0].end + pair[1].start) * 0.5) - offset;
                        if continuous || cross.is_empty() {
                            stroke(pen, mid, End::cap(Au(0)), End::cap(extent));
                            continue;
                        }
                        if budget < cross.len() {
                            break;
                        }
                        budget -= cross.len();
                        let edge = |i: usize, start: bool| {
                            if i == 0 {
                                return End::cap(Au(0));
                            }
                            if i == cross.len() {
                                return End::cap(extent);
                            }
                            let a = Au::from_f32_px(cross[i - 1].end) - other_offset;
                            let b = Au::from_f32_px(cross[i].start) - other_offset;
                            End::junction(if start { b } else { a }, b - a)
                        };
                        let mut begin = None;
                        for i in 0..cross.len() {
                            if cells.visible(column, n + 1, i, visibility) {
                                begin.get_or_insert(i);
                                if split || i + 1 == cross.len() {
                                    if let Some(s) = begin.take() {
                                        stroke(pen, mid, edge(s, true), edge(i + 1, false))
                                    }
                                }
                            } else if let Some(s) = begin.take() {
                                stroke(pen, mid, edge(s, true), edge(i, false))
                            }
                        }
                    }
                }
                SpecificLayoutInfo::FlexRules(lines) => {
                    use style::properties::longhands::flex_direction::computed_value::T as FlexDirection;
                    use style::properties::longhands::flex_wrap::computed_value::T as FlexWrap;
                    let wrap_reverse = style.get_position().flex_wrap == FlexWrap::WRAP_REVERSE;
                    let reverse = matches!(
                        style.get_position().flex_direction,
                        FlexDirection::RowReverse | FlexDirection::ColumnReverse
                    );
                    let mut cross_pens = pens(lines.len().saturating_sub(1));
                    let mut budget = MAX_RULES;
                    for index in 0..lines.len() {
                        let i = if wrap_reverse {
                            lines.len() - 1 - index
                        } else {
                            index
                        };
                        let line = &lines[i];
                        if column != line.column_gaps {
                            if let Some(next) = lines.get(i + 1) {
                                stroke(
                                    cross_pens.next().flatten(),
                                    (line.cross_end + next.cross_start) / 2,
                                    End::cap(Au(0)),
                                    End::cap(extent),
                                );
                            }
                            continue;
                        }
                        let first = if i == 0 {
                            End::cap(Au(0))
                        } else {
                            End::junction(
                                line.cross_start,
                                line.cross_start - lines[i - 1].cross_end,
                            )
                        };
                        let last = if let Some(next) = lines.get(i + 1) {
                            End::junction(line.cross_end, next.cross_start - line.cross_end)
                        } else {
                            End::cap(extent)
                        };
                        if budget == 0 {
                            break;
                        }
                        for (index, pen) in pens(line.gaps.len()).take(budget).enumerate() {
                            let index = if reverse {
                                line.gaps.len() - 1 - index
                            } else {
                                index
                            };
                            let (a, b) = line.gaps[index];
                            stroke(pen, (a + b) / 2, first, last)
                        }
                        budget = budget.saturating_sub(line.gaps.len());
                    }
                }
                _ => {}
            }
        }
    }
}
