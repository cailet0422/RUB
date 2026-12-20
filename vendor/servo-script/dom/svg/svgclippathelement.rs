/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::rc::Rc;

use dom_struct::dom_struct;
use html5ever::{LocalName, Prefix};
use js::rust::HandleObject;
use stylo_dom::ElementState;

use crate::dom::bindings::codegen::Bindings::SVGClipPathElementBinding::SVGClipPathElementMethods;
use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::root::{DomRoot, MutNullableDom};
use crate::dom::document::Document;
use crate::dom::node::Node;
use crate::dom::svg::svganimatedenumeration::{Enumeration, SVGAnimatedEnumeration};
use crate::dom::svg::svgelement::SVGElement;

#[dom_struct]
pub(crate) struct SVGClipPathElement {
    svgelement: SVGElement,
    clip_path_units: MutNullableDom<SVGAnimatedEnumeration>,
}

impl SVGClipPathElement {
    pub(crate) fn new(
        cx: &mut js::context::JSContext,
        local_name: LocalName,
        prefix: Option<Prefix>,
        document: &Document,
        proto: Option<HandleObject>,
    ) -> DomRoot<SVGClipPathElement> {
        Node::reflect_weak_referenceable_node_with_proto(
            cx,
            Rc::new(Self {
                svgelement: SVGElement::new_inherited_with_state(
                    ElementState::empty(),
                    local_name,
                    prefix,
                    document,
                ),
                clip_path_units: Default::default(),
            }),
            document,
            proto,
        )
    }
}

impl SVGClipPathElementMethods<crate::DomTypeHolder> for SVGClipPathElement {
    fn ClipPathUnits(&self, cx: &mut js::context::JSContext) -> DomRoot<SVGAnimatedEnumeration> {
        self.clip_path_units.or_init(|| {
            SVGAnimatedEnumeration::new(
                cx,
                self.upcast(),
                "clipPathUnits",
                Enumeration::UserSpaceUnits,
            )
        })
    }
}
