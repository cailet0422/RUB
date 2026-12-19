/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Typed OM arithmetic. Keep double precision across unit conversions;
//! reading a computed declaration still reflects Stylo's original CSS float.
use cssparser::Parser;
use dom_struct::dom_struct;
use js::context::JSContext;
use std::collections::BTreeMap;
use style::parser::Parse;
use style::stylesheets::CssRuleType;
use style::typed_om::{ToTyped, numeric_declaration::NumericDeclaration};
use style_traits::ParsingMode;

use super::cssmathvalue::{CSSMathSum, CSSMathValue, incompatible, rectify};
use super::cssstylevalue::CSSStyleValue;
use super::cssunitvalue::{CSSUnitValue, scale};
use crate::css::css::{ANONYMOUS_CONTENT_URL_DATA, parser_context_for_anonymous_content};
use crate::dom::bindings::codegen::Bindings::CSSMathValueBinding::{
    CSSMathOperator as Op, CSSMathValueMethods,
};
use crate::dom::bindings::codegen::Bindings::CSSNumericValueBinding::{
    CSSNumericType, CSSNumericValueMethods,
};
use crate::dom::bindings::codegen::UnionTypes::DoubleOrCSSNumericValue as Numberish;
use crate::dom::bindings::error::{Error, Fallible};
use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::num::Finite;
use crate::dom::bindings::reflector::DomGlobal;
use crate::dom::bindings::root::DomRoot;
use crate::dom::bindings::str::DOMString;
use crate::dom::globalscope::GlobalScope;

#[dom_struct]
pub(crate) struct CSSNumericValue {
    base: CSSStyleValue,
}

// A sum of terms keyed by canonical unit powers. Keeping the nonzero
// powers allows compound units to cancel in a subsequent multiplication.
type Powers<'a> = BTreeMap<&'a str, i32>;
type Terms<'a> = BTreeMap<Powers<'a>, f64>;
fn number_key(unit: &str) -> Powers<'_> {
    if unit == "number" {
        BTreeMap::new()
    } else {
        BTreeMap::from([(unit, 1)])
    }
}
fn as_unit<'a>(key: &Powers<'a>) -> Option<&'a str> {
    match key.len() {
        0 => Some("number"),
        1 => key
            .first_key_value()
            .filter(|(_, power)| **power == 1)
            .map(|(u, _)| *u),
        _ => None,
    }
}

impl CSSNumericValue {
    pub(crate) fn new_inherited() -> Self {
        Self {
            base: CSSStyleValue::new_inherited(String::new()),
        }
    }

