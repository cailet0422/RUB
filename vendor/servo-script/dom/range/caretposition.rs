/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use dom_struct::dom_struct;
use euclid::Point2D;
use js::context::JSContext;
use layout_api::HitTestFlags;
use script_bindings::codegen::GenericBindings::ShadowRootBinding::ShadowRootMethods;
use script_bindings::reflector::{Reflector, reflect_dom_object};
use style::selector_parser::PseudoElement;

use crate::dom::bindings::codegen::Bindings::CaretPositionBinding::CaretPositionMethods;
use crate::dom::bindings::codegen::Bindings::NodeBinding::NodeMethods;
use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::root::{Dom, DomRoot};
use crate::dom::document::Document;
use crate::dom::domrect::DOMRect;
use crate::dom::element::Element;
use crate::dom::iterators::ShadowIncluding;
use crate::dom::node::{Node, NodeTraits};
use crate::dom::selection_range::RootedSelectionBoundary;
use crate::dom::svg::svgtextcontentelement::SVGTextContentElement;
use crate::dom::text::Text;
use crate::dom::types::{HTMLInputElement, HTMLMediaElement, HTMLTextAreaElement, ShadowRoot};
use crate::dom::window::Window;

/// <https://drafts.csswg.org/cssom-view/#the-caretposition-interface>
/// Store a snapshot of the exposed boundary point. In particular, the
/// offset node must never become a private editor when input type changes.
#[dom_struct]
pub(crate) struct CaretPosition {
    reflector_: Reflector,
    node: Dom<Node>,
    offset: u32,
}

fn is_control(node: &Node) -> bool {
    node.is::<HTMLInputElement>() || node.is::<HTMLTextAreaElement>()
}

/// Text controls lay out their value in a user agent shadow tree. Resolve
/// the current editor only when reading geometry. Never retain that tree.
fn control_text(node: &Node) -> Option<DomRoot<Node>> {
    let root = node.downcast::<Element>()?.shadow_root()?;
    if !root.is_user_agent_widget() {
        return None;
    }
    let editor = root
        .upcast::<Node>()
        .traverse_preorder(ShadowIncluding::No)
        .find(|node| {
            node.implemented_pseudo_element() == Some(PseudoElement::ServoTextControlInnerEditor)
        })?;
    editor.GetFirstChild().filter(|child| child.is::<Text>())
}

impl CaretPosition {
    pub(crate) fn new(
        cx: &mut JSContext,
        window: &Window,
        position: RootedSelectionBoundary,
    ) -> DomRoot<Self> {
        reflect_dom_object(
            cx,
            Box::new(Self {
                reflector_: Reflector::new(),
                node: Dom::from_ref(&position.container),
                offset: position.offset,
            }),
            window,
        )
    }

    /// <https://drafts.csswg.org/cssom-view/#dom-document-caretpositionfrompoint>
    pub(crate) fn at_point(
        cx: &mut JSContext,
        document: &Document,
        x: f64,
        y: f64,
        roots: &[Dom<ShadowRoot>],
        legacy_range: bool,
    ) -> Option<RootedSelectionBoundary> {
        if !document.has_browsing_context() || !document.is_fully_active() {
            return None;
        }
        let window = document.window();
        let viewport = window.viewport_details().size;
        if x < 0. || y < 0. || x >= f64::from(viewport.width) || y >= f64::from(viewport.height) {
            return None;
        }
        let hit = window.hit_test_from_point_in_viewport(
            cx,
            HitTestFlags::IncludeDomPosition,
            Point2D::new(x as f32, y as f32),
        )?;
        let mut point = hit
            .node
            .downcast::<SVGTextContentElement>()
            .and_then(|text| text.caret_in_text(cx, x, y))
            .or(hit.dom_position_for_selection)
            .unwrap_or_else(|| RootedSelectionBoundary::start_of(&hit.node));

        // Native media controls are represented by the boundary immediately
        // before their owner. None of their descendants are API-visible.
        if hit.node.is::<HTMLMediaElement>() {
            point = RootedSelectionBoundary::new_with_utf16_offset(
                hit.node.GetParentNode()?,
                hit.node.index(),
            );
        }
        while let Some(root) = point
            .container
            .downcast::<ShadowRoot>()
            .map(DomRoot::from_ref)
            .or_else(|| point.container.containing_shadow_root())
        {
            let host = DomRoot::upcast::<Node>(root.Host());
            if root.is_user_agent_widget() && is_control(&host) {
                // A legacy DOM Range cannot use a value-string index in
                // place of a child-node index. Placeholder text isn't value.
                let offset =
                    if !legacy_range && control_text(&host).as_ref() == Some(&point.container) {
                        point.offset.min(point.container.len())
                    } else {
                        0
                    };
                point = RootedSelectionBoundary::new_with_utf16_offset(host, offset);
                continue;
            }
            if !root.is_user_agent_widget()
                && roots.iter().any(|allowed| {
                    root.upcast::<Node>()
                        .is_shadow_including_inclusive_ancestor_of(allowed.upcast())
                })
            {
                break;
            }
            point =
                RootedSelectionBoundary::new_with_utf16_offset(host.GetParentNode()?, host.index());
        }

        if legacy_range && is_control(&point.container) {
            point.offset = 0;
        } else if !is_control(&point.container) {
            point.offset = point.offset.min(point.container.len());
        }
        Some(point)
    }
}

impl CaretPositionMethods<crate::DomTypeHolder> for CaretPosition {
    /// <https://drafts.csswg.org/cssom-view/#dom-caretposition-offsetnode>
    fn OffsetNode(&self) -> DomRoot<Node> {
        self.node.as_rooted()
    }

    /// <https://drafts.csswg.org/cssom-view/#dom-caretposition-offset>
    fn Offset(&self) -> u32 {
        self.offset
    }

    /// <https://drafts.csswg.org/cssom-view/#dom-caretposition-getclientrect>
    fn GetClientRect(&self, cx: &mut JSContext) -> Option<DomRoot<DOMRect>> {
        let node = if is_control(&self.node) {
            control_text(&self.node)?
        } else {
            self.node.as_rooted()
        };
        if !node.is_connected() || !node.is::<Text>() || self.offset > node.len() {
            return None;
        }
        let window = node.owner_window();
        let boundary = (&*node, self.offset);
        let rect = window
            .range_areas_query(cx, std::slice::from_ref(&node), boundary, boundary)
            .into_iter()
            .next()?;
        Some(DOMRect::new(
            cx,
            window.upcast(),
            rect.origin.x.to_f64_px(),
            rect.origin.y.to_f64_px(),
            rect.size.width.to_f64_px(),
            rect.size.height.to_f64_px(),
        ))
    }
}
