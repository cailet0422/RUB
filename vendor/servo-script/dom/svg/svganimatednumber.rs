/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use dom_struct::dom_struct;
use html5ever::{LocalName, ns};
use js::context::JSContext;
use script_bindings::reflector::{Reflector, reflect_dom_object};

use crate::dom::bindings::codegen::Bindings::ElementBinding::ElementMethods;
use crate::dom::bindings::codegen::Bindings::SVGAnimatedNumberBinding::SVGAnimatedNumberMethods;
use crate::dom::bindings::codegen::UnionTypes::TrustedHTMLOrTrustedScriptOrTrustedScriptURLOrString as TrustedTypeOrString;
use crate::dom::bindings::error::ErrorResult;
use crate::dom::bindings::num::Finite;
use crate::dom::bindings::root::{Dom, DomRoot};
use crate::dom::bindings::str::DOMString;
use crate::dom::element::Element;
use crate::dom::node::NodeTraits;

/// A number, a gradient stop offset, or a component of <number-optional-number>.
#[derive(Clone, Copy, JSTraceable, MallocSizeOf)]
pub(crate) enum NumberPart {
    Single,
    Offset,
    First,
    Second,
}

#[dom_struct]
pub(crate) struct SVGAnimatedNumber {
    reflector_: Reflector,
    owner: Dom<Element>,
    #[no_trace]
    name: LocalName,
    part: NumberPart,
    initial: Finite<f32>,
}

impl SVGAnimatedNumber {
    pub(crate) fn new(
        cx: &mut JSContext,
        owner: &Element,
        name: LocalName,
        part: NumberPart,
        initial: f32,
    ) -> DomRoot<Self> {
        reflect_dom_object(
            cx,
            Box::new(Self {
                reflector_: Reflector::new(),
                owner: Dom::from_ref(owner),
                name,
                part,
                initial: Finite::wrap(initial),
            }),
            &*owner.owner_window(),
        )
    }

    pub(crate) fn set_std_deviation(
        cx: &mut JSContext,
        owner: &Element,
        x: Finite<f32>,
        y: Finite<f32>,
    ) -> ErrorResult {
        owner.SetAttributeNS(
            cx,
            None,
            DOMString::from_static("stdDeviation"),
            TrustedTypeOrString::String(DOMString::from(format!("{} {}", *x, *y))),
        )
    }

    fn components(&self) -> (Finite<f32>, Finite<f32>) {
        self.owner
            .get_attribute_string_value_with_namespace(&ns!(), &self.name)
            .and_then(|value| parse_numbers(&value, self.part))
            .unwrap_or((self.initial, self.initial))
    }
}

fn parse_numbers(value: &str, part: NumberPart) -> Option<(Finite<f32>, Finite<f32>)> {
    let whitespace = [' ', '\t', '\n', '\r'];
    let value = value.trim_matches(whitespace);
    let parse = |token: &str| Finite::new(token.parse::<f32>().ok()?);
    if matches!(part, NumberPart::Offset)
        && let Some(percentage) = value.strip_suffix('%')
    {
        let number = Finite::new(*parse(percentage)? / 100.0)?;
        return Some((number, number));
    }
    if matches!(part, NumberPart::First | NumberPart::Second)
        && let Some(separator) = value.find([' ', '\t', '\n', '\r', ','])
    {
        let first = parse(&value[..separator])?;
        let rest = value[separator..].trim_start_matches(whitespace);
        let second = parse(
            rest.strip_prefix(',')
                .unwrap_or(rest)
                .trim_start_matches(whitespace),
        )?;
        return Some((first, second));
    }
    let number = parse(value)?;
    Some((number, number))
}

impl SVGAnimatedNumberMethods<crate::DomTypeHolder> for SVGAnimatedNumber {
    fn BaseVal(&self) -> Finite<f32> {
        let (first, second) = self.components();
        if matches!(self.part, NumberPart::Second) {
            second
        } else {
            first
        }
    }

    fn SetBaseVal(&self, cx: &mut JSContext, value: Finite<f32>) -> ErrorResult {
        // Preserve the other member even when the original attribute had a
        // single number that supplied both components.
        let serialized = match self.part {
            NumberPart::First => format!("{} {}", *value, *self.components().1),
            NumberPart::Second => format!("{} {}", *self.components().0, *value),
            _ => (*value).to_string(),
        };
        self.owner.SetAttributeNS(
            cx,
            None,
            DOMString::from(&*self.name),
            TrustedTypeOrString::String(DOMString::from(serialized)),
        )
    }

    fn AnimVal(&self) -> Finite<f32> {
        // Servo does not currently apply SMIL animation to these attributes.
        self.BaseVal()
    }
}
