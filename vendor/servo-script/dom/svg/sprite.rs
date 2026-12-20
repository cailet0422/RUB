/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// <https://svgwg.org/svg2-draft/struct.html#UseElement>
use std::io::{Error, ErrorKind, Write};

use html5ever::{local_name, ns};
use js::context::JSContext;
use rustc_hash::{FxHashMap, FxHashSet};
use xml5ever::serialize::{SerializeOpts, TraversalScope, serialize};

use crate::dom::bindings::codegen::Bindings::DocumentBinding::DocumentMethods;
use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::str::DOMString;
use crate::dom::bindings::weakref::WeakRef;
use crate::dom::element::Element;
use crate::dom::iterators::ShadowIncluding;
use crate::dom::node::Node;
use crate::dom::servoparser::html::HtmlSerialize;
use crate::dom::svg::font_demand::FontRequests;
use crate::dom::svg::svgsvgelement::SVGSVGElement;
use crate::dom::svg::svguseelement::SVGUseElement;

// Serialize directly from the existing DOM. Do not clone and append user
// content while traversing it. That can instantiate custom elements and
// an external <use> that references itself could expand indefinitely.
struct SvgXml {
    bytes: Vec<u8>,
    limit: usize,
}

impl Write for SvgXml {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if data.len() > self.limit.saturating_sub(self.bytes.len()) {
            return Err(Error::from(ErrorKind::WriteZero));
        }
        self.bytes.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl SvgXml {
    fn append(&mut self, source: HtmlSerialize<'_>) -> Option<()> {
        serialize(
            self,
            &source,
            SerializeOpts {
                traversal_scope: TraversalScope::IncludeNode,
            },
        )
        .ok()
    }
}

#[derive(Default)]
struct References {
    pending: Vec<(usize, String)>,
    index: FxHashMap<String, usize>,
    edges: Vec<Vec<usize>>,
}

impl References {
    fn collect(&mut self, node: &Node) -> Option<usize> {
        let element = node.downcast::<SVGUseElement>()?.upcast::<Element>();
        let read = |namespace| {
            element.with_attribute(&namespace, &local_name!("href"), |attr| {
                let value = attr.value();
                let input = value.as_ref();
                if input.len() > 4096 {
                    return None;
                }
                input
                    .trim()
                    .strip_prefix('#')
                    .filter(|v| !v.is_empty())
                    .map(str::to_owned)
            })
        };
        let id = read(ns!()).or_else(|| read(ns!(xlink))).flatten()?;
        if let Some(index) = self.index.get(&id) {
            return Some(*index);
        }
        let index = self.index.len();
        if index >= 256 {
            return None;
        }
        self.index.insert(id.clone(), index);
        self.pending.push((index, id));
        self.edges.push(Vec::new());
        Some(index)
    }

    // Reject the definition that closes a cycle before passing the SVG
    // to usvg. Already serialized independent shapes must remain visible.
    // No recursive calls. The graph is limited to 256 IDs and 8192 edges.
    fn admit(&mut self, index: usize, children: Vec<usize>) -> bool {
        let mut visited = [false; 256];
        let mut pending = children.clone();
        while let Some(next) = pending.pop() {
            if next == index {
                return false;
            }
            if !visited[next] {
                visited[next] = true;
                pending.extend_from_slice(&self.edges[next]);
            }
        }
        self.edges[index] = children;
        true
    }
}

impl SVGSVGElement {
    pub(super) fn serialize_with_sprites(&self, cx: &mut JSContext) -> Option<Vec<u8>> {
        const MAX_SOURCE: usize = 32 * 1024 * 1024;
        let root = self.upcast::<Node>();
        let mut xml = SvgXml {
            bytes: Vec::new(),
            limit: MAX_SOURCE,
        };
        xml.append(HtmlSerialize::for_svg_paint(root))?;
        // Do not cross a shadow boundary when resolving same-document IDs.
        let in_shadow = root.containing_shadow_root().is_some();
        let mut refs = References::default();
        let mut requests = FontRequests::new();
        for node in root.traverse_preorder(ShadowIncluding::No) {
            if !in_shadow {
                let _ = refs.collect(&node);
            }
            requests.collect(&node, root);
        }
        requests.dispatch(root, cx);
        if refs.pending.is_empty() {
            return Some(xml.bytes);
        }
        let document = root.owner_doc();
        let mut remaining = 8192usize;
        let mut charged = FxHashSet::default();
        let mut extra = SvgXml {
            bytes: Vec::new(),
            limit: (2 * 1024 * 1024).min(MAX_SOURCE.saturating_sub(xml.bytes.len())),
        };
        while let Some((index, id)) = refs.pending.pop() {
            let Some(target) = document.GetElementById(cx, DOMString::from(id)) else {
                continue;
            };
            let node = target.upcast::<Node>();
            if target.namespace() != &ns!(svg)
                || root.is_inclusive_ancestor_of(node)
                || node.is_inclusive_ancestor_of(root)
            {
                continue;
            }
            let Some(owner) = node
                .inclusive_ancestors(ShadowIncluding::No)
                .find(|ancestor| ancestor.is::<SVGSVGElement>())
            else {
                continue;
            };
            let mut children = Vec::new();
            for descendant in node.traverse_preorder(ShadowIncluding::No) {
                remaining = remaining.checked_sub(1)?;
                // Bound recursive XML serialization as well as graph width.
                if !descendant
                    .inclusive_ancestors_unrooted(cx.no_gc(), ShadowIncluding::No)
                    .take(64)
                    .any(|ancestor| *ancestor == node)
                {
                    return None;
                }
                if let Some(child) = refs.collect(&descendant) {
                    children.push(child);
                }
            }
            if !refs.admit(index, children) {
                continue;
            }
            if extra.bytes.is_empty() {
                extra
                    .write_all(b"<defs xmlns=\"http://www.w3.org/2000/svg\">")
                    .ok()?;
            }
            let before = extra.bytes.len();
            if extra.append(HtmlSerialize::for_svg_sprite(node)).is_none() {
                extra.bytes.truncate(before);
                break;
            }
            let source = owner.downcast::<SVGSVGElement>()?;
            // Bound aggregate per-sheet duplication across separate consumer
            // roots. A reserialized consumer replaces its previous charge.
            const MAX_CLIENTS: usize = 2048;
            const MAX_COPIES: usize = 4 * 1024 * 1024;
            let client = WeakRef::new(self);
            let mut clients = source.sprite_clients.borrow_mut();
            let old = clients.remove(&client).unwrap_or(0);
            let mut copied = extra.bytes.len() - before;
            if !charged.insert(WeakRef::new(source)) {
                copied += old;
            }
            if clients.len() >= MAX_CLIENTS || copied + clients.values().sum::<usize>() > MAX_COPIES
            {
                clients.retain(|other, _| {
                    other
                        .root()
                        .is_some_and(|svg| svg.upcast::<Node>().is_connected())
                });
                if clients.len() >= MAX_CLIENTS
                    || copied + clients.values().sum::<usize>() > MAX_COPIES
                {
                    extra.bytes.truncate(before);
                    if old != 0 {
                        clients.insert(client, old);
                    }
                    break;
                }
            }
            clients.insert(client, copied);
        }
        if !extra.bytes.is_empty() {
            extra.write_all(b"</defs>").ok()?;
            let end = xml.bytes.windows(2).rposition(|pair| pair == b"</")?;
            let tail = xml.bytes.split_off(end);
            xml.write_all(&extra.bytes).ok()?;
            xml.write_all(&tail).ok()?;
        }
        Some(xml.bytes)
    }
}