    fn terms<'a>(&'a self, budget: &mut usize) -> Option<Terms<'a>> {
        if let Some(v) = self.downcast::<CSSUnitValue>() {
            let (unit, ratio) = scale(v.unit_name())?;
            return Some(BTreeMap::from([(number_key(unit), v.number() * ratio)]));
        }
        let math = self.downcast::<CSSMathValue>()?;
        let mut args = math.values().iter();
        let mut out = args.next()?.terms(budget)?;
        match math.Operator() {
            Op::Negate => {
                for v in out.values_mut() {
                    *v = -*v;
                }
            }
            Op::Invert => {
                if out.len() != 1 {
                    return None;
                }
                let (key, value) = out.pop_first()?;
                if value == 0.0 {
                    return None;
                }
                out.insert(key.into_iter().map(|(u, n)| (u, -n)).collect(), 1.0 / value);
            }
            Op::Sum => {
                for arg in args {
                    let next = arg.terms(budget)?;
                    *budget = budget.checked_sub(next.len())?;
                    for (key, value) in next {
                        *out.entry(key).or_default() += value;
                    }
                }
            }
            Op::Product => {
                for arg in args {
                    let next = arg.terms(budget)?;
                    // Bound products of sums before any expansion.
                    *budget = budget.checked_sub(out.len().checked_mul(next.len())?)?;
                    let mut product = Terms::new();
                    for (key, a) in out {
                        for (other, b) in &next {
                            let mut powers = key.clone();
                            for (u, n) in other {
                                *powers.entry(u).or_default() += n;
                            }
                            powers.retain(|_, n| *n != 0);
                            *product.entry(powers).or_default() += a * b;
                            if product.len() > 1024 {
                                return None;
                            }
                        }
                    }
                    out = product;
                }
            }
            op @ (Op::Min | Op::Max | Op::Clamp) => {
                if out.len() != 1 {
                    return None;
                }
                let (key, first) = out.pop_first()?;
                let mut value = first;
                for (i, arg) in args.enumerate() {
                    let next = arg.terms(budget)?;
                    if next.len() != 1 {
                        return None;
                    }
                    let v = *next.get(&key)?;
                    value = match op {
                        Op::Max => value.max(v),
                        Op::Min => value.min(v),
                        _ => {
                            if i == 0 {
                                v
                            } else {
                                first.max(value.min(v))
                            }
                        }
                    };
                }
                out.insert(key, value);
            }
        }
        out.values().all(|v| v.is_finite()).then_some(out)
    }

    pub(super) fn convert(&self, unit: &str) -> Option<Finite<f64>> {
        if let Some(v) = self.downcast::<CSSUnitValue>() {
            return v.converted(unit);
        }
        let mut budget = 65536;
        let sum = self.terms(&mut budget)?;
        if sum.len() != 1 {
            return None;
        }
        let (group, factor) = scale(unit)?;
        Finite::new(*sum.get(&number_key(group))? / factor)
    }

    fn combine(
        &self,
        cx: &mut JSContext,
        op: Op,
        inverse: bool,
        values: Vec<Numberish>,
    ) -> Fallible<DomRoot<Self>> {
        if values.len() > 8192 {
            return Err(incompatible());
        }
        let global = self.global();
        let mut args = Vec::new();
        if let Some(m) = self
            .downcast::<CSSMathValue>()
            .filter(|m| m.Operator() == op)
        {
            args.extend(m.values().iter().map(|v| DomRoot::from_ref(&**v)));
        } else {
            args.push(DomRoot::from_ref(self));
        }
        for value in values {
            let mut v = rectify(cx, &global, value);
            if inverse {
                let sign = if op == Op::Sum {
                    Op::Negate
                } else {
                    Op::Invert
                };
                if let Some(unit) = v
                    .downcast::<CSSUnitValue>()
                    .filter(|u| op == Op::Sum || u.unit_name() == "number")
                {
                    let n = unit.number();
                    let n = if op == Op::Sum {
                        -n
                    } else {
                        if n == 0.0 {
                            return Err(Error::Range(c"Division by zero".to_owned()));
                        }
                        1.0 / n
                    };
                    v = DomRoot::upcast(CSSUnitValue::new(
                        cx,
                        &global,
                        None,
                        Finite::new(n).ok_or_else(incompatible)?,
                        unit.unit_name().to_owned(),
                    ));
                } else if let Some(m) = v
                    .downcast::<CSSMathValue>()
                    .filter(|m| m.Operator() == sign)
                {
                    v = DomRoot::from_ref(&*m.values()[0]);
                } else {
                    v = CSSMathValue::create(cx, &global, sign, vec![v])?;
                }
            }
            args.push(v);
        }
        if let Some((n, unit)) = simplify(op, &args) {
            return Ok(DomRoot::upcast(CSSUnitValue::new(
                cx, &global, None, n, unit,
            )));
        }
        CSSMathValue::create(cx, &global, op, args)
    }
}

// Method calls simplify like units, unlike explicit CSSMath* constructors,
// whose operand lists stay observable through .values.
fn simplify(op: Op, args: &[DomRoot<CSSNumericValue>]) -> Option<(Finite<f64>, String)> {
    let first = args.first()?.downcast::<CSSUnitValue>()?;
    let mut result = first.number();
    let mut unit = first.unit_name();
    for arg in &args[1..] {
        let value = arg.downcast::<CSSUnitValue>()?;
        let n = value.number();
        if op == Op::Product {
            if unit == "number" {
                unit = value.unit_name();
            } else if value.unit_name() != "number" {
                return None;
            }
            result *= n;
        } else {
            if value.unit_name() != unit {
                return None;
            }
            result = match op {
                Op::Sum => result + n,
                Op::Min => result.min(n),
                Op::Max => result.max(n),
                _ => return None,
            };
        }
    }
    Some((Finite::new(result)?, unit.to_owned()))
}

