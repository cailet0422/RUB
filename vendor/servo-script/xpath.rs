/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Bindings to the `xpath` crate

use std::cmp::Ordering;
use std::fmt::Debug;
use std::marker::PhantomData;

use html5ever::{LocalName, Namespace, Prefix, local_name, ns};
use js::context::JSContext;
use rustc_hash::FxHashMap;
use script_bindings::callback::{ExceptionHandling, RootedCallback};
use script_bindings::codegen::GenericBindings::AttrBinding::AttrMethods;
use script_bindings::codegen::GenericBindings::NodeBinding::{
    GetRootNodeOptions, NodeConstants, NodeMethods,
};
use script_bindings::str::DOMString;
use style::Atom;
use style::dom::OpaqueNode;

use crate::dom::attr::Attr;
use crate::dom::bindings::codegen::Bindings::XPathNSResolverBinding::XPathNSResolver;
use crate::dom::bindings::error::{Error, Fallible};
use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::root::DomRoot;
use crate::dom::comment::Comment;
use crate::dom::document::Document;
use crate::dom::element::Element;
use crate::dom::element::attributes::storage::AttributeStorage;
use crate::dom::iterators::{PrecedingNodeIterator, ShadowIncluding};
use crate::dom::node::{Node, NodeTraits};
use crate::dom::processinginstruction::ProcessingInstruction;
use crate::dom::text::Text;

pub(crate) type Value<'cx> = xpath::Value<XPathWrapper<'cx, DomRoot<Node>>>;

/// Wrapper type that allows us to define xpath traits on the relevant types,
/// since they're not defined in `script`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct XPathWrapper<'cx, T>(pub T, PhantomData<&'cx JSContext>);

/// Per-evaluation context. Wrappers carry only its lifetime, so calculating
/// node order requires neither permanent data on DOM nodes nor global state.
pub(crate) struct XPathContext<'cx> {
    pub(crate) cx: &'cx mut JSContext,
    last_parent: Option<OpaqueNode>,
    positions: FxHashMap<OpaqueNode, u32>,
}

impl<'cx> XPathContext<'cx> {
    pub(crate) fn new(cx: &'cx mut JSContext) -> Self {
        Self {
            cx,
            last_parent: None,
            positions: FxHashMap::default(),
        }
    }

    /// Sorting an out-of-order set of siblings otherwise walks the same list
    /// from the start on each comparison. Index only after a second nonlocal
    /// comparison. Cap both the number of visited children and cache storage
    /// across all parents in this evaluation. Nodes remain in document order
    /// while evaluating: namespace callbacks run at parse time, beforehand.
    fn sibling_order(&mut self, a: &Node, b: &Node) -> Option<Ordering> {
        const MAX_INDEXED: usize = 32 * 1024;
        let no_gc = self.cx.no_gc();
        if a == b {
            return Some(Ordering::Equal);
        }
        if a.get_next_sibling_unrooted(no_gc)
            .is_some_and(|n| **n == *b)
        {
            return Some(Ordering::Less);
        }
        if a.get_previous_sibling_unrooted(no_gc)
            .is_some_and(|n| **n == *b)
        {
            return Some(Ordering::Greater);
        }
        let parent = a.get_parent_node_unrooted(no_gc)?;
        let count = parent.children_count() as usize;
        if count < 64 || **parent != **b.get_parent_node_unrooted(no_gc)? {
            return None;
        }

        let key_a = a.to_opaque();
        let key_b = b.to_opaque();
        if let Some(index) = self.positions.get(&key_a) {
            return Some(index.cmp(self.positions.get(&key_b)?));
        }
        let key = parent.to_opaque();
        if count > MAX_INDEXED - self.positions.len() || self.last_parent.replace(key) != Some(key)
        {
            return None;
        }
        self.positions.extend(
            parent
                .children_unrooted(no_gc)
                .enumerate()
                .map(|(i, node)| (node.to_opaque(), i as u32)),
        );
        Some(self.positions.get(&key_a)?.cmp(self.positions.get(&key_b)?))
    }
}

