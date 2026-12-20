/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Inline CSS conditions. Keep branch values as ranges into the declaration
//! so an unselected value never has to be expanded or reparsed.
//! https://drafts.csswg.org/css-values-5/#if-notation

use super::{
    ArbitraryDeclarationValue, References, Substitution, SubstitutionParserContext,
    SubstitutionReplacementContext, parse_tokens,
};
use crate::custom_properties::{Name, VariableValue};
use crate::derives::*;
use crate::parser::ParserContext;
use crate::queries::condition::StyleQuery;
use crate::queries::{FeatureType, QueryCondition, QueryFeatureExpression};
use crate::stylesheets::supports_rule::parse_condition_or_declaration;
use crate::stylesheets::{CssRuleType, CustomMediaEvaluator};
use cssparser::{Delimiter, Parser, Token};
use selectors::kleene_value::KleeneValue;
use std::borrow::Cow;
use std::num::NonZeroUsize;
use style_traits::{ParseError, ParsingMode};

/// An ordered sequence of condition/value pairs.
#[derive(Clone, Debug, MallocSizeOf, PartialEq, ToShmem)]
pub struct IfFunction(pub(crate) Box<[Branch]>);

#[derive(Clone, Debug, MallocSizeOf, PartialEq, ToShmem)]
pub(crate) struct Branch {
    test: Test,
    pub(crate) value: ArbitraryDeclarationValue,
}

#[derive(Clone, Debug, MallocSizeOf, PartialEq, ToShmem)]
enum Test {
    // Parse static conditions only once per rule, not once per element.
    Parsed(Box<Condition>),
    Deferred(ArbitraryDeclarationValue),
}

#[derive(Clone, Debug, MallocSizeOf, PartialEq, ToShmem)]
pub(crate) enum Condition {
    Constant(bool),
    Unknown,
    Style(StyleQuery),
    Media(QueryCondition),
    Not(Box<Condition>),
    And(Box<[Condition]>),
    Or(Box<[Condition]>),
}

impl Condition {
    fn parse(css: &str, cx: &ParserContext) -> Self {
        let mut input = Parser::new(css);
        if input
            .try_parse(|p| {
                p.parse_entirely(|i| -> Result<(), ParseError> {
                    Ok(i.expect_ident_matching("else")?)
                })
            })
            .is_ok()
        {
            return Self::Constant(true);
        }
        input
            .parse_entirely(|p| Self::boolean(p, cx, 0))
            .unwrap_or(Self::Unknown)
    }

    fn boolean(input: &mut Parser, cx: &ParserContext, depth: u8) -> Result<Self, ParseError> {
        if depth >= 64 {
            return Err(ParseError::unexpected_token());
        }
        if input.try_parse(|p| p.expect_ident_matching("not")).is_ok() {
            return Ok(Self::Not(Box::new(Self::atom(input, cx, depth)?)));
        }
        let first = Self::atom(input, cx, depth)?;
        if input.is_exhausted() {
            return Ok(first);
        }
        let and = input.try_parse(|p| p.expect_ident_matching("and")).is_ok();
        if !and {
            input.expect_ident_matching("or")?;
        }
        let mut list = vec![first, Self::atom(input, cx, depth)?];
        while !input.is_exhausted() {
            input.expect_ident_matching(if and { "and" } else { "or" })?;
            list.push(Self::atom(input, cx, depth)?);
        }
        Ok(if and {
            Self::And(list.into_boxed_slice())
        } else {
            Self::Or(list.into_boxed_slice())
        })
    }

    fn atom(input: &mut Parser, cx: &ParserContext, depth: u8) -> Result<Self, ParseError> {
        let name = match input.next()? {
            Token::ParenthesisBlock => {
                return input.parse_nested_block(|p| Self::boolean(p, cx, depth + 1));
            }
            Token::Function(name) => name.clone(),
            _ => return Err(ParseError::unexpected_token()),
        };
        let result: Result<_, ParseError> = input.parse_nested_block(|p| {
            if name.eq_ignore_ascii_case("style") {
                return StyleQuery::parse(cx, p, FeatureType::Container).map(Self::Style);
            }
            if name.eq_ignore_ascii_case("media") {
                let query = p
                    .try_parse(|v| {
                        v.parse_entirely(|i| {
                            QueryFeatureExpression::parse_in_parenthesis_block(
                                cx,
                                i,
                                FeatureType::Media,
                            )
                        })
                    })
                    .map(QueryCondition::Feature)
                    .or_else(|_| QueryCondition::parse(cx, p, FeatureType::Media))?;
                return Ok(Self::Media(query));
            }
            if name.eq_ignore_ascii_case("supports") {
                let mut supports = ParserContext::new(
                    cx.stylesheet_origin,
                    cx.url_data,
                    Some(CssRuleType::Style),
                    ParsingMode::DEFAULT,
                    cx.quirks_mode,
                    Cow::Borrowed(&cx.namespaces),
                    None,
                    None,
                    Default::default(),
                );
                return Ok(Self::Constant(
                    parse_condition_or_declaration(p)?.eval(&mut supports),
                ));
            }
            Err(ParseError::unexpected_token())
        });
        Ok(result.unwrap_or(Self::Unknown))
    }

