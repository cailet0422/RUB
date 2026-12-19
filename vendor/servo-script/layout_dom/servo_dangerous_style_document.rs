/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

#![deny(missing_docs)]

use app_units::Au;
use encoding_rs::Encoding;
use style::dom::OpaqueNode;
use style::queries::condition::scroll::ScrollState;

/// A scroll query's snapshot. Absolute scroll positions are only used
/// to calculate the direction of a subsequent relative scroll.
#[derive(Default, Clone, Copy, malloc_size_of_derive::MallocSizeOf)]
pub struct ContainerScroll {
    /// The exposed physical state.
    #[ignore_malloc_size_of = "Four inline u8 flags with no heap allocations"]
    pub state: ScrollState,
    /// Direction and writing mode resolve logical directions and axes in queries.
    pub writing_mode: u8,
    /// Horizontal offset in CSS pixels.
    pub x: f32,
    /// Vertical offset in CSS pixels.
    pub y: f32,
    /// A relative scroll has occurred since the previous snapshot.
    pub relative: bool,
}

/// Queried containers, per document. Keys are never dereferenced.
#[derive(Default, malloc_size_of_derive::MallocSizeOf)]
pub struct ContainerScrolls {
    /// Previous completed scroll measurements.
    pub nodes: std::collections::HashMap<OpaqueNode, ContainerScroll>,
    /// New queries and input events trigger a refresh before paint.
    pub pending: bool,
}

/// Physical CSS content box dimensions by node. An uncontained axis has no value.
#[derive(Default, malloc_size_of_derive::MallocSizeOf)]
pub struct ContainerSizes {
    /// Only boxes referenced from a query or container-relative length.
    pub nodes: std::collections::HashMap<OpaqueNode, (Option<Au>, Option<Au>)>,
    /// A first lookup must be measured even in a style-only reflow.
    pub pending: bool,
}

use layout_api::DangerousStyleElement;
use selectors::matching::QuirksMode;
use style::dom::{TDocument, TNode};
use style::shared_lock::{
    SharedRwLock as StyleSharedRwLock, SharedRwLockReadGuard as StyleSharedRwLockReadGuard,
};
use style::stylist::Stylist;
use style::values::AtomIdent;

use crate::dom::bindings::root::LayoutDom;
use crate::dom::document::Document;
use crate::event_loop::script_thread::SharedRwLocks;
use crate::layout_dom::{ServoDangerousStyleElement, ServoDangerousStyleNode, ServoLayoutElement};

/// A wrapper around documents that ensures layout can only ever access safe properties.
///
/// TODO: This should become a trait like `LayoutNode`.
#[derive(Clone, Copy)]
pub struct ServoDangerousStyleDocument<'dom> {
    /// The wrapped private DOM Document
    document: LayoutDom<'dom, Document>,
}

impl<'dom> From<LayoutDom<'dom, Document>> for ServoDangerousStyleDocument<'dom> {
    fn from(document: LayoutDom<'dom, Document>) -> Self {
        Self { document }
    }
}

impl<'dom> ::style::dom::TDocument for ServoDangerousStyleDocument<'dom> {
    type ConcreteNode = ServoDangerousStyleNode<'dom>;

    fn as_node(&self) -> ServoDangerousStyleNode<'dom> {
        self.document.upcast().into()
    }

    fn quirks_mode(&self) -> QuirksMode {
        self.document.quirks_mode()
    }

    fn is_html_document(&self) -> bool {
        self.document.is_html_document_for_layout()
    }

    fn shared_lock(&self) -> &StyleSharedRwLock {
        &self.document.shared_style_locks().author
    }

    fn elements_with_id<'a>(
        &self,
        id: &AtomIdent,
    ) -> Result<&'a [ServoDangerousStyleElement<'dom>], ()>
    where
        Self: 'a,
    {
        let elements_with_id = self.document.elements_with_id(&id.0);

        // SAFETY: ServoDangerousStyleElement is known to have the same layout and alignment as
        // LayoutDom<Element>.
        #[expect(unsafe_code)]
        let result = unsafe {
            std::slice::from_raw_parts(
                elements_with_id.as_ptr() as *const ServoDangerousStyleElement<'dom>,
                elements_with_id.len(),
            )
        };
        Ok(result)
    }
}

