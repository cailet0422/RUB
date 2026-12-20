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
    // Interior caps still have a nonzero percentage basis. A join with a
    // continuing collinear segment can have zero perpendicular stroke width.
    gap: Au,
    join_width: Option<Au>,
}

impl End {
    fn cap(position: Au) -> Self {
        Self::crossing(position, Au(0), None)
    }

    fn crossing(position: Au, gap: Au, join_width: Option<Au>) -> Self {
        Self {
            position,
            gap: gap.max(Au(0)),
            join_width,
        }
    }

    fn inset(self, cap: &GapInset, junction: &GapInset) -> Au {
        let value = if self.join_width.is_some() {
            junction
        } else {
            cap
        };
        match value {
            GapInset::LengthPercentage(v) => v.to_used_value(self.gap),
            GapInset::OverlapJoin => self
                .join_width
                .map_or(Au(0), |width| -(self.gap + width) / 2),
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

    fn sides(&self, column: bool, line: (usize, usize), track: usize) -> (u8, u8) {
        let item = |n| {
            if column {
                self.entries[track * self.columns + n]
            } else {
                self.entries[n * self.columns + track]
            }
        };
        (item(line.0), item(line.1))
    }

    /// A pair of spanning items, one on each side of a rule, leaves
    /// no perpendicular gap. Keep such a rule in one piece.
    fn flanked(&self, column: bool, line: (usize, usize), after: usize) -> bool {
        if self.entries.is_empty() {
            return false;
        }
        let (left, right) = self.sides(column, line, after);
        let mask = if column {
            Self::CROSS_ROW
        } else {
            Self::CROSS_COLUMN
        };
        left & right & mask != 0
    }

    fn visible(
        &self,
        column: bool,
        line: (usize, usize),
        track: usize,
        visibility: RuleVisibility,
        through: bool,
    ) -> bool {
        if self.entries.is_empty() {
            return !matches!(visibility, RuleVisibility::Between | RuleVisibility::Around);
        }
        let (before, after) = self.sides(column, line, track);
        let bit = if column {
            Self::CROSS_COLUMN
        } else {
            Self::CROSS_ROW
        };
        if !through && after & bit != 0 {
            return false;
        }
        match visibility {
            RuleVisibility::Between => before & after & Self::USED != 0,
            RuleVisibility::Around => (before | after) & Self::USED != 0,
            _ => true,
        }
    }
}

/// Taffy lists tracks in CSS order but reports physical, border-relative
/// positions. Remove auto-fit's collapsed tracks before matching cyclic pens.
/// The usual grid borrows the native lists without allocating an index.
struct GridAxis<'a> {
    positions: &'a [::taffy::Line<f32>],
    indices: Option<Vec<usize>>,
    offset: Au,
    reversed: bool,
}

impl<'a> GridAxis<'a> {
    fn new(
        positions: &'a [::taffy::Line<f32>],
        collapsed: &[std::ops::Range<usize>],
        offset: Au,
        reversed: bool,
    ) -> Self {
        let indices = (!collapsed.is_empty()).then(|| {
            let mut indices = Vec::new();
            let mut start = 0;
            for span in collapsed {
                indices.extend(start..span.start);
                start = span.end;
            }
            indices.extend(start..positions.len());
            indices
        });
        Self {
            positions,
            indices,
            offset,
            reversed,
        }
    }

    fn len(&self) -> usize {
        self.indices.as_ref().map_or(self.positions.len(), Vec::len)
    }

    fn index(&self, n: usize) -> usize {
        self.indices.as_ref().map_or(n, |indices| indices[n])
    }

