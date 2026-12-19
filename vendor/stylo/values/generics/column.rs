/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Generic types for the column properties.
use crate::derives::*;

/// A generic type for `column-count` values.
#[derive(
    Animate,
    Clone,
    ComputeSquaredDistance,
    Copy,
    Debug,
    MallocSizeOf,
    Parse,
    PartialEq,
    SpecifiedValueInfo,
    ToAnimatedValue,
    ToAnimatedZero,
    ToComputedValue,
    ToCss,
    ToResolvedValue,
    ToShmem,
    ToTyped,
)]
#[repr(u8)]
#[typed(todo_derive_fields)]
pub enum GenericColumnCount<PositiveInteger> {
    /// A positive integer.
    Integer(PositiveInteger),
    /// The keyword `auto`.
    #[animation(error)]
    Auto,
}

pub use self::GenericColumnCount as ColumnCount;
impl<I> ColumnCount<I> {
    /// Returns whether this value is `auto`.
    #[inline]
    pub fn is_auto(&self) -> bool {
        matches!(self, ColumnCount::Auto)
    }
}

/// Offset at an outer rule cap or at an intersection with another rule.
#[derive(
    Animate,
    Clone,
    ComputeSquaredDistance,
    Copy,
    Debug,
    MallocSizeOf,
    Parse,
    PartialEq,
    SpecifiedValueInfo,
    ToAnimatedValue,
    ToAnimatedZero,
    ToComputedValue,
    ToCss,
    ToResolvedValue,
    ToShmem,
    ToTyped,
)]
#[repr(C, u8)]
pub enum GenericGapInset<L> {
    /// Positive values shorten the line.
    LengthPercentage(L),
    /// Extend through the perpendicular line at the intersection.
    #[animation(error)]
    OverlapJoin,
}

use crate::parser::{Parse, ParserContext};
use crate::values::specified;
use cssparser::Parser;
use std::fmt::{self, Write};
use style_traits::{CssWriter, ParseError, StyleParseErrorKind, ToCss};
use thin_vec::ThinVec;

/// A rule list keeps the common single-value case allocation free. Repetitions
/// are stored in their specified form, even for very large repetition counts.
#[derive(
    Clone,
    Debug,
    MallocSizeOf,
    PartialEq,
    SpecifiedValueInfo,
    ToAnimatedValue,
    ToComputedValue,
    ToResolvedValue,
    ToShmem,
    ToTyped,
)]
#[typed(todo_derive_fields)]
#[repr(C, u8)]
pub enum GenericRuleList<T, I> {
    /// A simple column or row rule.
    Single(T),
    /// One or more comma-separated items, including at most one auto repeater.
    List(ThinVec<GenericRuleItem<T, I>>),
}

/// An entry can repeat a group, but repeaters cannot nest.
#[derive(
    Clone,
    Debug,
    MallocSizeOf,
    PartialEq,
    SpecifiedValueInfo,
    ToAnimatedValue,
    ToComputedValue,
    ToResolvedValue,
    ToShmem,
    ToTyped,
)]
#[typed(todo_derive_fields)]
#[repr(C, u8)]
pub enum GenericRuleItem<T, I> {
    /// A standalone value in a list.
    Value(T),
    /// A fixed or automatic repetition of a nonempty list.
    Repeat(ColumnCount<I>, ThinVec<T>),
}

pub use GenericRuleItem as RuleItem;
pub use GenericRuleList as RuleList;

impl<T, I> RuleList<T, I> {
    /// Iterate the stored groups without expanding repeaters.
    pub fn parts(&self) -> impl Iterator<Item = (Option<&ColumnCount<I>>, &[T])> + Clone {
        let (one, many): (_, &[_]) = match self {
            Self::Single(value) => (Some((None, std::slice::from_ref(value))), &[]),
            Self::List(list) => (None, list.as_slice()),
        };
        one.into_iter().chain(many.iter().map(|item| match item {
            RuleItem::Value(v) => (None, std::slice::from_ref(v)),
            RuleItem::Repeat(n, v) => (Some(n), v.as_slice()),
        }))
    }

    /// Project a shorthand to a longhand while preserving every group boundary.
    pub fn project<U>(&self, f: impl Fn(&T) -> U) -> RuleList<U, I>
    where
        I: Clone,
    {
        match self {
            Self::Single(value) => RuleList::Single(f(value)),
            Self::List(items) => RuleList::List(
                items
                    .iter()
                    .map(|item| match item {
                        RuleItem::Value(v) => RuleItem::Value(f(v)),
                        RuleItem::Repeat(n, v) => {
                            RuleItem::Repeat(n.clone(), v.iter().map(&f).collect())
                        }
                    })
                    .collect(),
            ),
        }
    }
}

impl<T> RuleList<T, specified::PositiveInteger> {
    /// Parse the same grammar for a longhand token or a complete <gap-rule>.
    pub fn parse_with(
        context: &ParserContext,
        input: &mut Parser,
        parse: impl Fn(&ParserContext, &mut Parser) -> Result<T, ParseError>,
    ) -> Result<Self, ParseError> {
        let mut seen_auto = false;
        let mut items = ThinVec::new();
        loop {
            if input
                .try_parse(|i| i.expect_function_matching("repeat"))
                .is_ok()
            {
                let group = input.parse_nested_block(|i| {
                    let count = specified::ColumnCount::parse(context, i)?;
                    if count.is_auto() && std::mem::replace(&mut seen_auto, true) {
                        return Err(ParseError::custom(StyleParseErrorKind::UnspecifiedError));
                    }
                    i.expect_comma()?;
                    let entries = i.parse_comma_separated(|i| parse(context, i))?;
                    Ok(RuleItem::Repeat(count, entries.into_iter().collect()))
                })?;
                items.push(group);
            } else {
                let v = parse(context, input)?;
                if items.is_empty() && input.is_exhausted() {
                    return Ok(Self::Single(v));
                }
                items.push(RuleItem::Value(v));
            }
            if input.try_parse(|i| i.expect_comma()).is_err() {
                break;
            }
        }
        Ok(Self::List(items))
    }
}

impl<T: Parse> Parse for RuleList<T, specified::PositiveInteger> {
    fn parse(context: &ParserContext, input: &mut Parser) -> Result<Self, ParseError> {
        Self::parse_with(context, input, T::parse)
    }
}

impl<T: ToCss, I: ToCss> ToCss for RuleList<T, I> {
    fn to_css<W: Write>(&self, dest: &mut CssWriter<W>) -> fmt::Result {
        for (index, (repeat, items)) in self.parts().enumerate() {
            if index != 0 {
                dest.write_str(", ")?;
            }
            if let Some(count) = repeat {
                dest.write_str("repeat(")?;
                count.to_css(dest)?;
                dest.write_str(", ")?;
            }
            for (index, item) in items.iter().enumerate() {
                if index != 0 {
                    dest.write_str(", ")?;
                }
                item.to_css(dest)?;
            }
            if repeat.is_some() {
                dest.write_char(')')?;
            }
        }
        Ok(())
    }
}