impl<'cx> xpath::Dom for XPathContext<'cx> {
    type Context = Self;
    type Node = XPathWrapper<'cx, DomRoot<Node>>;
    type NamespaceResolver = XPathWrapper<'cx, RootedCallback<XPathNSResolver>>;
}

impl<'cx> xpath::Node for XPathWrapper<'cx, DomRoot<Node>> {
    type Context = XPathContext<'cx>;
    type ProcessingInstruction = XPathWrapper<'cx, DomRoot<ProcessingInstruction>>;
    type Document = XPathWrapper<'cx, DomRoot<Document>>;
    type Attribute = XPathWrapper<'cx, DomRoot<Attr>>;
    type Element = XPathWrapper<'cx, DomRoot<Element>>;
    /// A opaque handle to a node with the sole purpose of comparing one node with another.
    type Opaque = OpaqueNode;

    fn is_comment(&self) -> bool {
        self.0.is::<Comment>()
    }

    fn is_text(&self) -> bool {
        self.0.is::<Text>()
    }

    fn text_content(&self) -> String {
        self.0.GetTextContent().unwrap_or_default().into()
    }

    /// <https://www.w3.org/TR/1999/REC-xpath-19991116/#function-lang>
    fn language(&self) -> Option<String> {
        // XPath uses the nearest xml:lang, including for attribute contexts
        // whose XPath parent is the owner element. HTML lang and a document's
        // Content-Language metadata do not affect this function.
        std::iter::successors(Some(self.clone()), Self::parent).find_map(|node| {
            node.0
                .downcast::<Element>()?
                .get_attribute_string_value_with_namespace(&ns!(xml), &local_name!("lang"))
        })
    }

    fn parent(&self) -> Option<Self> {
        // The parent of an attribute node is its owner, see
        // https://www.w3.org/TR/1999/REC-xpath-19991116/#attribute-nodes
        if let Some(attribute) = self.0.downcast::<Attr>() {
            return attribute
                .GetOwnerElement()
                .map(DomRoot::upcast)
                .map(XPathWrapper::from);
        }

        self.0.GetParentNode().map(XPathWrapper::from)
    }

    fn children(&self) -> impl Iterator<Item = Self> {
        self.0.children().map(XPathWrapper::from)
    }

    fn compare_tree_order(&self, context: &mut XPathContext<'cx>, other: &Self) -> Ordering {
        if let Some(ordering) = context.sibling_order(&self.0, &other.0) {
            return ordering;
        }
        // A node set can contain nodes from different trees. Use the DOM's
        // consistent disconnected positions instead of treating both as later.
        let position = self.0.CompareDocumentPosition(context.cx.no_gc(), &other.0);
        if position == 0 {
            Ordering::Equal
        } else if position & NodeConstants::DOCUMENT_POSITION_FOLLOWING != 0 {
            Ordering::Less
        } else {
            Ordering::Greater
        }
    }

    fn traverse_preorder(&self) -> impl Iterator<Item = Self> {
        self.0
            .traverse_preorder(ShadowIncluding::No)
            .map(XPathWrapper::from)
    }

    fn inclusive_ancestors(&self) -> impl Iterator<Item = Self> {
        self.0
            .inclusive_ancestors(ShadowIncluding::No)
            .map(XPathWrapper::from)
    }

    fn preceding_nodes(&self) -> impl Iterator<Item = Self> {
        PrecedingNodeIteratorWithoutAncestors::new(&self.0).map(XPathWrapper::from)
    }

    fn following_nodes(&self) -> impl Iterator<Item = Self> {
        let owner_document = self.0.owner_document();
        let next_non_descendant_node = self
            .0
            .following_nodes(owner_document.upcast(), ShadowIncluding::No)
            .next_skipping_children();
        let following_nodes = next_non_descendant_node
            .clone()
            .map(|node| node.following_nodes(owner_document.upcast(), ShadowIncluding::No))
            .into_iter()
            .flatten();
        next_non_descendant_node
            .into_iter()
            .chain(following_nodes)
            .map(XPathWrapper::from)
    }

