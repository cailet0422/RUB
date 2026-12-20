/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::rc::Rc;

use crate::dom::svg::SVGAnimatedLength;
use dom_struct::dom_struct;
use html5ever::{LocalName, Prefix};
use js::rust::HandleObject;

use crate::dom::bindings::codegen::Bindings::SVGTextPathElementBinding::SVGTextPathElementMethods;
use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::root::{DomRoot, MutNullableDom};
use crate::dom::document::Document;
use crate::dom::node::Node;
use crate::dom::node::virtualmethods::VirtualMethods;
use crate::dom::svg::svganimatedenumeration::{Enumeration, SVGAnimatedEnumeration};
use crate::dom::svg::svganimatedstring::SVGAnimatedString;
use crate::dom::svg::svgtextcontentelement::SVGTextContentElement;

#[dom_struct]
pub(crate) struct SVGTextPathElement {
    svgtextcontentelement: SVGTextContentElement,
    start_offset: MutNullableDom<SVGAnimatedLength>,
    method: MutNullableDom<SVGAnimatedEnumeration>,
    spacing: MutNullableDom<SVGAnimatedEnumeration>,
    href: MutNullableDom<SVGAnimatedString>,
}

impl SVGTextPathElement {
    fn new_inherited(
        local_name: LocalName,
        prefix: Option<Prefix>,
        document: &Document,
    ) -> SVGTextPathElement {
        SVGTextPathElement {
            start_offset: Default::default(),
            method: Default::default(),
            spacing: Default::default(),
            href: Default::default(),
            svgtextcontentelement: SVGTextContentElement::new_inherited(
                local_name, prefix, document,
            ),
        }
    }

    pub(crate) fn new(
        cx: &mut js::context::JSContext,
        local_name: LocalName,
        prefix: Option<Prefix>,
        document: &Document,
        proto: Option<HandleObject>,
    ) -> DomRoot<SVGTextPathElement> {
        Node::reflect_weak_referenceable_node_with_proto(
            cx,
            Rc::new(SVGTextPathElement::new_inherited(
                local_name, prefix, document,
            )),
            document,
            proto,
        )
    }
}

impl VirtualMethods for SVGTextPathElement {
    fn super_type(&self) -> Option<&dyn VirtualMethods> {
        Some(self.upcast::<SVGTextContentElement>() as &dyn VirtualMethods)
    }
}

impl SVGTextPathElementMethods<crate::DomTypeHolder> for SVGTextPathElement {
    fn StartOffset(&self, cx: &mut js::context::JSContext) -> DomRoot<SVGAnimatedLength> {
        self.start_offset
            .or_init(|| SVGAnimatedLength::new(cx, self.upcast(), "startOffset"))
    }

    fn Method(&self, cx: &mut js::context::JSContext) -> DomRoot<SVGAnimatedEnumeration> {
        self.method.or_init(|| {
            SVGAnimatedEnumeration::new(cx, self.upcast(), "method", Enumeration::PathMethod)
        })
    }

    fn Spacing(&self, cx: &mut js::context::JSContext) -> DomRoot<SVGAnimatedEnumeration> {
        self.spacing.or_init(|| {
            SVGAnimatedEnumeration::new(cx, self.upcast(), "spacing", Enumeration::PathSpacing)
        })
    }

    fn Href(&self, cx: &mut js::context::JSContext) -> DomRoot<SVGAnimatedString> {
        self.href
            .or_init(|| SVGAnimatedString::href(cx, self.upcast()))
    }
}
