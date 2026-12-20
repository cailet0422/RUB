/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::rc::Rc;

use dom_struct::dom_struct;
use html5ever::{LocalName, Prefix};
use js::rust::HandleObject;

use crate::dom::bindings::codegen::Bindings::SVGLinearGradientElementBinding::SVGLinearGradientElementMethods;
use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::root::{DomRoot, MutNullableDom};
use crate::dom::document::Document;
use crate::dom::node::Node;
use crate::dom::node::virtualmethods::VirtualMethods;
use crate::dom::svg::SVGAnimatedLength;
use crate::dom::svg::svggradientelement::SVGGradientElement;

#[dom_struct]
pub(crate) struct SVGLinearGradientElement {
    svggradientelement: SVGGradientElement,
    length_x1: MutNullableDom<SVGAnimatedLength>,
    length_y1: MutNullableDom<SVGAnimatedLength>,
    length_x2: MutNullableDom<SVGAnimatedLength>,
    length_y2: MutNullableDom<SVGAnimatedLength>,
}

impl SVGLinearGradientElement {
    fn new_inherited(
        local_name: LocalName,
        prefix: Option<Prefix>,
        document: &Document,
    ) -> SVGLinearGradientElement {
        SVGLinearGradientElement {
            length_x1: Default::default(),
            length_y1: Default::default(),
            length_x2: Default::default(),
            length_y2: Default::default(),
            svggradientelement: SVGGradientElement::new_inherited(local_name, prefix, document),
        }
    }

    pub(crate) fn new(
        cx: &mut js::context::JSContext,
        local_name: LocalName,
        prefix: Option<Prefix>,
        document: &Document,
        proto: Option<HandleObject>,
    ) -> DomRoot<SVGLinearGradientElement> {
        Node::reflect_weak_referenceable_node_with_proto(
            cx,
            Rc::new(SVGLinearGradientElement::new_inherited(
                local_name, prefix, document,
            )),
            document,
            proto,
        )
    }
}

impl VirtualMethods for SVGLinearGradientElement {
    fn super_type(&self) -> Option<&dyn VirtualMethods> {
        Some(self.upcast::<SVGGradientElement>() as &dyn VirtualMethods)
    }
}

impl SVGLinearGradientElementMethods<crate::DomTypeHolder> for SVGLinearGradientElement {
    fn X1(&self, cx: &mut js::context::JSContext) -> DomRoot<SVGAnimatedLength> {
        self.length_x1
            .or_init(|| SVGAnimatedLength::new(cx, self.upcast(), "x1"))
    }

    fn Y1(&self, cx: &mut js::context::JSContext) -> DomRoot<SVGAnimatedLength> {
        self.length_y1
            .or_init(|| SVGAnimatedLength::new(cx, self.upcast(), "y1"))
    }

    fn X2(&self, cx: &mut js::context::JSContext) -> DomRoot<SVGAnimatedLength> {
        self.length_x2
            .or_init(|| SVGAnimatedLength::new(cx, self.upcast(), "x2"))
    }

    fn Y2(&self, cx: &mut js::context::JSContext) -> DomRoot<SVGAnimatedLength> {
        self.length_y2
            .or_init(|| SVGAnimatedLength::new(cx, self.upcast(), "y2"))
    }
}