    fn track(&self, n: usize) -> (Au, Au) {
        let track = &self.positions[self.index(n)];
        let (a, b) = (Au::from_f32_px(track.start), Au::from_f32_px(track.end));
        if self.reversed {
            (self.offset - b, self.offset - a)
        } else {
            (a - self.offset, b - self.offset)
        }
    }
}

/// Yield the union of the spaces between items in two adjacent lines. A
/// crossing gap that meets both sides of the rule makes one junction even
/// if the items on the two sides do not line up.
fn flex_junctions(first: &[(Au, Au)], second: &[(Au, Au)], mut emit: impl FnMut(Au, Au)) {
    let mut left = first.iter().copied().peekable();
    let mut right = second.iter().copied().peekable();
    let mut current: Option<(Au, Au)> = None;
    loop {
        let pair = match (left.peek(), right.peek()) {
            (Some(a), Some(b)) if a.0 <= b.0 => left.next(),
            (Some(_), Some(_)) | (None, Some(_)) => right.next(),
            (Some(_), None) => left.next(),
            (None, None) => break,
        };
        let Some((a, b)) = pair else { break };
        let b = a.max(b);
        match &mut current {
            Some((_, end)) if *end >= a => *end = (*end).max(b),
            _ => {
                if let Some((from, to)) = current.replace((a, b)) {
                    emit(from, to);
                }
            }
        }
    }
    if let Some((a, b)) = current {
        emit(a, b);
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
            let (other_kind, other_visibility, other_breaks) = if column {
                (
                    &c.row_rule_style,
                    c.row_rule_visibility_items,
                    c.row_rule_break,
                )
            } else {
                (
                    &c.column_rule_style,
                    c.column_rule_visibility_items,
                    c.column_rule_break,
                )
            };
            let other_through = matches!(other_breaks, RuleBreak::None);
            let other_width = other_kind
                .for_gaps(1)
                .zip(other.for_gaps(1))
                .next()
                .filter(|(style, _)| !style.none_or_hidden())
                .map_or(Au(0), |(_, width)| width.0);
            let junction = |position, gap| End::crossing(position, gap, Some(other_width));
            let extent = if column { size.block } else { size.inline };
            let mut stroke = |pen: Option<Pen>, mid: Au, a: End, b: End| {
                let Some(Pen { side, width }) = pen else {
                    return;
                };
                if remaining == 0 {
                    return;
                }
                remaining -= 1;
                let begin = a.position + a.inset(cap_start, join_start);
                let end = b.position - b.inset(cap_end, join_end);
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
                                    junction(edge - row.gap, row.gap)
                                };
                                stroke(pen, mid, start, end);
                                start = junction(edge, row.gap);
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
                            junction(row.start, row.start - prev.end)
                        });
                        let b = rows
                            .get(index + 1)
                            .filter(|next| next.wrapped)
                            .map_or(End::cap(row.end), |next| {
                                junction(row.end, next.start - row.end)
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
                    let padding = LogicalSides::from_physical(
                        &(self.fragment.border() + self.fragment.padding()),
                        mode,
                    );
                    let rtl = !mode.is_bidi_ltr();
                    let inline = GridAxis::new(
                        &g.columns.positions,
                        &g.columns.collapsed_tracks,
                        if rtl {
                            size.inline + padding.inline_end
                        } else {
                            padding.inline_start
                        },
                        rtl,
                    );
                    let block = GridAxis::new(
                        &g.rows.positions,
                        &g.rows.collapsed_tracks,
                        padding.block_start,
                        false,
                    );
                    let (tracks, cross) = if column {
                        (inline, block)
                    } else {
                        (block, inline)
                    };
                    let split = matches!(breaks, RuleBreak::Intersection);
                    // Content alignment can leave space between the grid and
                    // its container. A rule only spans the tracks themselves.
                    let (first, last) = if cross.len() == 0 {
                        (Au(0), extent)
                    } else {
                        (cross.track(0).0, cross.track(cross.len() - 1).1)
                    };
                    let through = matches!(breaks, RuleBreak::None);
                    let continuous = !split
                        && (through || cells.entries.is_empty())
                        && !matches!(visibility, RuleVisibility::Between | RuleVisibility::Around);
                    // Resolve cyclic and auto-repeating perpendicular pens once.
                    // Equal ordinary insets do not need junction classification.
                    let classify = cap_start != join_start
                        || cap_end != join_end
                        || matches!(join_start, GapInset::OverlapJoin)
                        || matches!(join_end, GapInset::OverlapJoin);
                    let mut crossing_widths = smallvec::SmallVec::<[Au; 8]>::new();
                    if classify && !continuous && !other_kind.none_or_hidden() {
                        let count = cross.len().saturating_sub(1);
                        crossing_widths.extend(
                            other_kind
                                .for_gaps(count)
                                .zip(other.for_gaps(count))
                                .take(MAX_RULES)
                                .map(|(style, width)| {
                                    if style.none_or_hidden() {
                                        Au(0)
                                    } else {
                                        width.0
                                    }
                                }),
                        );
                    }
                    let mut budget = MAX_CELLS * 2;
                    let count = tracks.len().saturating_sub(1);
                    for (n, pen) in pens(count).take(MAX_RULES).enumerate() {
                        if pen.is_none() {
                            continue;
                        }
                        let mid = (tracks.track(n).1 + tracks.track(n + 1).0) / 2;
                        if continuous || cross.len() == 0 {
                            stroke(pen, mid, End::cap(first), End::cap(last));
                            continue;
                        }
                        if budget < cross.len() {
                            break;
                        }
                        budget -= cross.len();
                        let line = (tracks.index(n), tracks.index(n + 1));
                        let edge = |i: usize, start: bool| {
                            if i == 0 {
                                return End::cap(first);
                            }
                            if i == cross.len() {
                                return End::cap(last);
                            }
                            let a = cross.track(i - 1).1;
                            let b = cross.track(i).0;
                            let position = if start { b } else { a };
                            if !classify {
                                return End::crossing(position, b - a, None);
                            }
                            // CSS Gaps §3.5: an isolated end at an interior gap
                            // is a cap. Check the other three incident segments
                            // before applying an overlap or junction inset.
                            let adjacent = (cross.index(i - 1), cross.index(i));
                            let width = crossing_widths.get(i - 1).copied().unwrap_or(Au(0));
                            let touches = |track| {
                                cells.visible(
                                    !column,
                                    adjacent,
                                    track,
                                    other_visibility,
                                    other_through,
                                )
                            };
                            let opposite = if start { adjacent.0 } else { adjacent.1 };
                            let join_width = if width > Au(0)
                                && (touches(line.0) || touches(line.1))
                            {
                                Some(width)
                            } else if cells.visible(column, line, opposite, visibility, through) {
                                Some(Au(0))
                            } else {
                                None
                            };
                            End::crossing(position, b - a, join_width)
                        };
                        let mut begin = None;
                        for i in 0..cross.len() {
                            if cells.visible(column, line, cross.index(i), visibility, through) {
                                begin.get_or_insert(i);
                                if i + 1 == cross.len()
                                    || (split && !cells.flanked(column, line, cross.index(i + 1)))
                                {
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
                                let pen = cross_pens.next().flatten();
                                let mid = (line.cross_end + next.cross_start) / 2;
                                if !matches!(breaks, RuleBreak::Intersection) {
                                    stroke(pen, mid, End::cap(Au(0)), End::cap(extent));
                                    continue;
                                }
                                let mut begin = End::cap(Au(0));
                                flex_junctions(&line.gaps, &next.gaps, |a, b| {
                                    if budget > 0 {
                                        stroke(pen, mid, begin, junction(a, b - a));
                                        begin = junction(b, b - a);
                                        budget -= 1;
                                    }
                                });
                                if budget > 0 {
                                    stroke(pen, mid, begin, End::cap(extent));
                                    budget -= 1;
                                } else {
                                    break;
                                }
                            }
                            continue;
                        }
                        let first = if i == 0 {
                            End::cap(Au(0))
                        } else {
                            junction(line.cross_start, line.cross_start - lines[i - 1].cross_end)
                        };
                        let last = if let Some(next) = lines.get(i + 1) {
                            junction(line.cross_end, next.cross_start - line.cross_end)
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
