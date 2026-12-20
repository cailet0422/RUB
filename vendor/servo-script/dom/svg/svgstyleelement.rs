/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::cell::Cell;
use std::rc::Rc;

use dom_struct::dom_struct;
use html5ever::{LocalName, Prefix};
use js::context::{JSContext, NoGC};
use js::rust::HandleObject;
use net_traits::ReferrerPolicy;
use style::shared_lock::ToCssWithGuard;
use style::stylesheets::{CssRule, StylesheetInDocument};

use crate::css::stylesheet_loader::StylesheetOwner;
use crate::dom::bindings::codegen::Bindings::SVGStyleElementBinding::SVGStyleElementMethods;
use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::root::DomRoot;
use crate::dom::bindings::str::DOMString;
use crate::dom::css::cssstylesheet::CSSStyleSheet;
use crate::dom::css::inlinestyle::InlineStyle;
use crate::dom::css::stylesheet::StyleSheet as DOMStyleSheet;
use crate::dom::document::Document;
use crate::dom::element::attributes::storage::AttrRef;
use crate::dom::element::{AttributeMutation, ElementCreator};
use crate::dom::node::virtualmethods::VirtualMethods;
use crate::dom::node::{BindContext, ChildrenMutation, Node, NodeTraits, UnbindContext};
use crate::dom::svg::svgelement::SVGElement;

#[dom_struct]
pub(crate) struct SVGStyleElement {
    svgelement: SVGElement,
    style: InlineStyle,
    edited: Cell<bool>,
}

impl SVGStyleElement {
    fn new_inherited(
        local_name: LocalName,
        prefix: Option<Prefix>,
        document: &Document,
        creator: ElementCreator,
    ) -> SVGStyleElement {
        SVGStyleElement {
            svgelement: SVGElement::new_inherited_with_state(
                stylo_dom::ElementState::empty(),
                local_name,
                prefix,
                document,
            ),
            style: InlineStyle::new(creator),
            edited: Cell::new(false),
        }
    }

    pub(crate) fn new(
        cx: &mut JSContext,
        local_name: LocalName,
        prefix: Option<Prefix>,
        document: &Document,
        proto: Option<HandleObject>,
        creator: ElementCreator,
    ) -> DomRoot<SVGStyleElement> {
        Node::reflect_weak_referenceable_node_with_proto(
            cx,
            Rc::new(SVGStyleElement::new_inherited(
                local_name, prefix, document, creator,
            )),
            document,
            proto,
        )
    }

    pub(crate) fn will_modify_stylesheet(&self, no_gc: &NoGC) {
        self.style.will_modify_stylesheet(self.upcast(), no_gc);
        self.edited.set(true);
    }

    pub(crate) fn invalidate_image(&self, no_gc: &NoGC) {
        self.svgelement.invalidate_ancestor_svg(no_gc);
    }

    /// Only the private SVG image snapshot needs a replacement for the
    /// DOM text. Return an empty string for inactive sheets, and leave
    /// active markup untouched until the sheet is edited through CSSOM.
    pub(crate) fn image_style_text(&self) -> Option<String> {
        let Some(sheet) = self.style.get_stylesheet() else {
            return Some(String::new());
        };
        let guard = sheet.shared_lock.read();
        if sheet.disabled()
            || !sheet.is_effective_for_device(
                self.owner_window().layout().device(),
                &Default::default(),
                &guard,
            )
        {
            return Some(String::new());
        }
        if !self.edited.get() {
            return None;
        }
        // Never traverse imports or expose these rules through DOM
        // serialization. The image parser has no external URL loader.
        let mut text = String::new();
        for rule in sheet
            .contents(&guard)
            .rules
            .read_with(&guard)
            .0
            .iter()
            .take(1024)
        {
            if !matches!(rule, CssRule::Style(_)) {
                continue;
            }
            let start = text.len();
            if rule.to_css(&guard, &mut text).is_err() || text.len() > 256 * 1024 {
                text.truncate(start);
                break;
            }
            text.push('\n');
        }
        Some(text)
    }

