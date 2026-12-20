/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::rc::Rc;

use dom_struct::dom_struct;
use html5ever::{LocalName, Prefix};
use js::rust::HandleObject;
use stylo_dom::ElementState;

use crate::dom::bindings::codegen::Bindings::SVGPatternElementBinding::SVGPatternElementMethods;
use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::root::{DomRoot, MutNullableDom};
use crate::dom::document::Document;
use crate::dom::node::Node;
use crate::dom::node::virtualmethods::VirtualMethods;
use crate::dom::svg::SVGAnimatedLength;
use crate::dom::svg::svganimatedenumeration::{Enumeration, SVGAnimatedEnumeration};
use crate::dom::svg::svganimatedstring::SVGAnimatedString;
use crate::dom::svg::svgelement::SVGElement;

#[dom_struct]
pub(crate) struct SVGPatternElement {
    svgelement: SVGElement,
    href: MutNullableDom<SVGAnimatedString>,
    length_x: MutNullableDom<SVGAnimatedLength>,
    length_y: MutNullableDom<SVGAnimatedLength>,
    length_width: MutNullableDom<SVGAnimatedLength>,
    length_height: MutNullableDom<SVGAnimatedLength>,
    pattern_units: MutNullableDom<SVGAnimatedEnumeration>,
    pattern_content_units: MutNullableDom<SVGAnimatedEnumeration>,
}

impl SVGPatternElement {
    fn new_inherited(
        local_name: LocalName,
        prefix: Option<Prefix>,
        document: &Document,
    ) -> SVGPatternElement {
        SVGPatternElement {
            length_x: Default::default(),
            length_y: Default::default(),
            length_width: Default::default(),
            length_height: Default::default(),
            pattern_units: Default::default(),
            pattern_content_units: Default::default(),
            href: Default::default(),
            svgelement: SVGElement::new_inherited_with_state(
                ElementState::empty(),
                local_name,
                prefix,
                document,
            ),
        }
    }

    pub(crate) fn new(
        cx: &mut js::context::JSContext,
        local_name: LocalName,
        prefix: Option<Prefix>,
        document: &Document,
        proto: Option<HandleObject>,
    ) -> DomRoot<SVGPatternElement> {
        Node::reflect_weak_referenceable_node_with_proto(
            cx,
            Rc::new(SVGPatternElement::new_inherited(
                local_name, prefix, document,
            )),
            document,
            proto,
        )
    }
}

impl VirtualMethods for SVGPatternElement {
    fn super_type(&self) -> Option<&dyn VirtualMethods> {
        Some(self.upcast::<SVGElement>() as &dyn VirtualMethods)
    }
}

impl SVGPatternElementMethods<crate::DomTypeHolder> for SVGPatternElement {
    fn Href(&self, cx: &mut js::context::JSContext) -> DomRoot<SVGAnimatedString> {
        self.href
            .or_init(|| SVGAnimatedString::href(cx, self.upcast()))
    }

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

    fn PatternUnits(&self, cx: &mut js::context::JSContext) -> DomRoot<SVGAnimatedEnumeration> {
        self.pattern_units
            .or_init(|| SVGAnimatedEnumeration::new(cx, self.upcast(), "patternUnits", Enumeration::BoundingBoxUnits))
    }

    fn PatternContentUnits(&self, cx: &mut js::context::JSContext) -> DomRoot<SVGAnimatedEnumeration> {
        self.pattern_content_units
            .or_init(|| SVGAnimatedEnumeration::new(cx, self.upcast(), "patternContentUnits", Enumeration::UserSpaceUnits))
    }
}
