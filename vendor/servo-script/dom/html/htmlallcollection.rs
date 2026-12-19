/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use dom_struct::dom_struct;
use html5ever::{local_name, ns};
use indexmap::IndexSet;
use js::context::{JSContext, NoGC};
use script_bindings::domstring::TracedDOMString;
use script_bindings::reflector::{Reflector, reflect_dom_object};
use stylo_atoms::Atom;

use crate::dom::bindings::codegen::Bindings::DocumentBinding::DocumentMethods;
use crate::dom::bindings::codegen::Bindings::HTMLAllCollectionBinding::HTMLAllCollectionMethods;
use crate::dom::bindings::codegen::Bindings::HTMLCollectionBinding::HTMLCollectionMethods;
use crate::dom::bindings::codegen::UnionTypes::HTMLCollectionOrElement;
use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::root::{Dom, DomRoot};
use crate::dom::bindings::str::DOMString;
use crate::dom::document::Document;
use crate::dom::element::Element;
use crate::dom::html::htmlcollection::{CollectionFilter, HTMLCollection};
use crate::dom::node::Node;

/// <https://html.spec.whatwg.org/multipage/#the-htmlallcollection-interface>
#[dom_struct]
pub(crate) struct HTMLAllCollection {
    reflector_: Reflector,
    document: Dom<Document>,
    // The wildcard collection already tracks tree mutations and caches its cursor.
    elements: Dom<HTMLCollection>,
}

impl HTMLAllCollection {
    pub(crate) fn new(cx: &mut JSContext, document: &Document) -> DomRoot<Self> {
        let elements = document.GetElementsByTagName(cx, DOMString::from_static("*"));
        let collection = Self {
            reflector_: Reflector::new(),
            document: Dom::from_ref(document),
            elements: Dom::from_ref(&elements),
        };
        reflect_dom_object(cx, Box::new(collection), document.window())
    }
}

/// <https://html.spec.whatwg.org/multipage/#all-named-elements>
fn all_named_element(element: &Element) -> bool {
    element.namespace() == &ns!(html) &&
        matches!(
            *element.local_name(),
            local_name!("a") |
                local_name!("button") |
                local_name!("embed") |
                local_name!("form") |
                local_name!("frame") |
                local_name!("frameset") |
                local_name!("iframe") |
                local_name!("img") |
                local_name!("input") |
                local_name!("map") |
                local_name!("meta") |
                local_name!("object") |
                local_name!("select") |
                local_name!("textarea")
        )
}

/// Web IDL array index property names are canonical decimal integers in
/// [0, 2^32 - 2]. In particular, "+1", "00" and "4294967295" are names.
fn array_index(key: &str) -> Option<u32> {
    if !key.as_bytes().first()?.is_ascii_digit() || (key.starts_with('0') && key.len() != 1) {
        return None;
    }
    key.parse::<u32>().ok().filter(|&index| index != u32::MAX)
}

#[derive(JSTraceable, MallocSizeOf)]
struct NamedFilter {
    #[no_trace]
    key: Atom,
}

impl CollectionFilter for NamedFilter {
    fn filter(&self, element: &Element, _root: &Node) -> bool {
        element.get_id().as_ref() == Some(&self.key) ||
            (all_named_element(element) && element.get_name().as_ref() == Some(&self.key))
    }
}

impl HTMLAllCollectionMethods<crate::DomTypeHolder> for HTMLAllCollection {
    /// <https://html.spec.whatwg.org/multipage/#dom-htmlallcollection-length>
    fn Length(&self, cx: &JSContext) -> u32 {
        self.elements.Length(cx)
    }

    /// <https://html.spec.whatwg.org/multipage/#dom-htmlallcollection-item>
    fn IndexedGetter(&self, cx: &JSContext, index: u32) -> Option<DomRoot<Element>> {
        self.elements.Item(cx, index)
    }

    /// <https://html.spec.whatwg.org/multipage/#dom-htmlallcollection-item>
    fn Item(&self, cx: &mut JSContext, key: Option<DOMString>) -> Option<HTMLCollectionOrElement> {
        let key = key?;
        if let Some(index) = array_index(&key.str()) {
            return self.IndexedGetter(cx, index).map(HTMLCollectionOrElement::Element);
        }
        self.NamedItem(cx, key)
    }

    /// <https://html.spec.whatwg.org/multipage/#dom-htmlallcollection-nameditem>
    fn NamedItem(&self, cx: &mut JSContext, key: DOMString) -> Option<HTMLCollectionOrElement> {
        if key.is_empty() {
            return None;
        }
        let key = Atom::from(key);
        {
            // Reuse the document's indexes for misses and singletons. An element
            // matching by both id and name is still just one match.
            let ids = self.document.get_elements_with_id(cx, &key);
            let names = self.document.get_elements_with_name(cx, &key);
            let mut matches = ids.iter().chain(names.iter().filter(|e| all_named_element(e)));
            let first = matches.next()?;
            if matches.all(|other| other == first) {
                return Some(HTMLCollectionOrElement::Element(DomRoot::from_ref(first)));
            }
        }

        // Each lookup returning multiple matches creates a new live collection
        // in tree order, even when id and name matches are interleaved.
        Some(HTMLCollectionOrElement::HTMLCollection(HTMLCollection::new(
            cx,
            self.document.window(),
            self.document.upcast(),
            Box::new(NamedFilter { key }),
        )))
    }

    fn NamedGetter(&self, cx: &mut JSContext, key: DOMString) -> Option<HTMLCollectionOrElement> {
        self.NamedItem(cx, key)
    }

    fn SupportedPropertyNames(&self, no_gc: &NoGC) -> Vec<DOMString> {
        let mut names = IndexSet::new();
        for element in self.elements.elements_iter(no_gc) {
            if let Some(id) = element.get_id() {
                names.insert(id);
            }
            if all_named_element(&element) && let Some(name) = element.get_name() {
                names.insert(name);
            }
        }
        names
            .into_iter()
            .map(|name| TracedDOMString::from(name).root())
            .collect()
    }
}
