/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use dom_struct::dom_struct;
use html5ever::{local_name, ns};
use js::context::JSContext;
use script_bindings::reflector::{Reflector, reflect_dom_object};

use crate::dom::bindings::codegen::Bindings::ElementBinding::ElementMethods;
use crate::dom::bindings::codegen::Bindings::SVGAnimatedStringBinding::SVGAnimatedStringMethods;
use crate::dom::bindings::codegen::UnionTypes::TrustedHTMLOrTrustedScriptOrTrustedScriptURLOrString as TrustedTypeOrString;
use crate::dom::bindings::error::ErrorResult;
use crate::dom::bindings::root::{Dom, DomRoot};
use crate::dom::bindings::str::DOMString;
use crate::dom::element::Element;
use crate::dom::node::NodeTraits;

/// SVGURIReference's live href. Prefer the unqualified attribute even when
/// it is empty. Retain the legacy XLink namespace if only xlink:href exists.
#[dom_struct]
pub(crate) struct SVGAnimatedString {
    reflector_: Reflector,
    owner: Dom<Element>,
}

impl SVGAnimatedString {
    pub(crate) fn href(cx: &mut JSContext, owner: &Element) -> DomRoot<Self> {
        reflect_dom_object(
            cx,
            Box::new(Self {
                reflector_: Reflector::new(),
                owner: Dom::from_ref(owner),
            }),
            &*owner.owner_window(),
        )
    }
}

impl SVGAnimatedStringMethods<crate::DomTypeHolder> for SVGAnimatedString {
    fn BaseVal(&self) -> DOMString {
        self.owner
            .get_attribute_string_value_with_namespace(&ns!(), &local_name!("href"))
            .or_else(|| {
                self.owner
                    .get_attribute_string_value_with_namespace(&ns!(xlink), &local_name!("href"))
            })
            .unwrap_or_default()
            .into()
    }

    fn SetBaseVal(&self, cx: &mut JSContext, value: DOMString) -> ErrorResult {
        let (namespace, name) = if !self.owner.has_attribute(&local_name!("href"))
            && let Some(name) =
                self.owner
                    .with_attribute(&ns!(xlink), &local_name!("href"), |attr| {
                        DOMString::from(&**attr.name())
                    }) {
            (Some(DOMString::from(&*ns!(xlink))), name)
        } else {
            (None, DOMString::from("href"))
        };
        self.owner
            .SetAttributeNS(cx, namespace, name, TrustedTypeOrString::String(value))
    }

    fn AnimVal(&self) -> DOMString {
        self.BaseVal()
    }
}
