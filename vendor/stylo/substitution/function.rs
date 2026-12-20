/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! CSS custom functions. Parse argument offsets once and snapshot the effective
//! body on stylesheet flush, so calls never reacquire the stylesheet lock.
//! <https://drafts.csswg.org/css-mixins-1/#evaluating-custom-functions>

use super::{
    ArbitraryDeclarationValue, Substitution, SubstitutionParserContext,
    SubstitutionReplacementContext,
};
use crate::Atom;
use crate::computed_value_flags::ComputedValueFlags;
use crate::context::QuirksMode;
use crate::custom_properties::{ComputedSubstitutionFunctions, VariableValue, parse_name};
use crate::derives::*;
use crate::device::Device;
use crate::properties_and_values::rule::{Descriptors, SyntaxDescriptor};
use crate::properties_and_values::value::ComputedValue;
use crate::selector_map::PrecomputedHashMap;
use crate::shared_lock::SharedRwLockReadGuard;
use crate::stylesheets::container_rule::ContainerConditions;
use crate::stylesheets::{
    CssRule, CssRules, CustomMediaEvaluator, CustomMediaMap, FunctionRule, FunctionSignature,
    UrlExtraData,
};
use cssparser::{Delimiter, Parser};
use servo_arc::Arc;
use std::borrow::Cow;
use style_traits::{ParseError, StyleParseErrorKind};

/// A dashed-function reference, with argument positions relative to its
/// containing declaration. The function name includes both leading dashes.
#[derive(Clone, Debug, MallocSizeOf, PartialEq, ToShmem)]
pub struct FunctionCall {
    /// Tree-scoped function name.
    pub name: Atom,
    /// Argument tokens in source order.
    pub args: Vec<ArbitraryDeclarationValue>,
}

/// A run of declarations or a conditional that depends on the calling element.
/// Media and supports queries are resolved when building the cascade.
#[derive(Debug)]
enum Step {
    Declare(Option<Atom>, Arc<VariableValue>),
    Container(ContainerConditions, Vec<Step>),
}

/// Immutable definition, shared by all callers at this layer and tree scope.
#[derive(Debug)]
pub struct FunctionDefinition {
    signature: Arc<FunctionSignature>,
    steps: Vec<Step>,
}

impl FunctionDefinition {
    pub(crate) fn compile(
        function: &FunctionRule,
        device: &Device,
        quirks: QuirksMode,
        media: &CustomMediaMap,
        guard: &SharedRwLockReadGuard,
    ) -> Self {
        fn append(
            rules: &CssRules,
            device: &Device,
            quirks: QuirksMode,
            media: &CustomMediaMap,
            guard: &SharedRwLockReadGuard,
            out: &mut Vec<Step>,
        ) {
            for rule in &rules.0 {
                match rule {
                    CssRule::FunctionDeclarations(block) => {
                        out.extend(
                            block
                                .read_with(guard)
                                .values
                                .iter()
                                .map(|(key, value)| Step::Declare(key.clone(), value.clone())),
                        );
                    }
                    CssRule::Media(rule)
                        if rule.media_queries.read_with(guard).evaluate(
                            device,
                            quirks,
                            &mut CustomMediaEvaluator::new(media, guard),
                        ) =>
                    {
                        append(
                            rule.rules.read_with(guard),
                            device,
                            quirks,
                            media,
                            guard,
                            out,
                        )
                    }
                    CssRule::Supports(rule) if rule.enabled => {
                        append(
                            rule.rules.read_with(guard),
                            device,
                            quirks,
                            media,
                            guard,
                            out,
                        );
                    }
                    CssRule::Container(rule) => {
                        let mut nested = Vec::new();
                        append(
                            rule.rules.read_with(guard),
                            device,
                            quirks,
                            media,
                            guard,
                            &mut nested,
                        );
                        out.push(Step::Container(rule.conditions.clone(), nested));
                    }
                    _ => {}
                }
            }
        }

        let mut steps = Vec::new();
        append(
            function.rules.read_with(guard),
            device,
            quirks,
            media,
            guard,
            &mut steps,
        );
        Self {
            signature: function.signature.clone(),
            steps,
        }
    }
}

#[derive(Default)]
struct Bindings<'a> {
    locals: PrecomputedHashMap<Atom, &'a Arc<VariableValue>>,
    result: Option<&'a VariableValue>,
}

impl<'a> Bindings<'a> {
    fn apply(&mut self, steps: &'a [Step], cx: &SubstitutionReplacementContext) {
        for step in steps {
            match step {
                Step::Declare(Some(name), value) => {
                    self.locals.insert(name.clone(), value);
                }
                Step::Declare(None, value) => self.result = Some(value),
                Step::Container(conditions, nested) => {
                    let mut flags = ComputedValueFlags::empty();
                    if cx
                        .attribute_tracker
                        .context
                        .matches_function_container(conditions, cx.stylist, &mut flags)
                    {
                        self.apply(nested, cx);
                    }
                    cx.computed_context.builder.add_flags(flags);
                }
            }
        }
    }
}

