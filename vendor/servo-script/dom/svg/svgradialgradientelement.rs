/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::rc::Rc;

use dom_struct::dom_struct;
use html5ever::{LocalName, Prefix};
use js::rust::HandleObject;

use crate::dom::bindings::codegen::Bindings::SVGRadialGradientElementBinding::SVGRadialGradientElementMethods;
use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::root::{DomRoot, MutNullableDom};
use crate::dom::document::Document;
use crate::dom::node::Node;
use crate::dom::node::virtualmethods::VirtualMethods;
use crate::dom::svg::SVGAnimatedLength;
use crate::dom::svg::svggradientelement::SVGGradientElement;

#[dom_struct]
pub(crate) struct SVGRadialGradientElement {
    svggradientelement: SVGGradientElement,
    length_cx: MutNullableDom<SVGAnimatedLength>,
    length_cy: MutNullableDom<SVGAnimatedLength>,
    length_r: MutNullableDom<SVGAnimatedLength>,
    length_fx: MutNullableDom<SVGAnimatedLength>,
    length_fy: MutNullableDom<SVGAnimatedLength>,
    length_fr: MutNullableDom<SVGAnimatedLength>,
}

impl SVGRadialGradientElement {
    fn new_inherited(
        local_name: LocalName,
        prefix: Option<Prefix>,
        document: &Document,
    ) -> SVGRadialGradientElement {
        SVGRadialGradientElement {
            length_cx: Default::default(),
            length_cy: Default::default(),
            length_r: Default::default(),
            length_fx: Default::default(),
            length_fy: Default::default(),
            length_fr: Default::default(),
            svggradientelement: SVGGradientElement::new_inherited(local_name, prefix, document),
        }
    }

    pub(crate) fn new(
        cx: &mut js::context::JSContext,
        local_name: LocalName,
        prefix: Option<Prefix>,
        document: &Document,
        proto: Option<HandleObject>,
    ) -> DomRoot<SVGRadialGradientElement> {
        Node::reflect_weak_referenceable_node_with_proto(
            cx,
            Rc::new(SVGRadialGradientElement::new_inherited(
                local_name, prefix, document,
            )),
            document,
            proto,
        )
    }
}

impl VirtualMethods for SVGRadialGradientElement {
    fn super_type(&self) -> Option<&dyn VirtualMethods> {
        Some(self.upcast::<SVGGradientElement>() as &dyn VirtualMethods)
    }
}

impl SVGRadialGradientElementMethods<crate::DomTypeHolder> for SVGRadialGradientElement {
    fn Cx(&self, cx: &mut js::context::JSContext) -> DomRoot<SVGAnimatedLength> {
        self.length_cx
            .or_init(|| SVGAnimatedLength::new(cx, self.upcast(), "cx"))
    }

    fn Cy(&self, cx: &mut js::context::JSContext) -> DomRoot<SVGAnimatedLength> {
        self.length_cy
            .or_init(|| SVGAnimatedLength::new(cx, self.upcast(), "cy"))
    }

    fn R(&self, cx: &mut js::context::JSContext) -> DomRoot<SVGAnimatedLength> {
        self.length_r
            .or_init(|| SVGAnimatedLength::new(cx, self.upcast(), "r"))
    }

    fn Fx(&self, cx: &mut js::context::JSContext) -> DomRoot<SVGAnimatedLength> {
        self.length_fx
            .or_init(|| SVGAnimatedLength::new(cx, self.upcast(), "fx"))
    }

    fn Fy(&self, cx: &mut js::context::JSContext) -> DomRoot<SVGAnimatedLength> {
        self.length_fy
            .or_init(|| SVGAnimatedLength::new(cx, self.upcast(), "fy"))
    }

    fn Fr(&self, cx: &mut js::context::JSContext) -> DomRoot<SVGAnimatedLength> {
        self.length_fr
            .or_init(|| SVGAnimatedLength::new(cx, self.upcast(), "fr"))
    }
}
