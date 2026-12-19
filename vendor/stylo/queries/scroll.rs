/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! https://drafts.csswg.org/css-conditional-5/#scroll-state-container

use super::*;
use crate::logical_geometry::{PhysicalSide, WritingMode};

/// Physical edges set by layout. A feature without a value tests for
/// any edge. An axis matches either physical edge along that axis.
#[derive(Clone, Copy, Debug, Default, Eq, MallocSizeOf, PartialEq)]
pub struct ScrollState {
    /// Directions in which more content can be exposed.
    pub scrollable: u8,
    /// Edges with active sticky constraints.
    pub stuck: u8,
    /// Axes with a snap target.
    pub snapped: u8,
    /// Last relative direction of movement in each axis.
    pub scrolled: u8,
}

impl ScrollState {
    /// Physical top.
    pub const TOP: u8 = 1 << (PhysicalSide::Top as u8);
    /// Physical right.
    pub const RIGHT: u8 = 1 << (PhysicalSide::Right as u8);
    /// Physical bottom.
    pub const BOTTOM: u8 = 1 << (PhysicalSide::Bottom as u8);
    /// Physical left.
    pub const LEFT: u8 = 1 << (PhysicalSide::Left as u8);
    /// Horizontal axis.
    pub const X: u8 = Self::LEFT | Self::RIGHT;
    /// Vertical axis.
    pub const Y: u8 = Self::TOP | Self::BOTTOM;
}

#[allow(missing_docs)]
#[derive(Clone, Copy, Debug, Eq, MallocSizeOf, Parse, PartialEq, ToCss, ToShmem)]
pub enum Feature {
    Scrollable,
    Stuck,
    Snapped,
    Scrolled,
}

#[allow(missing_docs)]
#[derive(Clone, Copy, Debug, Eq, MallocSizeOf, Parse, PartialEq, ToCss, ToShmem)]
pub enum Edge {
    None,
    Top,
    Right,
    Bottom,
    Left,
    InlineStart,
    InlineEnd,
    BlockStart,
    BlockEnd,
    Inline,
    Block,
    X,
    Y,
    Both,
}

impl Edge {
    fn valid(self, feature: Feature) -> bool {
        match self {
            Edge::None => true,
            Edge::X | Edge::Y | Edge::Inline | Edge::Block => feature != Feature::Stuck,
            Edge::Both => feature == Feature::Snapped,
            _ => feature != Feature::Snapped,
        }
    }

    fn matches(self, edges: u8, wm: WritingMode) -> bool {
        let side = |side: PhysicalSide| 1u8 << (side as u8);
        let mask = match self {
            Edge::None => return edges == 0,
            Edge::Both => return edges & ScrollState::X != 0 && edges & ScrollState::Y != 0,
            Edge::Top => ScrollState::TOP,
            Edge::Right => ScrollState::RIGHT,
            Edge::Bottom => ScrollState::BOTTOM,
            Edge::Left => ScrollState::LEFT,
            Edge::InlineStart => side(wm.inline_start_physical_side()),
            Edge::InlineEnd => side(wm.inline_end_physical_side()),
            Edge::BlockStart => side(wm.block_start_physical_side()),
            Edge::BlockEnd => side(wm.block_end_physical_side()),
            Edge::Inline if wm.is_vertical() => ScrollState::Y,
            Edge::Block if wm.is_vertical() => ScrollState::X,
            Edge::Inline | Edge::X => ScrollState::X,
            Edge::Block | Edge::Y => ScrollState::Y,
        };
        mask & edges != 0
    }
}

/// Expression inside the scroll-state() function.
#[allow(missing_docs)]
#[derive(Clone, Debug, MallocSizeOf, PartialEq, ToShmem)]
pub enum ScrollQuery {
    Test(Feature, Option<Edge>),
    Not(Box<ScrollQuery>),
    Operation(Box<[ScrollQuery]>, Operator),
    Parens(Box<ScrollQuery>),
}

impl ScrollQuery {
    fn feature(input: &mut Parser) -> Result<Self, ParseError> {
        let feature = Feature::parse(input)?;
        let value = if input.try_parse(|i| i.expect_colon()).is_ok() {
            let edge = Edge::parse(input)?;
            if !edge.valid(feature) {
                return Err(ParseError::custom(StyleParseErrorKind::UnspecifiedError));
            }
            Some(edge)
        } else {
            None
        };
        Ok(Self::Test(feature, value))
    }

    pub(super) fn parse(context: &ParserContext, input: &mut Parser) -> Result<Self, ParseError> {
        if let Ok(feature) = input.try_parse(Self::feature) {
            return Ok(feature);
        }
        Self::parse_internal(context, input, FeatureType::Container, AllowOr::Yes)
    }

    pub(super) fn matches(&self, state: ScrollState, wm: WritingMode) -> bool {
        match self {
            Self::Test(feature, value) => {
                let mask = match feature {
                    Feature::Scrollable => state.scrollable,
                    Feature::Stuck => state.stuck,
                    Feature::Snapped => state.snapped,
                    Feature::Scrolled => state.scrolled,
                };
                value.map_or(mask != 0, |edge| edge.matches(mask, wm))
            }
            Self::Parens(inner) => inner.matches(state, wm),
            Self::Not(inner) => !inner.matches(state, wm),
            Self::Operation(items, Operator::And) => {
                items.iter().all(|item| item.matches(state, wm))
            }
            Self::Operation(items, Operator::Or) => {
                items.iter().any(|item| item.matches(state, wm))
            }
        }
    }
}

impl OperationParser for ScrollQuery {
    fn parse_in_parens(
        context: &ParserContext,
        input: &mut Parser,
        _: FeatureType,
    ) -> Result<Self, ParseError> {
        input.expect_parenthesis_block()?;
        input.parse_nested_block(|input| {
            Self::parse(context, input).map(|q| Self::Parens(Box::new(q)))
        })
    }

    fn new_not(inner: Box<Self>) -> Self {
        Self::Not(inner)
    }

    fn new_operation(items: Box<[Self]>, operator: Operator) -> Self {
        Self::Operation(items, operator)
    }
}

impl ToCss for ScrollQuery {
    fn to_css<W: fmt::Write>(&self, dest: &mut CssWriter<W>) -> fmt::Result {
        match self {
            Self::Test(feature, value) => {
                feature.to_css(dest)?;
                if let Some(value) = value {
                    dest.write_str(": ")?;
                    value.to_css(dest)?;
                }
            }
            Self::Not(query) => {
                dest.write_str("not ")?;
                query.to_css(dest)?;
            }
            Self::Parens(query) => {
                dest.write_char('(')?;
                query.to_css(dest)?;
                dest.write_char(')')?;
            }
            Self::Operation(items, op) => {
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        dest.write_str(if *op == Operator::And {
                            " and "
                        } else {
                            " or "
                        })?;
                    }
                    item.to_css(dest)?;
                }
            }
        }
        Ok(())
    }
}
