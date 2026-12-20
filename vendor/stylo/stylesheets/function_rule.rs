/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Author-defined CSS functions.
//! <https://drafts.csswg.org/css-mixins-1/#function-rule>

use crate::Atom;
use crate::custom_properties::{VariableValue, parse_name};
use crate::derives::*;
use crate::parser::ParserContext;
use crate::properties_and_values::rule::SyntaxDescriptor;
use crate::properties_and_values::value::{AllowComputationallyDependent, SpecifiedValue};
use crate::selector_map::PrecomputedHashSet;
use crate::shared_lock::{
    DeepCloneWithLock, Locked, SharedRwLock, SharedRwLockReadGuard, ToCssWithGuard,
};
use crate::stylesheets::CssRules;
use crate::values::{DashedIdent, serialize_atom_name};
use cssparser::{
    AtRuleParser, CowRcStr, DeclarationParser, Parser, ParserState, QualifiedRuleParser,
    RuleBodyItemParser, RuleBodyParser, SourceLocation,
};
use servo_arc::Arc;
use std::fmt::{self, Write};
use style_traits::{CssStringWriter, CssWriter, ParseError, StyleParseErrorKind, ToCss};

fn invalid() -> ParseError {
    ParseError::custom(StyleParseErrorKind::UnspecifiedError)
}

fn parse_type(input: &mut Parser) -> Result<SyntaxDescriptor, ParseError> {
    if input
        .try_parse(|i| i.expect_function_matching("type"))
        .is_ok()
    {
        return input.parse_nested_block(|i| {
            let ty = SyntaxDescriptor::from_css_parser(i)?;
            if ty.specified_string().is_some() {
                return Err(invalid());
            }
            Ok(ty)
        });
    }
    SyntaxDescriptor::single_component(input)
}

fn write_type(ty: &SyntaxDescriptor, dest: &mut CssStringWriter) -> fmt::Result {
    if ty.components.len() == 1 {
        return ty.to_css(&mut CssWriter::new(dest));
    }
    dest.write_str("type(")?;
    ty.to_css(&mut CssWriter::new(dest))?;
    dest.write_char(')')
}

/// One parameter of an author-defined function.
#[derive(Debug, ToShmem)]
pub struct FunctionParameter {
    /// Like a var() reference, this excludes the two leading dashes.
    pub name: Atom,
    /// Type the supplied (or default) value must compute to.
    pub syntax: SyntaxDescriptor,
    /// Default in the definition's URL and variable context.
    pub default_value: Option<Arc<VariableValue>>,
    // Braces are not part of the value, but preserve argument boundaries on serialization.
    braced_default: bool,
}

impl FunctionParameter {
    fn parse(context: &ParserContext, input: &mut Parser) -> Result<Self, ParseError> {
        let name = Atom::from(parse_name(input.expect_ident()?).map_err(|_| invalid())?);
        let syntax = input.try_parse(parse_type).unwrap_or_default();
        let mut braced_default = false;
        let default_value = if input.try_parse(|i| i.expect_colon()).is_ok() {
            input.skip_whitespace();
            let value = if input.try_parse(|i| i.expect_curly_bracket_block()).is_ok() {
                braced_default = true;
                input.parse_nested_block(|i| {
                    i.skip_whitespace();
                    VariableValue::parse(context, i)
                })?
            } else {
                VariableValue::parse(context, input)?
            };
            // Unresolved substitutions are checked at computed-value time.
            if !syntax.is_universal() && !value.has_references() {
                SpecifiedValue::parse(
                    &mut Parser::new(value.css_text()),
                    &syntax,
                    &value.url_data,
                    AllowComputationallyDependent::Yes,
                    Default::default(),
                    None,
                )?;
            }
            Some(Arc::new(value))
        } else {
            None
        };
        Ok(Self {
            name,
            syntax,
            default_value,
            braced_default,
        })
    }
}