    fn preceding_siblings(&self) -> impl Iterator<Item = Self> {
        self.0.preceding_siblings().map(XPathWrapper::from)
    }

    fn following_siblings(&self) -> impl Iterator<Item = Self> {
        self.0.following_siblings().map(XPathWrapper::from)
    }

    fn owner_document(&self) -> Self::Document {
        XPathWrapper::from(self.0.owner_document())
    }

    fn to_opaque(&self) -> Self::Opaque {
        self.0.to_opaque()
    }

    fn as_processing_instruction(&self) -> Option<Self::ProcessingInstruction> {
        self.0
            .downcast::<ProcessingInstruction>()
            .map(DomRoot::from_ref)
            .map(XPathWrapper::from)
    }

    fn as_attribute(&self) -> Option<Self::Attribute> {
        self.0
            .downcast::<Attr>()
            .map(DomRoot::from_ref)
            .map(XPathWrapper::from)
    }

    fn as_element(&self) -> Option<Self::Element> {
        self.0
            .downcast::<Element>()
            .map(DomRoot::from_ref)
            .map(XPathWrapper::from)
    }

    fn get_root_node(&self) -> Self {
        XPathWrapper::from(self.0.GetRootNode(&GetRootNodeOptions::empty()))
    }
}

impl<'cx> xpath::Document for XPathWrapper<'cx, DomRoot<Document>> {
    type Node = XPathWrapper<'cx, DomRoot<Node>>;

    fn get_element_by_id(
        &self,
        context: &mut XPathContext<'cx>,
        id: &str,
    ) -> Option<XPathWrapper<'cx, DomRoot<Element>>> {
        self.0
            .get_element_by_id(context.cx.no_gc(), &Atom::from(id))
            .map(XPathWrapper::from)
    }
}

impl<'cx> xpath::Element for XPathWrapper<'cx, DomRoot<Element>> {
    type Context = XPathContext<'cx>;
    type Node = XPathWrapper<'cx, DomRoot<Node>>;
    type Attribute = XPathWrapper<'cx, DomRoot<Attr>>;

    fn as_node(&self) -> Self::Node {
        DomRoot::from_ref(self.0.upcast::<Node>()).into()
    }

    fn attributes(&self, context: &mut XPathContext<'cx>) -> impl Iterator<Item = Self::Attribute> {
        struct AttributeIterator<'a> {
            attributes: &'a AttributeStorage,
            position: usize,
        }

        impl<'a> Iterator for AttributeIterator<'a> {
            type Item = DomRoot<Attr>;

            fn next(&mut self) -> Option<Self::Item> {
                let entries = self.attributes.borrow();
                let entry = entries.get(self.position)?;
                self.position += 1;
                Some(DomRoot::from_ref(entry.as_attr().unwrap()))
            }

            fn size_hint(&self) -> (usize, Option<usize>) {
                let exact_length = self.attributes.borrow().len() - self.position;
                (exact_length, Some(exact_length))
            }
        }

        // XPath needs full DOM attribute nodes.
        AttributeIterator {
            attributes: self.0.dom_attrs(context.cx),
            position: 0,
        }
        .map(XPathWrapper::from)
    }

    fn prefix(&self) -> Option<Prefix> {
        self.0.prefix().clone()
    }

    fn namespace(&self) -> Namespace {
        self.0.namespace().clone()
    }

    fn local_name(&self) -> LocalName {
        self.0.local_name().clone()
    }

    fn is_html_element_in_html_document(&self) -> bool {
        self.0.is_html_element() && self.0.owner_document().is_html_document()
    }
}

impl<'cx> xpath::Attribute for XPathWrapper<'cx, DomRoot<Attr>> {
    type Node = XPathWrapper<'cx, DomRoot<Node>>;