    pub(crate) fn get_cssom_stylesheet(
        &self,
        cx: &mut JSContext,
    ) -> Option<DomRoot<CSSStyleSheet>> {
        self.style.get_cssom_stylesheet(self.upcast(), cx)
    }
}

impl VirtualMethods for SVGStyleElement {
    fn super_type(&self) -> Option<&dyn VirtualMethods> {
        Some(self.upcast::<SVGElement>() as &dyn VirtualMethods)
    }

    fn children_changed(&self, cx: &mut JSContext, mutation: &ChildrenMutation) {
        self.super_type().unwrap().children_changed(cx, mutation);
        self.edited.set(false);
        self.style.children_or_connection_changed(self.upcast(), cx);
    }

    fn bind_to_tree(&self, cx: &mut JSContext, context: &BindContext) {
        self.super_type().unwrap().bind_to_tree(cx, context);
        self.edited.set(false);
        self.style.children_or_connection_changed(self.upcast(), cx);
    }

    fn pop(&self, cx: &mut JSContext) {
        self.super_type().unwrap().pop(cx);
        self.style.did_pop(self.upcast(), cx);
    }

    fn unbind_from_tree(&self, cx: &mut JSContext, context: &UnbindContext) {
        self.super_type().unwrap().unbind_from_tree(cx, context);
        self.edited.set(false);
        self.style.children_or_connection_changed(self.upcast(), cx);
    }

    fn attribute_mutated(
        &self,
        cx: &mut JSContext,
        attr: AttrRef<'_>,
        mutation: AttributeMutation,
    ) {
        self.super_type()
            .unwrap()
            .attribute_mutated(cx, attr, mutation);
        self.style
            .attribute_mutated(self.upcast(), cx, attr, mutation);
    }
}

impl StylesheetOwner for SVGStyleElement {
    fn increment_pending_loads_count(&self) {
        self.style.increment_pending_loads_count();
    }

    fn load_finished(&self, succeeded: bool) -> Option<bool> {
        self.style.load_finished(succeeded)
    }

    fn parser_inserted(&self) -> bool {
        self.style.parser_inserted()
    }

    /// <https://html.spec.whatwg.org/multipage/#potentially-render-blocking>
    fn potentially_render_blocking(&self) -> bool {
        self.parser_inserted()
    }

    fn referrer_policy(&self, _cx: &mut JSContext) -> ReferrerPolicy {
        ReferrerPolicy::EmptyString
    }

    fn set_origin_clean(&self, cx: &mut JSContext, origin_clean: bool) {
        if let Some(stylesheet) = self.get_cssom_stylesheet(cx) {
            stylesheet.set_origin_clean(origin_clean);
        }
    }
}

impl SVGStyleElementMethods<crate::DomTypeHolder> for SVGStyleElement {
    /// <https://drafts.csswg.org/cssom/#dom-linkstyle-sheet>
    fn GetSheet(&self, cx: &mut JSContext) -> Option<DomRoot<DOMStyleSheet>> {
        self.get_cssom_stylesheet(cx).map(DomRoot::upcast)
    }

    /// <https://svgwg.org/svg2-draft/styling.html#InterfaceSVGStyleElement>
    fn Disabled(&self, cx: &mut JSContext) -> bool {
        self.get_cssom_stylesheet(cx)
            .is_some_and(|sheet| sheet.disabled())
    }

    /// <https://svgwg.org/svg2-draft/styling.html#InterfaceSVGStyleElement>
    fn SetDisabled(&self, cx: &mut js::context::JSContext, value: bool) {
        if let Some(sheet) = self.get_cssom_stylesheet(cx) {
            sheet.set_disabled(cx.no_gc(), value);
        }
    }

    make_getter!(Type, "type");
    make_setter!(SetType, "type");
    make_getter!(Media, "media");
    make_setter!(SetMedia, "media");
    make_getter!(Title, "title");
    make_setter!(SetTitle, "title");
}
