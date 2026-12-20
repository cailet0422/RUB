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
use crate::custom_properties::{VariableValue, parse_name};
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
                    if cx.attribute_tracker.context.matches_function_container(
                        conditions,
                        cx.stylist,
                        cx.computed_context
                            .builder
                            .is_pseudo_element()
                            .then_some(cx.computed_context.builder.inherited_style),
                        &mut flags,
                    ) {
                        self.apply(nested, cx);
                    }
                    cx.computed_context.builder.add_flags(flags);
                }
            }
        }
    }
}

/// An invalid value can still carry attr() taint into a fallback.
#[derive(Clone, Default)]
pub(crate) struct Resolved {
    pub value: Option<ComputedValue>,
    pub tainted: bool,
}

impl Resolved {
    fn typed(
        value: Substitution,
        url: &UrlExtraData,
        syntax: &SyntaxDescriptor,
        cx: &Context,
    ) -> Self {
        let tainted = value.attr_tainted;
        Self {
            value: typed(value, url, syntax, cx).ok(),
            tainted,
        }
    }

    pub(super) fn substitution<'a>(self) -> Option<Substitution<'a>> {
        let value = self.value?;
        Some(Substitution::from_value(
            value.to_variable_value(),
            self.tainted || value.attr_tainted,
        ))
    }
}

/// Formal parameters act as local registrations. A winning declaration
/// overrides the argument but can still retrieve it with 'initial'.
#[derive(Default)]
struct Slot {
    parameter: Option<usize>,
    initial: Option<Resolved>,
    pending: Option<Arc<VariableValue>>,
    cached: Option<Resolved>,
    evaluating: Option<usize>,
    cyclic: bool,
}

struct Invocation {
    definition: Arc<FunctionDefinition>,
    parent: Option<usize>,
    scope: usize,
    cyclic: bool,
    slots: PrecomputedHashMap<Atom, Slot>,
}

/// Budgets apply to the whole substitution, including sibling branches.
/// A cycle check alone cannot bound a doubling tree of distinct calls.
#[derive(Default)]
pub(super) struct CallStack {
    active: Vec<Invocation>,
    current: Option<usize>,
    resolving: Vec<(usize, Atom)>,
    attributes: Vec<(usize, Atom)>,
    depth: u32,
    calls: u32,
    bytes: usize,
}

impl CallStack {
    fn binding(&self, name: &Atom, parent: bool) -> Option<usize> {
        let mut index = self.current?;
        if parent {
            index = self.active[index].parent?;
        }
        loop {
            let scope = &self.active[index];
            if scope.slots.contains_key(name) {
                return Some(index);
            }
            index = scope.parent?;
        }
    }
}

type Context<'a, 'b, 'c, 'd> = SubstitutionReplacementContext<'a, 'b, 'c, 'd>;

#[derive(Default)]
pub(crate) struct FunctionInputs {
    pub flags: super::ReferenceFlags,
    pub external: smallvec::SmallVec<[Atom; 2]>,
}