impl CSSNumericValueMethods<crate::DomTypeHolder> for CSSNumericValue {
    fn Parse(cx: &mut JSContext, global: &GlobalScope, text: DOMString) -> Fallible<DomRoot<Self>> {
        let text = text.str();
        if let Some((n, unit)) = CSSUnitValue::parse(&text) {
            return Ok(DomRoot::upcast(CSSUnitValue::new(
                cx, global, None, n, unit,
            )));
        }
        let context = parser_context_for_anonymous_content(
            CssRuleType::Style,
            ParsingMode::DEFAULT,
            &ANONYMOUS_CONTENT_URL_DATA,
        );
        let mut parser = Parser::new(&text);
        parser
            .parse_entirely(|p| NumericDeclaration::parse(&context, p))
            .ok()
            .and_then(|value| value.to_numeric_value())
            .and_then(|value| Self::from_typed(cx, global, &value, 0))
            .ok_or_else(|| Error::Syntax(Some("Expected a numeric CSS value".into())))
    }

    fn To(&self, cx: &mut JSContext, unit: DOMString) -> Fallible<DomRoot<CSSUnitValue>> {
        let unit = unit.str().to_ascii_lowercase();
        let value = self.convert(&unit).ok_or_else(incompatible)?;
        Ok(CSSUnitValue::new(cx, &self.global(), None, value, unit))
    }

    fn ToSum(&self, cx: &mut JSContext, units: Vec<DOMString>) -> Fallible<DomRoot<CSSMathSum>> {
        let mut units: Vec<_> = units.iter().map(|u| u.str().to_ascii_lowercase()).collect();
        if units.len() > 8192 {
            return Err(incompatible());
        }
        if units.iter().any(|u| scale(u).is_none()) {
            return Err(Error::Syntax(Some("Unknown CSS unit".into())));
        }
        let global = self.global();
        let mut budget = 65536;
        let mut sum = self.terms(&mut budget).ok_or_else(incompatible)?;
        if units.is_empty() {
            for key in sum.keys() {
                units.push(as_unit(key).ok_or_else(incompatible)?.to_owned());
            }
            units.sort_unstable();
        }
        let mut args = Vec::new();
        for unit in &units {
            let (group, factor) = scale(unit).ok_or_else(incompatible)?;
            let n = sum.remove(&number_key(group)).unwrap_or(0.0) / factor;
            let n = Finite::new(n).ok_or_else(incompatible)?;
            args.push(DomRoot::upcast(CSSUnitValue::new(
                cx,
                &global,
                None,
                n,
                unit.clone(),
            )));
        }
        if !sum.is_empty() {
            return Err(incompatible());
        }
        CSSMathSum::create(cx, &global, None, &args)
    }
    fn Add(&self, cx: &mut JSContext, v: Vec<Numberish>) -> Fallible<DomRoot<Self>> {
        self.combine(cx, Op::Sum, false, v)
    }
    fn Sub(&self, cx: &mut JSContext, v: Vec<Numberish>) -> Fallible<DomRoot<Self>> {
        self.combine(cx, Op::Sum, true, v)
    }
    fn Mul(&self, cx: &mut JSContext, v: Vec<Numberish>) -> Fallible<DomRoot<Self>> {
        self.combine(cx, Op::Product, false, v)
    }
    fn Div(&self, cx: &mut JSContext, v: Vec<Numberish>) -> Fallible<DomRoot<Self>> {
        self.combine(cx, Op::Product, true, v)
    }
    fn Min(&self, cx: &mut JSContext, v: Vec<Numberish>) -> Fallible<DomRoot<Self>> {
        self.combine(cx, Op::Min, false, v)
    }
    fn Max(&self, cx: &mut JSContext, v: Vec<Numberish>) -> Fallible<DomRoot<Self>> {
        self.combine(cx, Op::Max, false, v)
    }
    fn Equals(&self, values: Vec<Numberish>) -> bool {
        values.into_iter().all(|other| match other {
            Numberish::Double(n) => self
                .downcast::<CSSUnitValue>()
                .is_some_and(|u| u.converted("number") == Some(n)),
            Numberish::CSSNumericValue(v) => self.same_value(&v),
        })
    }
    fn Type(&self) -> CSSNumericType {
        if let Some(m) = self.downcast::<CSSMathValue>() {
            return m.numeric_type();
        }
        self.downcast::<CSSUnitValue>()
            .map_or_else(CSSNumericType::empty, CSSUnitValue::numeric_type)
    }
}
