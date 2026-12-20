/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use dom_struct::dom_struct;
use html5ever::{LocalName, Prefix};
use stylo_dom::ElementState;

use crate::dom::bindings::codegen::Bindings::SVGGradientElementBinding::SVGGradientElementMethods;
use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::root::{DomRoot, MutNullableDom};
use crate::dom::document::Document;
use crate::dom::node::virtualmethods::VirtualMethods;
use crate::dom::svg::svganimatedenumeration::{Enumeration, SVGAnimatedEnumeration};
use crate::dom::svg::svganimatedstring::SVGAnimatedString;
use crate::dom::svg::svgelement::SVGElement;

#[dom_struct]
pub(crate) struct SVGGradientElement {
    svgelement: SVGElement,
    href: MutNullableDom<SVGAnimatedString>,
    gradient_units: MutNullableDom<SVGAnimatedEnumeration>,
    spread_method: MutNullableDom<SVGAnimatedEnumeration>,
}

impl SVGGradientElement {
    pub(crate) fn new_inherited(
        tag_name: LocalName,
        prefix: Option<Prefix>,
        document: &Document,
    ) -> SVGGradientElement {
        SVGGradientElement::new_inherited_with_state(
            ElementState::empty(),
            tag_name,
            prefix,
            document,
        )
    }

    pub(crate) fn new_inherited_with_state(
        state: ElementState,
        tag_name: LocalName,
        prefix: Option<Prefix>,
        document: &Document,
    ) -> SVGGradientElement {
        SVGGradientElement {
            gradient_units: Default::default(),
            spread_method: Default::default(),
            href: Default::default(),
            svgelement: SVGElement::new_inherited_with_state(state, tag_name, prefix, document),
        }
    }
}

impl VirtualMethods for SVGGradientElement {
    fn super_type(&self) -> Option<&dyn VirtualMethods> {
        Some(self.upcast::<SVGElement>() as &dyn VirtualMethods)
    }
}

impl SVGGradientElementMethods<crate::DomTypeHolder> for SVGGradientElement {
    fn Href(&self, cx: &mut js::context::JSContext) -> DomRoot<SVGAnimatedString> {
        self.href
            .or_init(|| SVGAnimatedString::href(cx, self.upcast()))
    }

    fn GradientUnits(&self, cx: &mut js::context::JSContext) -> DomRoot<SVGAnimatedEnumeration> {
        self.gradient_units
            .or_init(|| SVGAnimatedEnumeration::new(cx, self.upcast(), "gradientUnits", Enumeration::BoundingBoxUnits))
    }

    fn SpreadMethod(&self, cx: &mut js::context::JSContext) -> DomRoot<SVGAnimatedEnumeration> {
        self.spread_method
            .or_init(|| SVGAnimatedEnumeration::new(cx, self.upcast(), "spreadMethod", Enumeration::SpreadMethod))
    }
}