impl FunctionInputs {
    fn collect(&mut self, value: &VariableValue, masked: &impl Fn(&Atom) -> bool) {
        use super::{SubstitutionArgument, SubstitutionFunction};
        self.flags |= value.references.flags;
        let mut add = |name: &Atom| {
            if !masked(name) {
                self.external.push(name.clone());
            }
        };
        for reference in &value.references.refs {
            match &reference.function {
                SubstitutionFunction::Var(var) => {
                    if let SubstitutionArgument::Parsed(name) = &var.name {
                        add(&name.0);
                    }
                }
                SubstitutionFunction::If(condition) => {
                    // Later tests are conditional and may not be visited.
                    if let Some(first) = condition.0.first() {
                        first.for_each_test_property(&mut add);
                    }
                }
                _ => {}
            }
        }
    }
}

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

    fn resolve(&self, cx: &Context) -> Option<(Arc<FunctionDefinition>, usize)> {
        let skip = cx
            .calls
            .as_deref()
            .and_then(|stack| stack.current.map(|i| stack.active[i].scope))
            .unwrap_or(0);
        if skip != usize::MAX
            && let Some(found) = cx.attribute_tracker.context.shadow_function(
                &self.name,
                cx.computed_context.scope,
                skip,
            )
        {
            return Some(found);
        }
        cx.stylist
            .document_function(&self.name)
            .map(|f| (f, usize::MAX))
    }

    /// Feed the cascade resolver the dependencies of the winning declarations.
    /// Formal parameters mask the caller during default evaluation. Locals only
    /// come into scope when the function body is executed.
    pub(crate) fn dependencies(&self, cx: &Context) -> FunctionInputs {
        let mut inputs = FunctionInputs::default();
        let Some((definition, _)) = self.resolve(cx) else {
            return inputs;
        };
        let parameters = &definition.signature.parameters;
        let formal = |key: &Atom| parameters.iter().any(|p| &p.name == key);
        for parameter in parameters.iter().skip(self.args.len()) {
            if let Some(value) = &parameter.default_value {
                inputs.collect(value, &formal);
            }
        }
        let mut bindings = Bindings::default();
        bindings.apply(&definition.steps, cx);
        let masked = |key: &Atom| bindings.locals.contains_key(key) || formal(key);
        for value in bindings.locals.values() {
            inputs.collect(value, &masked);
        }
        if let Some(result) = bindings.result {
            inputs.collect(result, &masked);
        }
        inputs
    }

    fn invoke<'a>(
        &'a self,
        source: &'a VariableValue,
        cx: &mut Context<'a, '_, '_, '_>,
    ) -> Result<Substitution<'a>, ()> {
        let (definition, scope) = self.resolve(cx).ok_or(())?;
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
                .map(|v| Resolved::typed(v, &source.url_data, &parameter.syntax, cx))
                .unwrap_or_default();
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
        let parent = stack.current.replace(stack.active.len());
        stack.active.push(Invocation {
            definition: definition.clone(),
            parent,
            slots: Default::default(),
            scope,
            cyclic: false,
        });
        let result = definition.evaluate(arguments, cx);
        let entry = cx.calls.as_mut().unwrap().active.pop().unwrap();
        cx.calls.as_mut().unwrap().current = entry.parent;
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

fn substitute(value: &VariableValue, cx: &mut Context) -> Result<Substitution<'static>, ()> {
    // The parser offsets are relative to a new source string. Reborrow the
    // immutable element environment and reuse the lexical stack and budgets.
    let mut child = Context::new(
        cx.property_id,
        cx.substitution_functions,
        cx.stylist,
        cx.computed_context,
        cx.attribute_tracker,
    );
    child.calls = cx.calls.take();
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

fn local(
    source: &VariableValue,
    name: &Atom,
    syntax: &SyntaxDescriptor,
    initial: Option<Resolved>,
    cx: &mut Context,
) -> Resolved {
    let Ok(value) = substitute(source, cx) else {
        return Resolved::default();
    };
    let css = value.css.trim_ascii();
    let mut resolved = if css.eq_ignore_ascii_case("initial") {
        initial.unwrap_or_default()
    } else if css.eq_ignore_ascii_case("inherit") {
        cx.enclosing_value(name)
    } else if ["unset", "revert", "revert-layer", "revert-rule"]
        .iter()
        .any(|k| css.eq_ignore_ascii_case(k))
    {
        Resolved::default()
    } else {
        return Resolved::typed(value, &source.url_data, syntax, cx);
    };
    resolved.tainted |= value.attr_tainted;
    resolved
}

impl Context<'_, '_, '_, '_> {
    pub(crate) fn in_function(&self) -> bool {
        self.calls.as_ref().is_some_and(|s| s.current.is_some())
    }

    /// Return None only when the name is not bound. A local that computed
    /// to guaranteed-invalid must still shadow every outer declaration.
    pub(crate) fn local_value(&mut self, name: &Atom, parent: bool) -> Option<Resolved> {
        let stack = self.calls.as_mut()?;
        let frame = stack.binding(name, parent)?;
        let slot = &stack.active[frame].slots[name];
        if let Some(start) = slot.evaluating {
            // Invalidate just the cycle. A caller outside the cycle may
            // still recover using the fallback of a var() reference.
            for (i, key) in &stack.resolving[start..] {
                stack.active[*i].slots.get_mut(key).unwrap().cyclic = true;
            }
            return Some(Resolved::default());
        }
        if let Some(value) = &slot.cached {
            return Some(value.clone());
        }
        let Some(pending) = slot.pending.clone() else {
            // Parameter value during default evaluation, or a parameter
            // with no overriding local.
            return Some(slot.initial.clone().unwrap_or_default());
        };
        if stack.resolving.len() >= 48 {
            return Some(Resolved::default());
        }
        let initial = slot.initial.clone();
        let definition = stack.active[frame].definition.clone();
        let universal = SyntaxDescriptor::universal();
        let syntax = slot
            .parameter
            .map_or(&universal, |i| &definition.signature.parameters[i].syntax);
        stack.active[frame].slots.get_mut(name).unwrap().evaluating = Some(stack.resolving.len());
        stack.resolving.push((frame, name.clone()));
        let previous = stack.current.replace(frame);
        let mut value = local(&pending, name, syntax, initial, self);
        let stack = self.calls.as_mut().unwrap();
        stack.current = previous;
        stack.resolving.pop();
        let slot = stack.active[frame].slots.get_mut(name).unwrap();
        slot.evaluating = None;
        if slot.cyclic {
            value.value = None;
        }
        slot.pending = None;
        slot.cached = Some(value.clone());
        Some(value)
    }

