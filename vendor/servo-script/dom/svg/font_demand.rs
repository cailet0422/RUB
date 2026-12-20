/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use html5ever::ns;
use js::context::JSContext;

use crate::dom::bindings::codegen::Bindings::DocumentBinding::DocumentMethods;
use crate::dom::bindings::inheritance::Castable;
use crate::dom::characterdata::CharacterData;
use crate::dom::element::Element;
use crate::dom::node::{Node, NodeTraits};
use crate::dom::svg::hit_test::{display_none, resolve_style};
use crate::dom::text::Text;

/// Inline SVG is painted as a replaced image. Its descendants normally
/// do not participate in HTML text shaping. Match their fonts during the
/// existing serialization walk, before FontFaceSet.ready can be fulfilled.
pub(super) struct FontRequests {
    context: Option<std::sync::Arc<fonts::FontContext>>,
    bytes: usize,
    runs: usize,
}

impl FontRequests {
    pub(super) fn new() -> Self {
        Self {
            context: None,
            bytes: super::text_metrics::MAX_UNITS * 4,
            runs: super::text_metrics::MAX_NODES,
        }
    }

    pub(super) fn collect(&mut self, node: &Node, root: &Node) {
        if self.runs == 0 || self.bytes == 0 {
            return;
        }
        let Some(text) = node.downcast::<Text>() else {
            return;
        };
        let Some(parent) = node.ancestors().next() else {
            return;
        };
        let Some(element) = parent.downcast::<Element>() else {
            return;
        };
        if element.namespace() != &ns!(svg)
            || !matches!(&**element.local_name(), "text" | "tspan" | "textPath" | "a")
        {
            return;
        }
        if self.context.is_none() {
            let context = root.owner_window().font_context();
            if !context.has_stylesheet_font_faces() {
                self.runs = 0;
                return;
            }
            self.context = Some(context);
        }
        self.runs -= 1;
        let data = text.upcast::<CharacterData>().data();
        if data.len() > self.bytes {
            self.bytes = 0;
            return;
        }
        self.bytes -= data.len();
        if data.is_empty() {
            return;
        }
        let Some(style) = resolve_style(element) else {
            return;
        };
        if display_none(element, &style) {
            return;
        }
        let mut in_text = &**element.local_name() == "text";
        let mut reached_root = false;
        for ancestor in parent.ancestors().take(64) {
            if &*ancestor == root {
                reached_root = true;
                break;
            }
            if self.runs == 0 {
                return;
            }
            self.runs -= 1;
            let Some(owner) = ancestor.downcast::<Element>() else {
                return;
            };
            if owner.namespace() != &ns!(svg)
                || super::bounds::non_rendering_container(owner)
                || resolve_style(owner).is_none_or(|style| display_none(owner, &style))
            {
                return;
            }
            in_text |= &**owner.local_name() == "text";
        }
        if !in_text || !reached_root {
            return;
        }
        let font = style.clone_font();
        let language = font._x_lang.0.clone();
        let fallback =
            icu_locale_core::LanguageIdentifier::try_from_locale_bytes(language.as_bytes())
                .unwrap_or(icu_locale_core::LanguageIdentifier::UNKNOWN)
                .language;
        let Some(context) = self.context.as_ref() else {
            return;
        };
        let group = context.font_group(font);
        let mut chars = data.chars().peekable();
        while let Some(c) = chars.next() {
            let _ = group.find_by_codepoint(context, c, chars.peek().copied(), fallback);
        }
    }

    pub(super) fn dispatch(self, root: &Node, cx: &mut JSContext) {
        // No style, character data or font group borrow survives a load.
        if self
            .context
            .is_some_and(|context| context.has_pending_font_requests())
        {
            root.owner_doc()
                .Fonts(cx)
                .start_requested_stylesheet_loads(cx);
        }
    }
}
