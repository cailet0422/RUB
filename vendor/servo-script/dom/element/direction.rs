/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! HTML directionality is a property of the DOM, independent of CSS direction.
//! Resolve it on the script thread. The style worker, selector matching and
//! invalidation can then all use the same pair of element state bits.

use html5ever::{local_name, ns};
use js::context::NoGC;
use stylo_dom::ElementState;
use unicode_bidi::{BidiClass, bidi_class};

use crate::dom::NodeFlags;
use crate::dom::bindings::codegen::Bindings::NodeBinding::NodeMethods;
use crate::dom::bindings::inheritance::Castable;
use crate::dom::characterdata::CharacterData;
use crate::dom::element::Element;
use crate::dom::html::form_controls::htmlinputelement::HTMLInputElement;
use crate::dom::html::form_controls::input_type::InputType;
use crate::dom::html::htmlslotelement::HTMLSlotElement;
use crate::dom::html::htmltextareaelement::HTMLTextAreaElement;
use crate::dom::iterators::ShadowIncluding;
use crate::dom::node::Node;
use crate::dom::shadowroot::shadowroot::ShadowRoot;
use crate::dom::text::Text;

const AUTO: ElementState = ElementState::HAS_DIR_ATTR_LIKE_AUTO;
const LTR: ElementState = ElementState::LTR;
const RTL: ElementState = ElementState::RTL;
const AFFECTS_AUTO: NodeFlags = NodeFlags::AFFECTS_AUTO_DIRECTION;

/// Numbers, whitespace, punctuation and combining marks cannot decide the
/// paragraph direction. In particular, a neutral text node does not end a scan.
pub(crate) fn first_strong_rtl(text: &str) -> Option<bool> {
    text.chars().find_map(|c| match bidi_class(c) {
        BidiClass::L => Some(false),
        BidiClass::R | BidiClass::AL => Some(true),
        _ => None,
    })
}

fn direction(rtl: bool) -> ElementState {
    if rtl { RTL } else { LTR }
}

/// <https://html.spec.whatwg.org/multipage/#auto-directionality>
fn contained_rtl(no_gc: &NoGC, root: &Node, include_root: bool) -> Option<bool> {
    let mut iter = root.traverse_preorder_unrooted(no_gc, ShadowIncluding::No);
    if !include_root {
        iter.next();
    }
    while let Some(node) = iter.peek() {
        if let Some(e) = node.downcast::<Element>() {
            if e.excludes_text() {
                iter.next_skipping_children();
                continue;
            }
            if e.is::<HTMLSlotElement>()
                && let Some(shadow) = node.containing_shadow_root_unrooted(no_gc)
            {
                return Some(shadow.host_unrooted(no_gc).state().contains(RTL));
            }
        } else if let Some(text) = node.downcast::<Text>()
            && let Some(rtl) = first_strong_rtl(&text.upcast::<CharacterData>().data())
        {
            return Some(rtl);
        }
        iter.next();
    }
    None
}

impl Element {
    fn excludes_text(&self) -> bool {
        self.state()
            .intersects(AUTO | ElementState::HAS_DIR_ATTR_LTR | ElementState::HAS_DIR_ATTR_RTL)
            || (*self.namespace() == ns!(html)
                && matches!(
                    *self.local_name(),
                    local_name!("bdi")
                        | local_name!("script")
                        | local_name!("style")
                        | local_name!("textarea")
                ))
    }

    fn automatic_direction(&self, no_gc: &NoGC) -> ElementState {
        if let Some(input) = self.downcast::<HTMLInputElement>() {
            return direction(input.auto_value_is_rtl());
        }
        if let Some(area) = self.downcast::<HTMLTextAreaElement>() {
            return direction(area.auto_value_is_rtl());
        }
        if let Some(slot) = self.downcast::<HTMLSlotElement>()
            && slot.has_assigned_nodes()
        {
            let rtl = slot
                .assigned_nodes()
                .iter()
                .find_map(|s| contained_rtl(no_gc, s.node(), true));
            return direction(rtl.unwrap_or(false));
        }
        direction(contained_rtl(no_gc, self.upcast(), false).unwrap_or(false))
    }

