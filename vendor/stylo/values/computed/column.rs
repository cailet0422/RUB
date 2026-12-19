/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Computed types for the column properties.

use crate::values::computed::PositiveInteger;
use crate::values::generics::column::GenericColumnCount;
pub use crate::values::specified::column::{ColumnFill, ColumnSpan, ColumnWrap};

/// A computed type for `column-count` values.
pub type ColumnCount = GenericColumnCount<PositiveInteger>;

pub use crate::values::specified::column::{RuleBreak, RuleOverlap, RuleVisibility};

/// Computed rule endpoint offset.
pub type GapInset = crate::values::generics::column::GenericGapInset<super::LengthPercentage>;

use crate::values::generics::column::RuleList;
/// Widths of successive gap rules.
pub type RuleWidths = RuleList<super::BorderSideWidth, PositiveInteger>;
/// Stroke styles of successive gap rules.
pub type RuleStyles = RuleList<super::BorderStyle, PositiveInteger>;
/// Colors of successive gap rules.
pub type RuleColors = RuleList<super::Color, PositiveInteger>;

impl RuleStyles {
    /// Avoid creating any rule geometry for a fully hidden list.
    pub fn none_or_hidden(&self) -> bool {
        self.parts()
            .all(|(_, v)| v.iter().all(super::BorderStyle::none_or_hidden))
    }
}

impl<T> RuleList<T, PositiveInteger> {
    /// Yield only the values needed by the actual gaps. An automatic repeater
    /// fills space between the fixed prefix and suffix. Otherwise the whole
    /// list cycles. No buffer proportional to a repetition count is needed.
    pub fn for_gaps(&self, gaps: usize) -> impl Iterator<Item = &T> + Clone {
        let mut fixed = 0usize;
        for (repeat, values) in self.parts() {
            let count = match repeat {
                None => 1,
                Some(ColumnCount::Auto) => continue,
                Some(ColumnCount::Integer(n)) => n.0 as usize,
            };
            fixed = fixed.saturating_add(values.len().saturating_mul(count));
            if fixed >= gaps {
                break;
            }
        }
        self.parts()
            .flat_map(move |(repeat, values)| {
                let n = match repeat {
                    None => 1,
                    Some(ColumnCount::Auto) => gaps.saturating_sub(fixed),
                    Some(ColumnCount::Integer(n)) => values.len().saturating_mul(n.0 as usize),
                };
                values.iter().cycle().take(n)
            })
            .cycle()
            .take(gaps)
    }
}