    pub(crate) fn for_each_custom_property(&self, f: &mut impl FnMut(&Name)) {
        match self {
            Self::Style(query) => query.for_each_custom_property(f),
            Self::Not(c) => c.for_each_custom_property(f),
            Self::And(parts) | Self::Or(parts) => {
                for part in parts {
                    part.for_each_custom_property(f);
                }
            }
            _ => {}
        }
    }

    pub(crate) fn matches(&self, cx: &mut SubstitutionReplacementContext) -> KleeneValue {
        match self {
            Self::Constant(v) => (*v).into(),
            Self::Unknown => KleeneValue::Unknown,
            Self::Style(query) => query.matches_inline(cx),
            Self::Media(query) => query.matches(
                cx.computed_context,
                &mut CustomMediaEvaluator::none(),
                cx.attribute_tracker,
            ),
            Self::Not(child) => !child.matches(cx),
            Self::And(parts) => KleeneValue::any_false(parts.iter(), |c| c.matches(cx)),
            Self::Or(parts) => KleeneValue::any(parts.iter(), |c| c.matches(cx)),
        }
    }
}

impl Branch {
    pub(super) fn for_each_test_property(&self, visit: &mut impl FnMut(&Name)) {
        if let Test::Parsed(condition) = &self.test {
            condition.for_each_custom_property(visit);
        }
    }

    pub(crate) fn deferred(&self) -> Option<&ArbitraryDeclarationValue> {
        match &self.test {
            Test::Parsed(_) => None,
            Test::Deferred(value) => Some(value),
        }
    }

    pub(crate) fn resolve<'a, 's>(
        &'a self,
        source: &'s VariableValue,
        cx: &mut SubstitutionReplacementContext<'s, '_, '_, '_>,
    ) -> (Cow<'a, Condition>, bool)
    where
        'a: 's,
    {
        match &self.test {
            Test::Parsed(query) => (Cow::Borrowed(query), false),
            Test::Deferred(value) => {
                let Ok(s) = cx.substitute_declaration_value(value, source) else {
                    // Keep the boolean structure of a style() query even
                    // when a value inside one comparison could not resolve.
                    // That comparison is false, and a surrounding not still
                    // applies. A missing substitution in place of a whole
                    // condition remains unknown.
                    let parser = cx.parser_context(&source.url_data);
                    let raw = &source.css[value.start.get()..value.end.get()];
                    return (Cow::Owned(Condition::parse(raw, &parser)), true);
                };
                let parser = cx.parser_context(&source.url_data);
                (
                    Cow::Owned(Condition::parse(&s.css, &parser)),
                    s.attr_tainted,
                )
            }
        }
    }
}

impl IfFunction {
    pub(super) fn parse(
        input: &mut Parser,
        cx: &mut SubstitutionParserContext,
    ) -> Result<Self, ParseError> {
        let mut branches = Vec::new();
        loop {
            input.skip_whitespace();
            let start = input.position();
            let mut references = References::default();
            let (first_token_type, last_token_type) =
                parse_tokens::<true>(input, cx, &mut references)?;
            let end = input.position();
            let css = input.slice(start..end);
            input.expect_colon()?;
            if css.trim().is_empty() {
                return Err(ParseError::unexpected_token());
            }
            let test = if references.refs.is_empty() {
                Test::Parsed(Box::new(Condition::parse(css, cx.parser_context)))
            } else {
                let origin = cx.input_start.byte_index();
                Test::Deferred(ArbitraryDeclarationValue {
                    start: NonZeroUsize::new(start.byte_index() - origin)
                        .ok_or_else(ParseError::unexpected_token)?,
                    end: NonZeroUsize::new(end.byte_index() - origin)
                        .ok_or_else(ParseError::unexpected_token)?,
                    first_token_type,
                    last_token_type,
                    references,
                })
            };
            input.skip_whitespace();
            let value = ArbitraryDeclarationValue::parse_internal(input, cx, Delimiter::None)?;
            branches.push(Branch { test, value });
            if input.is_exhausted() {
                break;
            }
            input.expect_semicolon()?;
            if input.is_exhausted() {
                break;
            }
        }
        Ok(Self(branches.into_boxed_slice()))
    }

    pub(super) fn for_each_unparsed_value(&self, mut f: impl FnMut(&ArbitraryDeclarationValue)) {
        for branch in &self.0 {
            if let Some(test) = branch.deferred() {
                f(test);
            }
            f(&branch.value);
        }
    }

    pub(super) fn replace<'a>(
        &'a self,
        source: &'a VariableValue,
        cx: &mut SubstitutionReplacementContext<'a, '_, '_, '_>,
    ) -> Result<Substitution<'a>, ()> {
        let mut tainted = false;
        for branch in &self.0 {
            let (query, taint) = branch.resolve(source, cx);
            // A choice based on DOM data must not be able to select a URL,
            // even if it chose the fallback. Ignore tests after the match.
            tainted |= taint;
            query.for_each_custom_property(&mut |name| {
                if let Some(local) = cx.local_value(name, false) {
                    tainted |= local.tainted;
                    return;
                }
                let registration = cx.stylist.get_custom_property_registration(name);
                tainted |= cx
                    .substitution_functions
                    .get_var(registration, name)
                    .is_some_and(|v| v.attr_tainted);
            });
            if query.matches(cx) == KleeneValue::True {
                let mut result = cx.substitute_declaration_value(&branch.value, source)?;
                result.attr_tainted |= tainted;
                return Ok(result);
            }
        }
        Err(())
    }
}