struct Invocation {
    definition: Arc<FunctionDefinition>,
    scope: usize,
    cyclic: bool,
}

/// Budgets apply to the whole substitution, including sibling branches.
/// A cycle check alone cannot bound a doubling tree of distinct calls.
#[derive(Default)]
pub(super) struct CallStack {
    active: Vec<Invocation>,
    depth: u32,
    calls: u32,
    bytes: usize,
}

type Context<'a, 'b, 'c, 'd> = SubstitutionReplacementContext<'a, 'b, 'c, 'd>;

impl FunctionCall {
    pub(super) fn parse(
        name: Atom,
        input: &mut Parser,
        cx: &mut SubstitutionParserContext,
    ) -> Result<Self, ParseError> {
        let args = if input.is_exhausted() {
            Vec::new()
        } else {
            input.parse_comma_separated(|input| {
                // A top-level dashed identifier followed by a colon is reserved
                // for named arguments. Braces escape the entire argument.
                if input
                    .try_parse(|i| {
                        parse_name(i.expect_ident().map_err(|_| ())?)?;
                        i.expect_colon().map_err(|_| ())
                    })
                    .is_ok()
                {
                    return Err(ParseError::custom(StyleParseErrorKind::UnexpectedIdent));
                }
                let (arg, _) =
                    ArbitraryDeclarationValue::parse_free_form(input, cx, Delimiter::None, false)?;
                if arg.is_empty() {
                    return Err(ParseError::custom(StyleParseErrorKind::UnspecifiedError));
                }
                Ok(arg)
            })?
        };
        Ok(Self { name, args })
    }

    pub(super) fn replace<'a>(
        &'a self,
        source: &'a VariableValue,
        cx: &mut Context<'a, '_, '_, '_>,
    ) -> Result<Substitution<'a>, ()> {
        let stack = cx.calls.get_or_insert_with(Default::default);
        if stack.depth >= 32 || stack.calls >= 4096 || stack.bytes > 8 * 1024 * 1024 {
            return Err(());
        }
        stack.depth += 1;
        stack.calls += 1;
        let result = self.invoke(source, cx);
        let stack = cx.calls.as_mut().unwrap();
        stack.depth -= 1;
        if let Ok(value) = &result {
            stack.bytes = stack.bytes.saturating_add(value.css.len());
            if stack.bytes > 8 * 1024 * 1024 {
                return Err(());
            }
        }
        result
    }

    fn invoke<'a>(
        &'a self,
        source: &'a VariableValue,
        cx: &mut Context<'a, '_, '_, '_>,
    ) -> Result<Substitution<'a>, ()> {
        let skip = cx
            .calls
            .as_ref()
            .unwrap()
            .active
            .last()
            .map_or(0, |f| f.scope);
        let resolved = if skip == usize::MAX {
            None
        } else {
            cx.attribute_tracker.context.shadow_function(
                &self.name,
                cx.computed_context.scope,
                skip,
            )
        };
        let (definition, scope) = resolved
            .or_else(|| {
                cx.stylist
                    .document_function(&self.name)
                    .map(|f| (f, usize::MAX))
            })
            .ok_or(())?;
        let parameters = &definition.signature.parameters;
        if self.args.len() > parameters.len()
            || parameters[self.args.len()..]
                .iter()
                .any(|p| p.default_value.is_none())
        {
            return Err(());
        }

        // Arguments are evaluated by the caller. --f(--f(1)) is not recursive.
        let mut arguments = Vec::with_capacity(self.args.len());
        for (argument, parameter) in self.args.iter().zip(parameters) {
            let value = cx
                .substitute_declaration_value(argument, source)
                .ok()
                .and_then(|v| typed(v, &source.url_data, &parameter.syntax, cx).ok());
            arguments.push(value);
        }

        let stack = cx.calls.as_mut().unwrap();
        if let Some(start) = stack
            .active
            .iter()
            .position(|f| Arc::ptr_eq(&f.definition, &definition))
        {
            for entry in &mut stack.active[start..] {
                entry.cyclic = true;
            }
            return Err(());
        }
        stack.active.push(Invocation {
            definition: definition.clone(),
            scope,
            cyclic: false,
        });
        let result = definition.evaluate(arguments, cx);
        let entry = cx.calls.as_mut().unwrap().active.pop().unwrap();
        if entry.cyclic {
            return Err(());
        }
        let value = result?;
        Ok(Substitution::from_value(
            value.to_variable_value(),
            value.attr_tainted,
        ))
    }
}