impl<'dom> ServoDangerousStyleDocument<'dom> {
    pub(crate) fn scroll_state(self, id: OpaqueNode) -> ScrollState {
        let snapshots = self.document.query_container_scrolls();
        if let Some(measured) = snapshots.read().as_ref().and_then(|v| v.nodes.get(&id)) {
            return measured.state;
        }
        let mut guard = snapshots.write();
        let state = guard.get_or_insert_with(Default::default);
        state.nodes.entry(id).or_insert_with(|| {
            state.pending = true;
            ContainerScroll::default()
        }).state
    }

    /// Called exclusively between completed style traversals.
    pub fn take_container_scrolls(self, changed: bool) -> Option<Box<ContainerScrolls>> {
        let mut snapshots = self.document.query_container_scrolls().write();
        if changed || snapshots.as_ref().is_some_and(|s| s.pending) {
            snapshots.take()
        } else {
            None
        }
    }

    /// Release the allocation when the last queried container disappears.
    pub fn publish_container_scrolls(self, values: Box<ContainerScrolls>) {
        if !values.nodes.is_empty() {
            *self.document.query_container_scrolls().write() = Some(values);
        }
    }

    pub(crate) fn container_size(self, id: OpaqueNode) -> (Option<Au>, Option<Au>) {
        let sizes = self.document.query_container_sizes();
        {
            let guard = sizes.read();
            if let Some(size) = guard.as_ref().and_then(|s| s.nodes.get(&id)) {
                return *size;
            }
        }
        // Two parallel style workers may encounter a new container. Record
        // its opaque key only once, without retaining a pointer into the DOM.
        let mut guard = sizes.write();
        let snapshot = guard.get_or_insert_with(ContainerSizes::default);
        *snapshot.nodes.entry(id).or_insert_with(|| {
            snapshot.pending = true;
            (None, None)
        })
    }

    /// Take the snapshot between style traversals. Documents without size
    /// queries do not require a walk or any per-element storage.
    pub fn take_container_sizes(self, ran_layout: bool) -> Option<ContainerSizes> {
        let mut guard = self.document.query_container_sizes().write();
        if ran_layout || guard.as_ref().is_some_and(|snapshot| snapshot.pending) {
            guard.take()
        } else {
            None
        }
    }

    /// Supply measured sizes for the next style traversal.
    pub fn publish_container_sizes(self, sizes: ContainerSizes) {
        if !sizes.nodes.is_empty() {
            *self.document.query_container_sizes().write() = Some(sizes);
        }
    }

    /// Get the root node for this [`ServoDangerousStyleDocument`].
    pub fn root_element(&self) -> Option<ServoLayoutElement<'dom>> {
        self.as_node()
            .dom_children()
            .flat_map(|n| n.as_element())
            .next()
            .map(|element| element.layout_element())
    }

    /// Get the shared style lock for author stylesheets for this [`ServoDangerousStyleDocument`].
    pub fn shared_style_locks(&self) -> &SharedRwLocks {
        self.document.shared_style_locks()
    }

    /// The encoding that was used to decode the document.
    pub fn encoding(&self) -> &'static Encoding {
        self.document.encoding_for_layout()
    }

    /// Flush the the stylesheets of all descendant shadow roots.
    pub fn flush_shadow_root_stylesheets_if_necessary(
        &self,
        stylist: &mut Stylist,
        guard: &StyleSharedRwLockReadGuard,
    ) {
        self.document
            .flush_shadow_root_stylesheets_if_necessary(stylist, guard);
    }
}
