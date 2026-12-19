/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Dimension and unit conversions for the single-unit subset of Typed OM.
use super::cssnumericvalue::CSSNumericValue;
use crate::dom::bindings::codegen::Bindings::CSSNumericValueBinding::CSSNumericType;
use crate::dom::bindings::codegen::Bindings::CSSUnitValueBinding::CSSUnitValueMethods;
use crate::dom::bindings::error::{Error, Fallible};
use crate::dom::bindings::num::Finite;
use crate::dom::bindings::root::DomRoot;
use crate::dom::bindings::str::DOMString;
use crate::dom::globalscope::GlobalScope;
use cssparser::{Parser, Token};
use dom_struct::dom_struct;
use js::context::JSContext;
use js::rust::HandleObject;
use script_bindings::reflector::reflect_dom_object_with_proto;
use std::cell::Cell;

#[dom_struct]
pub(crate) struct CSSUnitValue {
    base: CSSNumericValue,
    value: Cell<Finite<f64>>,
    unit: String,
}

/// Canonical conversion group and scale. Font, viewport and container
/// relative units have no context-free scale, even though all are lengths.
pub(super) fn scale(unit: &str) -> Option<(&str, f64)> {
    Some(match unit {
        "px" => ("px", 1.0),
        "cm" => ("px", 96.0 / 2.54),
        "mm" => ("px", 96.0 / 25.4),
        "q" => ("px", 96.0 / 101.6),
        "in" => ("px", 96.0),
        "pt" => ("px", 96.0 / 72.0),
        "pc" => ("px", 16.0),
        "deg" => ("deg", 1.0),
        "grad" => ("deg", 0.9),
        "rad" => ("deg", 180.0 / std::f64::consts::PI),
        "turn" => ("deg", 360.0),
        "s" => ("s", 1.0),
        "ms" => ("s", 0.001),
        "hz" => ("hz", 1.0),
        "khz" => ("hz", 1000.0),
        "dpi" => ("dppx", 1.0 / 96.0),
        "dpcm" => ("dppx", 2.54 / 96.0),
        "dppx" => ("dppx", 1.0),
        "number" | "percent" | "fr" | "em" | "ex" | "ch" | "ic" | "cap" | "rem" | "rlh" | "lh"
        | "rex" | "rch" | "ric" | "rcap" | "vw" | "vh" | "vi" | "vb" | "vmin" | "vmax" | "svw"
        | "svh" | "svi" | "svb" | "svmin" | "svmax" | "lvw" | "lvh" | "lvi" | "lvb" | "lvmin"
        | "lvmax" | "dvw" | "dvh" | "dvi" | "dvb" | "dvmin" | "dvmax" | "cqw" | "cqh" | "cqi"
        | "cqb" | "cqmin" | "cqmax" => (unit, 1.0),
        _ => return None,
    })
}

impl CSSUnitValue {
    pub(super) fn unit_name(&self) -> &str {
        &self.unit
    }
    pub(super) fn number(&self) -> f64 {
        *self.value.get()
    }

    pub(crate) fn new(
        cx: &mut JSContext,
        global: &GlobalScope,
        proto: Option<HandleObject>,
        value: Finite<f64>,
        unit: String,
    ) -> DomRoot<Self> {
        reflect_dom_object_with_proto(
            cx,
            Box::new(Self {
                base: CSSNumericValue::new_inherited(),
                value: Cell::new(value),
                unit,
            }),
            global,
            proto,
        )
    }

    pub(crate) fn parse(text: &str) -> Option<(Finite<f64>, String)> {
        let mut input = Parser::new(text);
        input.skip_whitespace();
        let start = input.position();
        let (number, unit) = match input.next().ok()? {
            Token::Number { value, .. } => (*value, "number".to_owned()),
            Token::Percentage { unit_value, .. } => (*unit_value * 100.0, "percent".to_owned()),
            Token::Dimension { value, unit, .. } => {
                let unit = unit.to_ascii_lowercase();
                if matches!(unit.as_str(), "percent" | "number") {
                    return None;
                }
                (*value, unit)
            }
            _ => return None,
        };
        scale(&unit)?;
        // CSS parser tokens contain f32. Recover the source precision before
        // constructing the JS double, including percentages and exponent signs.
        let raw = input.slice_from(start);
        let suffix = match unit.as_str() {
            "number" => 0,
            "percent" => 1,
            _ => unit.len(),
        };
        let n = raw
            .get(..raw.len().saturating_sub(suffix))
            .and_then(|s| s.parse::<f64>().ok())
            .unwrap_or(number as f64);
        input.expect_exhausted().ok()?;
        Some((Finite::new(n)?, unit))
    }

    pub(crate) fn serialize(&self) -> String {
        let v = *self.value.get();
        let suffix = match self.unit.as_str() {
            "number" => "",
            "percent" => "%",
            "hz" => "Hz",
            "khz" => "kHz",
            "q" => "Q",
            u => u,
        };
        if v == 0.0 {
            return format!("0{suffix}");
        }
        if !(1e-6..1e21).contains(&v.abs()) {
            format!("{v:e}{suffix}")
        } else {
            format!("{v}{suffix}")
        }
    }

    pub(crate) fn converted(&self, unit: &str) -> Option<Finite<f64>> {
        let (base, from) = scale(&self.unit)?;
        let (target, to) = scale(unit)?;
        if target != base {
            return None;
        }
        Finite::new(*self.value.get() * (from / to))
    }

    pub(crate) fn numeric_type(&self) -> CSSNumericType {
        let mut ty = CSSNumericType::empty();
        match scale(&self.unit).map(|(group, _)| group) {
            Some("number") | None => (),
            Some("percent") => ty.percent = Some(1),
            Some("fr") => ty.flex = Some(1),
            Some("s") => ty.time = Some(1),
            Some("deg") => ty.angle = Some(1),
            Some("hz") => ty.frequency = Some(1),
            Some("dppx") => ty.resolution = Some(1),
            Some(_) => ty.length = Some(1),
        }
        ty
    }
    pub(crate) fn equals(&self, other: &Self) -> bool {
        self.unit == other.unit && self.value.get() == other.value.get()
    }
}

impl CSSUnitValueMethods<crate::DomTypeHolder> for CSSUnitValue {
    fn Constructor(
        cx: &mut JSContext,
        global: &GlobalScope,
        proto: Option<HandleObject>,
        value: Finite<f64>,
        unit: DOMString,
    ) -> Fallible<DomRoot<Self>> {
        let unit = unit.str().to_ascii_lowercase();
        if scale(&unit).is_none() {
            return Err(Error::Type(c"Unknown numeric unit".to_owned()));
        }
        Ok(Self::new(cx, global, proto, value, unit))
    }
    fn Value(&self) -> Finite<f64> {
        self.value.get()
    }
    fn SetValue(&self, value: Finite<f64>) {
        self.value.set(value)
    }
    fn Unit(&self) -> DOMString {
        DOMString::from(self.unit.as_str())
    }
}
