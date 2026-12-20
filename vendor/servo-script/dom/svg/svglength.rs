/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::cell::Cell;

use dom_struct::dom_struct;
use html5ever::LocalName;
use js::context::JSContext;
use script_bindings::reflector::{Reflector, reflect_dom_object};
use svgtypes::{Length, LengthUnit};

use crate::dom::bindings::codegen::Bindings::ElementBinding::ElementMethods;
use crate::dom::bindings::codegen::Bindings::SVGAnimatedLengthBinding::SVGAnimatedLengthMethods;
use crate::dom::bindings::codegen::Bindings::SVGLengthBinding::SVGLengthMethods;
use crate::dom::bindings::codegen::UnionTypes::TrustedHTMLOrTrustedScriptOrTrustedScriptURLOrString as TrustedTypeOrString;
use crate::dom::bindings::error::{Error, ErrorResult, Fallible};
use crate::dom::bindings::num::Finite;
use crate::dom::bindings::root::{Dom, DomRoot, MutNullableDom};
use crate::dom::bindings::str::DOMString;
use crate::dom::element::Element;
use crate::dom::node::NodeTraits;
use crate::dom::svg::svggeometryelement::{absolute_length, read_length, resolve_length};

#[dom_struct]
pub(crate) struct SVGAnimatedLength {
    reflector_: Reflector,
    owner: Dom<Element>,
    #[no_trace]
    name: LocalName,
    base: MutNullableDom<SVGLength>,
    animated: MutNullableDom<SVGLength>,
}

impl SVGAnimatedLength {
    pub(super) fn new(cx: &mut JSContext, owner: &Element, key: &str) -> DomRoot<Self> {
        reflect_dom_object(
            cx,
            Box::new(Self {
                reflector_: Reflector::new(),
                owner: Dom::from_ref(owner),
                name: LocalName::from(key),
                base: Default::default(),
                animated: Default::default(),
            }),
            &*owner.owner_window(),
        )
    }
}

impl SVGAnimatedLengthMethods<crate::DomTypeHolder> for SVGAnimatedLength {
    fn BaseVal(&self, cx: &mut JSContext) -> DomRoot<SVGLength> {
        self.base
            .or_init(|| SVGLength::new(cx, &self.owner, Some(self.name.clone()), false))
    }

    fn AnimVal(&self, cx: &mut JSContext) -> DomRoot<SVGLength> {
        self.animated
            .or_init(|| SVGLength::new(cx, &self.owner, Some(self.name.clone()), true))
    }
}

#[dom_struct]
pub(crate) struct SVGLength {
    reflector_: Reflector,
    owner: Option<Dom<Element>>,
    #[no_trace]
    name: LocalName,
    read_only: bool,
    #[no_trace]
    #[ignore_malloc_size_of = "Length contains only scalars"]
    detached: Cell<Length>,
}

// Array indices follow SVGLength's numeric WebIDL constants minus one.
const UNITS: [(LengthUnit, &str); 10] = [
    (LengthUnit::None, ""),
    (LengthUnit::Percent, "%"),
    (LengthUnit::Em, "em"),
    (LengthUnit::Ex, "ex"),
    (LengthUnit::Px, "px"),
    (LengthUnit::Cm, "cm"),
    (LengthUnit::Mm, "mm"),
    (LengthUnit::In, "in"),
    (LengthUnit::Pt, "pt"),
    (LengthUnit::Pc, "pc"),
];

fn to_unit(unit_type: u16) -> Fallible<LengthUnit> {
    UNITS
        .get(unit_type.wrapping_sub(1) as usize)
        .map(|&(unit, _)| unit)
        .ok_or(Error::NotSupported(None))
}

fn serialized(value: Length) -> DOMString {
    let suffix = UNITS
        .iter()
        .find(|(unit, _)| *unit == value.unit)
        .map(|(_, name)| *name)
        .unwrap_or("");
    DOMString::from(format!("{}{}", value.number as f32, suffix))
}

impl SVGLength {
    pub(super) fn new(
        cx: &mut JSContext,
        context: &Element,
        name: Option<LocalName>,
        read_only: bool,
    ) -> DomRoot<Self> {
        reflect_dom_object(
            cx,
            Box::new(Self {
                reflector_: Reflector::new(),
                owner: name.as_ref().map(|_| Dom::from_ref(context)),
                name: name.unwrap_or_else(|| LocalName::from("")),
                read_only,
                detached: Cell::new(Length::zero()),
            }),
            &*context.owner_window(),
        )
    }