    pub(crate) fn local_registration(
        &self,
        name: &Atom,
    ) -> Option<(Descriptors, Option<ComputedValue>)> {
        let stack = self.calls.as_ref()?;
        let frame = &stack.active[stack.binding(name, false)?];
        let slot = &frame.slots[name];
        let syntax = slot
            .parameter
            .map(|i| frame.definition.signature.parameters[i].syntax.clone());
        let initial = slot.initial.as_ref().and_then(|arg| arg.value.clone());
        Some((
            Descriptors {
                syntax,
                ..Default::default()
            },
            initial,
        ))
    }

    pub(crate) fn enclosing_value(&mut self, name: &Atom) -> Resolved {
        if let Some(local) = self.local_value(name, true) {
            return local;
        }
        let registration = self.stylist.get_custom_property_registration(name);
        let map = if self.in_function() {
            &self.substitution_functions.custom_properties
        } else {
            self.computed_context.builder.inherited_custom_properties()
        };
        let value = map.get(registration, name).cloned();
        Resolved {
            tainted: value.as_ref().is_some_and(|v| v.attr_tainted),
            value,
        }
    }

    /// Typed attribute contents can reference local parameters. The
    /// element-wide attribute map is in the wrong scope for these calls.
    pub(super) fn local_attribute(
        &mut self,
        name: &Atom,
        text: &str,
        url: &UrlExtraData,
    ) -> Option<String> {
        let stack = self.calls.as_mut()?;
        let frame = stack.current?;
        if stack.attributes.len() >= 24
            || stack
                .attributes
                .iter()
                .any(|(i, key)| *i == frame && key == name)
        {
            return None;
        }
        let context = self.parser_context(url);
        let mut input = Parser::new(text);
        input.skip_whitespace();
        let value = VariableValue::parse(&context, &mut input).ok()?;
        input.expect_exhausted().ok()?;
        if !value.has_references() {
            return Some(value.css);
        }
        self.calls.as_mut()?.attributes.push((frame, name.clone()));
        let result = substitute(&value, self);
        self.calls.as_mut()?.attributes.pop();
        result.ok().map(|v| v.css.into_owned())
    }
}

impl FunctionDefinition {
    fn evaluate(&self, arguments: Vec<Resolved>, cx: &mut Context) -> Result<ComputedValue, ()> {
        let params = &self.signature.parameters;
        let stack = cx.calls.as_mut().unwrap();
        let frame = stack.current.unwrap();
        let slots = &mut stack.active[frame].slots;
        // Even a not-yet-evaluated parameter shadows the element's value.
        for (i, parameter) in params.iter().enumerate() {
            slots.insert(
                parameter.name.clone(),
                Slot {
                    parameter: Some(i),
                    ..Slot::default()
                },
            );
        }
        let mut passed = arguments.into_iter();
        for parameter in params {
            let mut argument = passed.next().unwrap_or_default();
            if argument.value.is_none()
                && let Some(default) = &parameter.default_value
            {
                let mut fallback = local(default, &parameter.name, &parameter.syntax, None, cx);
                fallback.tainted |= argument.tainted;
                argument = fallback;
            }
            cx.calls.as_mut().unwrap().active[frame]
                .slots
                .get_mut(&parameter.name)
                .unwrap()
                .initial = Some(argument);
        }

        let mut bindings = Bindings::default();
        bindings.apply(&self.steps, cx);
        let result = bindings.result.ok_or(())?;
        let slots = &mut cx.calls.as_mut().unwrap().active[frame].slots;
        for (name, value) in &bindings.locals {
            slots.entry(name.clone()).or_default().pending = Some(Arc::clone(value));
        }
        // A recursive function call poisons the whole invocation, even if
        // it originates in a local that is not mentioned in the result.
        for name in bindings.locals.keys() {
            cx.local_value(name, false);
        }
        let value = substitute(result, cx)?;
        typed(value, &result.url_data, &self.signature.return_type, cx)
    }
}