/// Immutable signature shared by stylesheet and cascade data.
#[derive(Debug, ToShmem)]
pub struct FunctionSignature {
    /// Function names retain their leading dashes.
    pub name: DashedIdent,
    /// Formal parameters in source order.
    pub parameters: Vec<FunctionParameter>,
    /// Return type, universal if omitted.
    pub return_type: SyntaxDescriptor,
}

impl FunctionSignature {
    /// Parse the prelude through, but excluding, the opening brace.
    pub fn parse(context: &ParserContext, input: &mut Parser) -> Result<Self, ParseError> {
        let name = DashedIdent::from_ident(input.expect_function()?)?;
        if name.0.len() <= 2 {
            return Err(invalid());
        }
        let parameters = input.parse_nested_block(|i| {
            if i.is_exhausted() {
                return Ok(Vec::new());
            }
            let mut names = PrecomputedHashSet::default();
            i.parse_comma_separated(|i| {
                let parameter = FunctionParameter::parse(context, i)?;
                if !names.insert(parameter.name.clone()) {
                    return Err(invalid());
                }
                Ok(parameter)
            })
        })?;
        let return_type = if input
            .try_parse(|i| i.expect_ident_matching("returns"))
            .is_ok()
        {
            parse_type(input)?
        } else {
            SyntaxDescriptor::universal()
        };
        Ok(Self {
            name,
            parameters,
            return_type,
        })
    }
}

/// A CSS function. The body is a rule list so conditional rules and CSSOM
/// edits retain their position relative to each run of descriptors.
#[derive(Debug, ToShmem)]
pub struct FunctionRule {
    /// Named parameters and types.
    pub signature: Arc<FunctionSignature>,
    /// Function declarations and conditional groups.
    pub rules: Arc<Locked<CssRules>>,
    /// Position of the at-keyword.
    pub source_location: SourceLocation,
}

impl DeepCloneWithLock for FunctionRule {
    fn deep_clone_with_lock(&self, lock: &SharedRwLock, guard: &SharedRwLockReadGuard) -> Self {
        Self {
            signature: self.signature.clone(),
            rules: Arc::new(
                lock.wrap(
                    self.rules
                        .read_with(guard)
                        .deep_clone_with_lock(lock, guard),
                ),
            ),
            source_location: self.source_location,
        }
    }
}

impl ToCssWithGuard for FunctionRule {
    fn to_css(&self, guard: &SharedRwLockReadGuard, dest: &mut CssStringWriter) -> fmt::Result {
        dest.write_str("@function ")?;
        self.signature.name.to_css(&mut CssWriter::new(dest))?;
        dest.write_char('(')?;
        for (index, parameter) in self.signature.parameters.iter().enumerate() {
            if index != 0 {
                dest.write_str(", ")?;
            }
            dest.write_str("--")?;
            serialize_atom_name(&parameter.name, dest)?;
            if !parameter.syntax.is_universal() {
                dest.write_char(' ')?;
                write_type(&parameter.syntax, dest)?;
            }
            if let Some(default) = &parameter.default_value {
                dest.write_str(": ")?;
                let css = default.css_text();
                if parameter.braced_default {
                    dest.write_char('{')?;
                    dest.write_str(css)?;
                    dest.write_char('}')?;
                } else {
                    dest.write_str(css)?;
                }
            }
        }
        dest.write_char(')')?;
        if !self.signature.return_type.is_universal() {
            dest.write_str(" returns ")?;
            write_type(&self.signature.return_type, dest)?;
        }
        dest.write_str(" { ")?;
        for rule in &self.rules.read_with(guard).0 {
            let start = dest.len();
            rule.to_css(guard, dest)?;
            if dest.len() != start {
                dest.write_char(' ')?;
            }
        }
        dest.write_char('}')
    }
}

