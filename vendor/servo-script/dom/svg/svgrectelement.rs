/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::rc::Rc;

use crate::dom::bindings::codegen::Bindings::SVGRectElementBinding::SVGRectElementMethods;
use crate::dom::svg::SVGAnimatedLength;
use dom_struct::dom_struct;
use html5ever::{LocalName, Prefix};
use js::rust::HandleObject;

use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::root::{DomRoot, MutNullableDom};
use crate::dom::document::Document;
use crate::dom::node::Node;
use crate::dom::node::virtualmethods::VirtualMethods;
use crate::dom::svg::svggeometryelement::SVGGeometryElement;

#[dom_struct]
pub(crate) struct SVGRectElement {
    svggeometryelement: SVGGeometryElement,
    length_x: MutNullableDom<SVGAnimatedLength>,
    length_y: MutNullableDom<SVGAnimatedLength>,
    length_width: MutNullableDom<SVGAnimatedLength>,
    length_height: MutNullableDom<SVGAnimatedLength>,
    length_rx: MutNullableDom<SVGAnimatedLength>,
    length_ry: MutNullableDom<SVGAnimatedLength>,
}

impl SVGRectElement {
    fn new_inherited(
        local_name: LocalName,
        prefix: Option<Prefix>,
        document: &Document,
    ) -> SVGRectElement {
        SVGRectElement {
            length_x: Default::default(),
            length_y: Default::default(),
            length_width: Default::default(),
            length_height: Default::default(),
            length_rx: Default::default(),
            length_ry: Default::default(),
            svggeometryelement: SVGGeometryElement::new_inherited(local_name, prefix, document),
        }
    }

    pub(crate) fn new(
        cx: &mut js::context::JSContext,
        local_name: LocalName,
        prefix: Option<Prefix>,
        document: &Document,
        proto: Option<HandleObject>,
    ) -> DomRoot<SVGRectElement> {
        Node::reflect_weak_referenceable_node_with_proto(
            cx,
            Rc::new(SVGRectElement::new_inherited(local_name, prefix, document)),
            document,
            proto,
        )
    }
}

impl VirtualMethods for SVGRectElement {
    fn super_type(&self) -> Option<&dyn VirtualMethods> {
        Some(self.upcast::<SVGGeometryElement>() as &dyn VirtualMethods)
    }
}

impl SVGRectElementMethods<crate::DomTypeHolder> for SVGRectElement {
    fn X(&self, cx: &mut js::context::JSContext) -> DomRoot<SVGAnimatedLength> {
        self.length_x
            .or_init(|| SVGAnimatedLength::new(cx, self.upcast(), "x"))
    }

    fn Y(&self, cx: &mut js::context::JSContext) -> DomRoot<SVGAnimatedLength> {
        self.length_y
            .or_init(|| SVGAnimatedLength::new(cx, self.upcast(), "y"))
    }

    fn Width(&self, cx: &mut js::context::JSContext) -> DomRoot<SVGAnimatedLength> {
        self.length_width
            .or_init(|| SVGAnimatedLength::new(cx, self.upcast(), "width"))
    }

    fn Height(&self, cx: &mut js::context::JSContext) -> DomRoot<SVGAnimatedLength> {
        self.length_height
            .or_init(|| SVGAnimatedLength::new(cx, self.upcast(), "height"))
    }

    fn Rx(&self, cx: &mut js::context::JSContext) -> DomRoot<SVGAnimatedLength> {
        self.length_rx
            .or_init(|| SVGAnimatedLength::new(cx, self.upcast(), "rx"))
    }

    fn Ry(&self, cx: &mut js::context::JSContext) -> DomRoot<SVGAnimatedLength> {
        self.length_ry
            .or_init(|| SVGAnimatedLength::new(cx, self.upcast(), "ry"))
    }
}