    /// Only propagate text notifications up a chain that can contribute to
    /// dir=auto. Ordinary insertions do not have to walk back to the root.
    pub(super) fn inherit_direction(&self, no_gc: &NoGC) -> bool {
        let node = self.upcast::<Node>();
        let old = self.state();
        let (parent_dir, affects_parent) =
            node.get_parent_node_unrooted(no_gc)
                .map_or((LTR, false), |p| {
                    if let Some(e) = p.downcast::<Element>() {
                        (
                            e.state() & ElementState::DIR_STATES,
                            p.get_flag(AFFECTS_AUTO),
                        )
                    } else if let Some(shadow) = p.downcast::<ShadowRoot>() {
                        (
                            shadow.host_unrooted(no_gc).state() & ElementState::DIR_STATES,
                            false,
                        )
                    } else {
                        (LTR, false)
                    }
                });
        let affects = old.contains(AUTO) || (affects_parent && !self.excludes_text());
        let flag_changed = node.get_flag(AFFECTS_AUTO) != affects;
        if flag_changed {
            node.set_flag(AFFECTS_AUTO, affects);
        }
        let dir = if old.contains(ElementState::HAS_DIR_ATTR_RTL) {
            RTL
        } else if old.contains(ElementState::HAS_DIR_ATTR_LTR) {
            LTR
        } else if old.contains(AUTO) {
            self.automatic_direction(no_gc)
        } else if self
            .downcast::<HTMLInputElement>()
            .is_some_and(|input| matches!(*input.input_type(), InputType::Tel(_)))
        {
            LTR
        } else {
            parent_dir
        };
        if old.contains(dir) {
            return flag_changed;
        }
        self.replace_state(no_gc, (old - ElementState::DIR_STATES) | dir);
        true
    }

    pub(crate) fn refresh_direction(&self, no_gc: &NoGC) {
        if !self.inherit_direction(no_gc) {
            return;
        }
        // Never recurse over author-controlled DOM depth. Inherited direction
        // changes also reach shadow trees, but slotted children inherit HTML
        // directionality from their light tree parent.
        let mut iter = self
            .upcast::<Node>()
            .traverse_preorder_unrooted(no_gc, ShadowIncluding::Yes);
        iter.next();
        while let Some(node) = iter.peek() {
            if let Some(child) = node.downcast::<Element>()
                && !child.inherit_direction(no_gc)
                && child.shadow_root_unrooted(no_gc).is_none()
            {
                iter.next_skipping_children();
            } else {
                iter.next();
            }
        }
    }

    pub(crate) fn refresh_auto_direction(&self, no_gc: &NoGC) {
        if self.state().contains(AUTO) {
            self.refresh_direction(no_gc);
        }
    }

    pub(super) fn direction_children_changed(&self, no_gc: &NoGC) {
        let node = self.upcast::<Node>();
        if let Some(slot) = node.assigned_slot_unrooted(no_gc) {
            slot.upcast::<Element>().refresh_auto_direction(no_gc);
        }
        // Detached bdi elements start life with an automatic direction
        // before they have had an opportunity to inherit the node flag.
        if self.state().contains(AUTO) {
            self.refresh_direction(no_gc);
            return;
        }
        if !node.get_flag(AFFECTS_AUTO) {
            return;
        }
        let mut next = node.GetParentElement();
        while let Some(e) = next {
            if e.state().contains(AUTO) {
                e.refresh_direction(no_gc);
                break;
            }
            next = e.upcast::<Node>().GetParentElement();
        }
    }

    pub(super) fn dir_changed(&self, no_gc: &NoGC) {
        let mut attrs = ElementState::empty();
        if let Some(v) = self.get_attribute_string_ref(&local_name!("dir")) {
            attrs |= ElementState::HAS_DIR_ATTR;
            if v.eq_ignore_ascii_case("ltr") {
                attrs |= ElementState::HAS_DIR_ATTR_LTR;
            } else if v.eq_ignore_ascii_case("rtl") {
                attrs |= ElementState::HAS_DIR_ATTR_RTL;
            } else if v.eq_ignore_ascii_case("auto") {
                attrs |= AUTO;
            }
        }
        if *self.local_name() == local_name!("bdi")
            && !attrs.intersects(ElementState::HAS_DIR_ATTR_LTR | ElementState::HAS_DIR_ATTR_RTL)
        {
            attrs |= AUTO;
        }
        self.replace_state(
            no_gc,
            (self.state() - ElementState::DIR_ATTR_STATES) | attrs,
        );
        self.refresh_direction(no_gc);
        let node = self.upcast::<Node>();
        if let Some(slot) = node.assigned_slot_unrooted(no_gc) {
            slot.upcast::<Element>().refresh_auto_direction(no_gc);
        }
        if let Some(parent) = node.GetParentElement() {
            parent.direction_children_changed(no_gc);
        }
    }
}