    fn as_node(&self) -> Self::Node {
        XPathWrapper::from(DomRoot::from_ref(self.0.upcast::<Node>()))
    }

    fn prefix(&self) -> Option<Prefix> {
        self.0.prefix().cloned()
    }

    fn namespace(&self) -> Namespace {
        self.0.namespace().clone()
    }

    fn local_name(&self) -> LocalName {
        self.0.local_name().clone()
    }
}

impl<'cx> xpath::NamespaceResolver for XPathWrapper<'cx, RootedCallback<XPathNSResolver>> {
    type Context = XPathContext<'cx>;

    fn resolve_namespace_prefix(
        &self,
        context: &mut XPathContext<'cx>,
        prefix: &str,
    ) -> Option<String> {
        self.0
            .LookupNamespaceURI__(
                context.cx,
                Some(DOMString::from(prefix)),
                ExceptionHandling::Report,
            )
            .ok()
            .flatten()
            .map(String::from)
    }
}

impl<'cx> xpath::ProcessingInstruction for XPathWrapper<'cx, DomRoot<ProcessingInstruction>> {
    fn target(&self) -> String {
        self.0.target().to_owned().into()
    }
}

impl<'cx, T> From<T> for XPathWrapper<'cx, T> {
    fn from(value: T) -> Self {
        Self(value, PhantomData)
    }
}

pub(crate) fn parse_expression(
    cx: &mut JSContext,
    expression: &str,
    resolver: Option<RootedCallback<XPathNSResolver>>,
    is_in_html_document: bool,
) -> Fallible<xpath::Expression> {
    xpath::parse(
        &mut XPathContext::new(cx),
        expression,
        resolver.map(XPathWrapper::from),
        is_in_html_document,
    )
    .map_err(|error| match error {
        xpath::ParserError::FailedToResolveNamespacePrefix => Error::Namespace(None),
        _ => Error::Syntax(Some(format!("Failed to parse XPath expression: {error:?}"))),
    })
}

enum PrecedingNodeIteratorWithoutAncestors {
    Done,
    NotDone {
        current: DomRoot<Node>,
        /// When we're currently walking over the subtree of a node in reverse tree order
        /// then this is the iterator for doing that.
        subtree_iterator: Option<PrecedingNodeIterator>,
    },
}

/// Returns the previous element (in tree order) that is not an ancestor of `node`.
fn previous_non_ancestor_node(node: &Node) -> Option<DomRoot<Node>> {
    let mut current = DomRoot::from_ref(node);
    loop {
        if let Some(previous_sibling) = current.GetPreviousSibling() {
            return Some(previous_sibling);
        }

        current = current.GetParentNode()?;
    }
}

impl PrecedingNodeIteratorWithoutAncestors {
    fn new(node: &Node) -> Self {
        let Some(current) = previous_non_ancestor_node(node) else {
            return Self::Done;
        };

        Self::NotDone {
            subtree_iterator: current
                .descending_last_children()
                .last()
                .map(|node| node.preceding_nodes(&current)),
            current,
        }
    }
}

impl Iterator for PrecedingNodeIteratorWithoutAncestors {
    type Item = DomRoot<Node>;

    fn next(&mut self) -> Option<Self::Item> {
        let Self::NotDone {
            current,
            subtree_iterator,
        } = self
        else {
            return None;
        };

        if let Some(next_node) = subtree_iterator
            .as_mut()
            .and_then(|iterator| iterator.next())
        {
            return Some(next_node);
        }

        // Our current subtree is exhausted. Return the root of the subtree and move on to the next one
        // in inverse tree order.
        let Some(next_subtree) = previous_non_ancestor_node(current) else {
            *self = Self::Done;
            return None;
        };

        *current = next_subtree;
        *subtree_iterator = current
            .descending_last_children()
            .last()
            .map(|node| node.preceding_nodes(current));

        self.next()
    }
}