fn typed(
    value: Substitution,
    url: &UrlExtraData,
    syntax: &SyntaxDescriptor,
    cx: &Context,
) -> Result<ComputedValue, ()> {
    if syntax.is_universal() {
        return value.into_value(
            url,
            Descriptors::unregistered(),
            cx.computed_context,
            cx.property_id,
        );
    }
    let registration = Descriptors {
        syntax: Some(syntax.clone()),
        ..Default::default()
    };
    value.into_value(url, &registration, cx.computed_context, cx.property_id)
}

fn substitute(
    value: &VariableValue,
    vars: &ComputedSubstitutionFunctions,
    cx: &mut Context,
) -> Result<Substitution<'static>, ()> {
    // The child scope borrows a fresh copy-on-write map for this invocation.
    // Restore the caller's budgets and cycle state even if substitution fails.
    let mut child = Context::new(
        cx.property_id,
        vars,
        cx.stylist,
        cx.computed_context,
        cx.attribute_tracker,
    );
    child.calls = cx.calls.take();
    child.parent_scope = Some(cx.substitution_functions);
    child.seen = std::mem::take(&mut cx.seen);
    let result = child.substitute_variable_value(value, None).map(|v| {
        Substitution::new(
            Cow::Owned(v.css.into_owned()),
            v.first_token_type,
            v.last_token_type,
            v.attr_tainted,
        )
    });
    cx.seen = child.seen;
    cx.calls = child.calls;
    result
}

fn set(
    vars: &mut ComputedSubstitutionFunctions,
    name: &Atom,
    value: Option<ComputedValue>,
    cx: &Context,
) {
    // Select the ordinary map by inheritance, but use the function's own
    // parameter type, independent of an element registration of the same name.
    let registration = cx.stylist.get_custom_property_registration(name);
    if let Some(value) = value {
        vars.insert_var(registration, name, value);
    } else {
        vars.remove_var(registration, name);
    }
}

fn local(
    value: Substitution,
    source: &VariableValue,
    name: &Atom,
    syntax: &SyntaxDescriptor,
    initial: Option<&ComputedValue>,
    cx: &Context,
) -> Option<ComputedValue> {
    let css = value.css.trim_ascii();
    if css.eq_ignore_ascii_case("initial") {
        return initial.cloned();
    }
    if css.eq_ignore_ascii_case("inherit") {
        let registration = cx.stylist.get_custom_property_registration(name);
        return cx
            .substitution_functions
            .get_var(registration, name)
            .cloned();
    }
    if ["unset", "revert", "revert-layer", "revert-rule"]
        .iter()
        .any(|k| css.eq_ignore_ascii_case(k))
    {
        return None;
    }
    typed(value, &source.url_data, syntax, cx).ok()
}

impl FunctionDefinition {
    fn evaluate(
        &self,
        mut arguments: Vec<Option<ComputedValue>>,
        cx: &mut Context,
    ) -> Result<ComputedValue, ()> {
        let mut vars = cx.substitution_functions.clone();
        let params = &self.signature.parameters;
        arguments.resize_with(params.len(), || None);
        // Even a not-yet-evaluated parameter shadows the element's value.
        for parameter in params {
            set(&mut vars, &parameter.name, None, cx);
        }
        for (parameter, argument) in params.iter().zip(&mut arguments) {
            if argument.is_none()
                && let Some(default) = &parameter.default_value
            {
                *argument = substitute(default, &vars, cx)
                    .ok()
                    .and_then(|v| local(v, default, &parameter.name, &parameter.syntax, None, cx));
            }
            set(&mut vars, &parameter.name, argument.clone(), cx);
        }

        let mut bindings = Bindings::default();
        bindings.apply(&self.steps, cx);
        let result = bindings.result.ok_or(())?;
        // First make every winning declaration visible. var() can now
        // resolve forward references as well as earlier declarations.
        for (name, value) in &bindings.locals {
            set(
                &mut vars,
                name,
                Some(ComputedValue::universal(Arc::clone(value))),
                cx,
            );
        }
        let universal = SyntaxDescriptor::universal();
        for (name, value) in &bindings.locals {
            let parameter = params.iter().position(|p| &p.name == name);
            let syntax = parameter.map_or(&universal, |i| &params[i].syntax);
            let initial = parameter.and_then(|i| arguments[i].as_ref());
            cx.seen.push(name.clone());
            let substituted = substitute(value, &vars, cx);
            cx.seen.pop();
            let value = substituted
                .ok()
                .and_then(|v| local(v, value, name, syntax, initial, cx));
            set(&mut vars, name, value, cx);
        }
        let value = substitute(result, &vars, cx)?;
        typed(value, &result.url_data, &self.signature.return_type, cx)
    }
}