/// A run of descriptors in a function body. Unlike style declarations,
/// descriptors have no importance, longhand aliases or CSS-wide expansion.
#[derive(Clone, Debug, ToShmem)]
pub struct FunctionDeclarations {
    /// Locals (undashed) or result (None), in declaration order.
    pub values: Vec<(Option<Atom>, Arc<VariableValue>)>,
    /// Position of the first declaration.
    pub source_location: SourceLocation,
}

impl FunctionDeclarations {
    /// Start an empty run of declarations.
    pub fn new(source_location: SourceLocation) -> Self {
        Self {
            values: Vec::new(),
            source_location,
        }
    }

    /// Validate a descriptor name and value, consuming all tokens.
    pub fn parse_descriptor(
        context: &ParserContext,
        name: &str,
        input: &mut Parser,
    ) -> Result<(Option<Atom>, Arc<VariableValue>), ParseError> {
        let name = if name.eq_ignore_ascii_case("result") {
            None
        } else {
            Some(Atom::from(parse_name(name).map_err(|_| invalid())?))
        };
        input.skip_whitespace();
        let value = VariableValue::parse(context, input)?;
        input.expect_exhausted()?;
        Ok((name, Arc::new(value)))
    }

    /// Keep the last declaration for each name, with a single backwards pass.
    pub fn finish(&mut self) {
        if self.values.len() < 2 {
            return;
        }
        let mut seen = PrecomputedHashSet::default();
        let mut saw_result = false;
        self.values.reverse();
        self.values.retain(|(name, _)| match name {
            Some(name) => seen.insert(name.clone()),
            None => !std::mem::replace(&mut saw_result, true),
        });
        self.values.reverse();
    }

    /// Parse CSSFunctionDescriptors.cssText, recovering at declaration boundaries.
    pub fn parse(context: &ParserContext, input: &mut Parser) -> Self {
        let mut declarations = Self::new(input.current_source_location());
        let mut parser = DescriptorParser(context);
        declarations
            .values
            .extend(RuleBodyParser::new(input, &mut parser).filter_map(Result::ok));
        declarations.finish();
        declarations
    }

    /// CSSOM serialization of a descriptor block.
    pub fn serialize(&self, dest: &mut CssStringWriter) -> fmt::Result {
        for (index, (name, value)) in self.values.iter().enumerate() {
            if index != 0 {
                dest.write_char(' ')?;
            }
            if let Some(local) = name {
                dest.write_str("--")?;
                serialize_atom_name(local, dest)?;
            } else {
                dest.write_str("result")?;
            }
            dest.write_str(": ")?;
            dest.write_str(value.css_text())?;
            dest.write_char(';')?;
        }
        Ok(())
    }
}

impl ToCssWithGuard for FunctionDeclarations {
    fn to_css(&self, _: &SharedRwLockReadGuard, dest: &mut CssStringWriter) -> fmt::Result {
        self.serialize(dest)
    }
}

type Declaration = (Option<Atom>, Arc<VariableValue>);
struct DescriptorParser<'a>(&'a ParserContext<'a>);

impl<'i> DeclarationParser<'i> for DescriptorParser<'_> {
    type Declaration = Declaration;
    type Error = StyleParseErrorKind;

    fn parse_value(
        &mut self,
        name: CowRcStr<'i>,
        input: &mut Parser<'i>,
        _: &ParserState,
    ) -> Result<Self::Declaration, ParseError> {
        FunctionDeclarations::parse_descriptor(self.0, &name, input)
    }
}

impl<'i> AtRuleParser<'i> for DescriptorParser<'_> {
    type Prelude = ();
    type AtRule = Declaration;
    type Error = StyleParseErrorKind;
}

impl<'i> QualifiedRuleParser<'i> for DescriptorParser<'_> {
    type Prelude = ();
    type QualifiedRule = Declaration;
    type Error = StyleParseErrorKind;
}

impl<'i> RuleBodyItemParser<'i, Declaration, StyleParseErrorKind> for DescriptorParser<'_> {
    fn parse_declarations(&self) -> bool {
        true
    }

    fn parse_qualified(&self) -> bool {
        false
    }
}
