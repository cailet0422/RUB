/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::rc::Rc;

use dom_struct::dom_struct;
use html5ever::{LocalName, Prefix};
use js::rust::HandleObject;
use stylo_dom::ElementState;

use crate::dom::bindings::codegen::Bindings::SVGFilterElementBinding::SVGFilterElementMethods;
use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::root::{DomRoot, MutNullableDom};
use crate::dom::document::Document;
use crate::dom::node::Node;
use crate::dom::svg::SVGAnimatedLength;
use crate::dom::svg::svganimatedenumeration::{Enumeration, SVGAnimatedEnumeration};
use crate::dom::svg::svganimatedstring::SVGAnimatedString;
use crate::dom::svg::svgelement::SVGElement;

#[dom_struct]
pub(crate) struct SVGFilterElement {
    svgelement: SVGElement,
    filter_units: MutNullableDom<SVGAnimatedEnumeration>,
    primitive_units: MutNullableDom<SVGAnimatedEnumeration>,
    x: MutNullableDom<SVGAnimatedLength>,
    y: MutNullableDom<SVGAnimatedLength>,
    width: MutNullableDom<SVGAnimatedLength>,
    height: MutNullableDom<SVGAnimatedLength>,
    href: MutNullableDom<SVGAnimatedString>,
}

impl SVGFilterElement {
    pub(crate) fn new(
        cx: &mut js::context::JSContext,
        local_name: LocalName,
        prefix: Option<Prefix>,
        document: &Document,
        proto: Option<HandleObject>,
    ) -> DomRoot<SVGFilterElement> {
        Node::reflect_weak_referenceable_node_with_proto(
            cx,
            Rc::new(Self {
                svgelement: SVGElement::new_inherited_with_state(
                    ElementState::empty(),
                    local_name,
                    prefix,
                    document,
                ),
                filter_units: Default::default(),
                primitive_units: Default::default(),
                x: Default::default(),
                y: Default::default(),
                width: Default::default(),
                height: Default::default(),
                href: Default::default(),
            }),
            document,
            proto,
        )
    }
}

impl SVGFilterElementMethods<crate::DomTypeHolder> for SVGFilterElement {
    fn FilterUnits(&self, cx: &mut js::context::JSContext) -> DomRoot<SVGAnimatedEnumeration> {
        self.filter_units.or_init(|| {
            SVGAnimatedEnumeration::new(
                cx,
                self.upcast(),
                "filterUnits",
                Enumeration::BoundingBoxUnits,
            )
        })
    }

    fn PrimitiveUnits(&self, cx: &mut js::context::JSContext) -> DomRoot<SVGAnimatedEnumeration> {
        self.primitive_units.or_init(|| {
            SVGAnimatedEnumeration::new(
                cx,
                self.upcast(),
                "primitiveUnits",
                Enumeration::UserSpaceUnits,
            )
        })
    }

    fn X(&self, cx: &mut js::context::JSContext) -> DomRoot<SVGAnimatedLength> {
        self.x
            .or_init(|| SVGAnimatedLength::new(cx, self.upcast(), "x"))
    }

    fn Y(&self, cx: &mut js::context::JSContext) -> DomRoot<SVGAnimatedLength> {
        self.y
            .or_init(|| SVGAnimatedLength::new(cx, self.upcast(), "y"))
    }

    fn Width(&self, cx: &mut js::context::JSContext) -> DomRoot<SVGAnimatedLength> {
        self.width
            .or_init(|| SVGAnimatedLength::new(cx, self.upcast(), "width"))
    }

    fn Height(&self, cx: &mut js::context::JSContext) -> DomRoot<SVGAnimatedLength> {
        self.height
            .or_init(|| SVGAnimatedLength::new(cx, self.upcast(), "height"))
    }

    fn Href(&self, cx: &mut js::context::JSContext) -> DomRoot<SVGAnimatedString> {
        self.href
            .or_init(|| SVGAnimatedString::href(cx, self.upcast()))
    }
}