    fn specified(&self) -> Length {
        let Some(owner) = self.owner.as_ref() else {
            return self.detached.get();
        };
        read_length(owner, &self.name)
            .flatten()
            .filter(|v| (v.number as f32).is_finite())
            .unwrap_or_else(|| {
                let percent = |number| Length::new(number, LengthUnit::Percent);
                match (&**owner.local_name(), &*self.name) {
                    ("svg", "width" | "height") | ("linearGradient", "x2") => percent(100.),
                    ("linearGradient", "x1" | "y1" | "y2") | ("radialGradient", "fr") => percent(0.),
                    ("radialGradient", "cx" | "cy" | "r" | "fx" | "fy") => percent(50.),
                    ("filter" | "mask", "x" | "y") => percent(-10.),
                    ("filter" | "mask", "width" | "height") => percent(120.),
                    // The filter primitive subregion defaults to the full filter region.
                    (tag, "x" | "y") if tag.starts_with("fe") => percent(0.),
                    (tag, "width" | "height") if tag.starts_with("fe") => percent(100.),
                    _ => Length::zero(),
                }
            })
    }

    fn resolve(&self, value: Length) -> Fallible<f64> {
        let number = match self.owner.as_ref() {
            Some(element) => resolve_length(element, &self.name, value),
            None => absolute_length(value),
        };
        number
            .filter(|n| (*n as f32).is_finite())
            .ok_or(Error::NotSupported(None))
    }

    fn writable(&self) -> ErrorResult {
        if self.read_only {
            Err(Error::NoModificationAllowed(None))
        } else {
            Ok(())
        }
    }

    fn store(&self, cx: &mut JSContext, value: Length) -> ErrorResult {
        self.writable()?;
        if !(value.number as f32).is_finite() {
            return Err(Error::NotSupported(None));
        }
        if let Some(owner) = self.owner.as_ref() {
            owner.SetAttributeNS(
                cx,
                None,
                DOMString::from(&*self.name),
                TrustedTypeOrString::String(serialized(value)),
            )
        } else {
            self.detached.set(value);
            Ok(())
        }
    }

    fn in_units(&self, cx: &mut JSContext, value: f64, unit: LengthUnit) -> ErrorResult {
        let scale = self.resolve(Length::new(1., unit))?;
        self.store(cx, Length::new(value / scale, unit))
    }
}

impl SVGLengthMethods<crate::DomTypeHolder> for SVGLength {
    fn UnitType(&self) -> u16 {
        let value = self.specified();
        UNITS
            .iter()
            .position(|(unit, _)| *unit == value.unit)
            .map_or(0, |i| i as u16 + 1)
    }

    fn GetValue(&self) -> Fallible<Finite<f32>> {
        Finite::new(self.resolve(self.specified())? as f32).ok_or(Error::NotSupported(None))
    }

    fn SetValue(&self, cx: &mut JSContext, value: Finite<f32>) -> ErrorResult {
        self.writable()?;
        self.in_units(cx, f64::from(*value), self.specified().unit)
    }

    fn ValueInSpecifiedUnits(&self) -> Finite<f32> {
        Finite::wrap(self.specified().number as f32)
    }

    fn SetValueInSpecifiedUnits(&self, cx: &mut JSContext, value: Finite<f32>) -> ErrorResult {
        self.store(cx, Length::new(f64::from(*value), self.specified().unit))
    }

    fn ValueAsString(&self) -> DOMString {
        serialized(self.specified())
    }

    fn SetValueAsString(&self, cx: &mut JSContext, value: DOMString) -> ErrorResult {
        self.writable()?;
        let length = value
            .str()
            .trim()
            .parse::<Length>()
            .map_err(|_| Error::Syntax(None))?;
        self.store(cx, length)
    }

    fn NewValueSpecifiedUnits(
        &self,
        cx: &mut JSContext,
        unit_type: u16,
        value: Finite<f32>,
    ) -> ErrorResult {
        self.writable()?;
        self.store(cx, Length::new(f64::from(*value), to_unit(unit_type)?))
    }

    fn ConvertToSpecifiedUnits(&self, cx: &mut JSContext, unit_type: u16) -> ErrorResult {
        self.writable()?;
        let unit = to_unit(unit_type)?;
        self.in_units(cx, self.resolve(self.specified())?, unit)
    }
}
