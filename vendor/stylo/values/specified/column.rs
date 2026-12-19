/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Specified types for the column properties.

use crate::derives::*;
use crate::values::generics::column::GenericColumnCount;
use crate::values::specified::PositiveInteger;

/// A specified type for `column-count` values.
pub type ColumnCount = GenericColumnCount<PositiveInteger>;

/// https://drafts.csswg.org/css-multicol/#propdef-column-fill
#[allow(missing_docs)]
#[derive(
    Clone,
    Copy,
    Debug,
    Deserialize,
    Eq,
    FromPrimitive,
    Hash,
    MallocSizeOf,
    Parse,
    PartialEq,
    Serialize,
    SpecifiedValueInfo,
    ToComputedValue,
    ToCss,
    ToResolvedValue,
    ToShmem,
    ToTyped,
)]
#[repr(u8)]
pub enum ColumnFill {
    Balance,
    Auto,
}

/// https://drafts.csswg.org/css-multicol/#propdef-column-span
#[allow(missing_docs)]
#[derive(
    Clone,
    Copy,
    Debug,
    Deserialize,
    Eq,
    FromPrimitive,
    Hash,
    MallocSizeOf,
    Parse,
    PartialEq,
    Serialize,
    SpecifiedValueInfo,
    ToComputedValue,
    ToCss,
    ToResolvedValue,
    ToShmem,
    ToTyped,
)]
#[repr(u8)]
pub enum ColumnSpan {
    None,
    All,
}

/// Overflow direction for a multicol container.
#[derive(
    Clone, Copy, Debug, Deserialize, Eq, FromPrimitive, Hash, MallocSizeOf,
    Parse, PartialEq, Serialize, SpecifiedValueInfo, ToComputedValue, ToCss,
    ToResolvedValue, ToShmem, ToTyped,
)]
#[repr(u8)]
pub enum ColumnWrap {
    /// Wrap when the column height is specified.
    Auto,
    /// Create additional rows in the block direction.
    Wrap,
    /// Create additional columns in the inline direction.
    Nowrap,
}

/// Specified rule endpoint offset.
pub type GapInset = crate::values::generics::column::GenericGapInset<super::LengthPercentage>;

/// CSS Gap Decorations Level 1
#[allow(missing_docs)]
#[derive(
    Clone,
    Copy,
    Debug,
    Deserialize,
    Eq,
    FromPrimitive,
    Hash,
    MallocSizeOf,
    Parse,
    PartialEq,
    Serialize,
    SpecifiedValueInfo,
    ToComputedValue,
    ToCss,
    ToResolvedValue,
    ToShmem,
    ToTyped,
)]
#[repr(u8)]
pub enum RuleBreak {
    Normal,
    None,
    Intersection,
}

/// CSS Gap Decorations Level 1
#[allow(missing_docs)]
#[derive(
    Clone,
    Copy,
    Debug,
    Deserialize,
    Eq,
    FromPrimitive,
    Hash,
    MallocSizeOf,
    Parse,
    PartialEq,
    Serialize,
    SpecifiedValueInfo,
    ToComputedValue,
    ToCss,
    ToResolvedValue,
    ToShmem,
    ToTyped,
)]
#[repr(u8)]
pub enum RuleOverlap {
    RowOverColumn,
    ColumnOverRow,
}

/// CSS Gap Decorations Level 1
#[allow(missing_docs)]
#[derive(
    Clone,
    Copy,
    Debug,
    Deserialize,
    Eq,
    FromPrimitive,
    Hash,
    MallocSizeOf,
    Parse,
    PartialEq,
    Serialize,
    SpecifiedValueInfo,
    ToComputedValue,
    ToCss,
    ToResolvedValue,
    ToShmem,
    ToTyped,
)]
#[repr(u8)]
pub enum RuleVisibility {
    Normal,
    Between,
    Around,
    All,
}

use crate::values::generics::column::RuleList;
/// Widths of successive gap rules.
pub type RuleWidths = RuleList<super::BorderSideWidth, PositiveInteger>;
/// Stroke styles of successive gap rules.
pub type RuleStyles = RuleList<super::BorderStyle, PositiveInteger>;
/// Colors of successive gap rules.
pub type RuleColors = RuleList<super::Color, PositiveInteger>;
