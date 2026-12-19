/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! content-visibility:auto observations, sampled between layout and resize
//! callbacks. Documents without these boxes do no extra tree walks.
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};

use js::context::{JSContext, NoGC};
use layout_api::BoxAreaType;
use rustc_hash::FxHashSet;
use script_bindings::cell::DomRefCell;
use script_bindings::root::{Dom, DomRoot};
use style::values::computed::ContentVisibility;

use super::Document;
use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::refcounted::Trusted;
use crate::dom::element::Element;
use crate::dom::event::contentvisibilityautostatechangeevent::ContentVisibilityAutoStateChangeEvent;
use crate::dom::eventtarget::EventTarget;
use crate::dom::iterators::ShadowIncluding;
use crate::dom::node::{Node, NodeDamage, NodeFlags, NodeTraits};

#[derive(Default, Clone, Copy, JSTraceable, MallocSizeOf)]
pub(crate) struct AutoVisibility {
    pub(crate) skipped: bool,
    pub(crate) forced: bool,
    pub(crate) remembered: Option<(f32, f32)>,
    pub(crate) initialized: bool,
}

#[derive(Default, JSTraceable, MallocSizeOf)]
pub(crate) struct AutoVisibilityObserver {
    #[ignore_malloc_size_of = "Inline atomic"]
    pending: AtomicBool,
    targets: DomRefCell<FxHashSet<Dom<Element>>>,
    changes: DomRefCell<Vec<(Dom<Element>, bool)>>,
    has_skipped: Cell<bool>,
    forced_hidden: DomRefCell<FxHashSet<Dom<Element>>>,
}

impl AutoVisibilityObserver {
    pub(crate) fn request(&self) {
        self.pending.store(true, Ordering::Relaxed);
    }
    // A DOM weak reference can only point to a concrete leaf type.
    // Trace each connected element (including SVG and custom elements)
    // and release it synchronously as part of the unbind steps.
    pub(crate) fn unbind(&self, element: &Element) {
        self.targets.borrow_mut().remove(&Dom::from_ref(element));
        self.forced_hidden
            .borrow_mut()
            .remove(&Dom::from_ref(element));
    }

    pub(crate) fn pending(&self) -> bool {
        self.pending.load(Ordering::Relaxed)
    }
    pub(crate) fn active(&self) -> bool {
        self.pending()
            || !self.targets.borrow().is_empty()
            || !self.forced_hidden.borrow().is_empty()
    }

    /// A synchronous geometry query may need descendants of skipped boxes.
    /// Keep them materialized for the rest of the turn, then reassess as usual.
    pub(crate) fn expose_for_query(&self, node: &Node, no_gc: &NoGC) {
        if !self.has_skipped.get() {
            return;
        }
        for ancestor in node.ancestors_in_flat_tree_unrooted(no_gc) {
            let Some(element) = ancestor.downcast::<Element>() else {
                continue;
            };
            if !element.is_auto_skipped() {
                continue;
            }
            {
                let mut data = element.ensure_rare_data(no_gc);
                let Some(state) = data.auto_visibility.as_mut() else {
                    continue;
                };
                if state.forced {
                    continue;
                }
                state.forced = true;
            }
            element.restyle(no_gc, NodeDamage::Other);
        }
    }

    // Only inspect ancestors on a failed box lookup. The common path for
    // documents without content-visibility has no extra ancestor traversal.
    pub(crate) fn materialize_missing_box(&self, node: &Node, no_gc: &NoGC) -> bool {
        let mut changed = false;
        for ancestor in node.ancestors_in_flat_tree_unrooted(no_gc) {
            let Some(element) = ancestor.downcast::<Element>() else {
                continue;
            };
            if !element.style_without_reflow().is_some_and(|s| {
                *s.get_box().get_content_visibility() == ContentVisibility::Hidden
                    && !s.get_box().display.is_inline_flow()
            }) {
                continue;
            }
            if self
                .forced_hidden
                .borrow_mut()
                .insert(Dom::from_ref(element))
            {
                element
                    .ensure_rare_data(no_gc)
                    .auto_visibility
                    .get_or_insert_with(Default::default)
                    .forced = true;
                element.restyle(no_gc, NodeDamage::Other);
                changed = true;
            }
        }
        changed
    }

    pub(crate) fn update(&self, doc: &Document, no_gc: &NoGC, target: Option<&Element>) -> bool {
        let mut restored = false;
        for element in self.forced_hidden.borrow_mut().drain() {
            element.ensure_rare_data(no_gc).auto_visibility = None;
            if is_auto(&element) {
                self.request();
            }
            element.restyle(no_gc, NodeDamage::Other);
            restored = true;
        }
        let mut tracked = self.targets.borrow_mut();
        if self.pending.swap(false, Ordering::Relaxed) {
            // Layout only signals discovery. Resolve new elements from the live
            // tree here so a DOM address never escapes the layout lifetime.
            for node in doc
                .upcast::<Node>()
                .traverse_preorder_unrooted(no_gc, ShadowIncluding::Yes)
            {
                let Some(element) = node.downcast::<Element>() else {
                    continue;
                };
                if !is_auto(element) {
                    continue;
                }
                element
                    .ensure_rare_data(no_gc)
                    .auto_visibility
                    .get_or_insert_with(Default::default);
                tracked.insert(Dom::from_ref(element));
            }
        }
        let viewport = doc.window().viewport_details().size;
        // A look-ahead of one viewport prevents blank frames on short scrolls.
        let (width, height) = (viewport.width, viewport.height);
        let mut any_skipped = false;
        let mut changed = restored;
        let mut changes = self.changes.borrow_mut();
        let schedule = changes.is_empty();
        tracked.retain(|entry| {
            let element = DomRoot::from_ref(&**entry);
            let node = element.upcast::<Node>();
            if &*node.owner_doc() != doc {
                return false;
            }
            if !node.is_connected() || !is_auto(&element) {
                element.ensure_rare_data(no_gc).auto_visibility = None;
                return false;
            }
            let Some(rect) = node.border_box_without_reflow() else {
                any_skipped |= element.is_auto_skipped();
                return true;
            };
            let distant = rect.max_y().to_f32_px() < -height
                || rect.origin.y.to_f32_px() > 2.0 * height
                || rect.max_x().to_f32_px() < -width
                || rect.origin.x.to_f32_px() > 2.0 * width;
            let skipped = distant
                && !element.focus_within_state()
                && !node.get_flag(NodeFlags::OVERLAPS_DOCUMENT_SELECTION)
                && !doc.overlay_handler().is_in_the_top_layer(&element)
                && !target.is_some_and(|target| {
                    node.is_shadow_including_inclusive_ancestor_of(target.upcast())
                });
            let mut state = element
                .rare_data()
                .as_ref()
                .and_then(|d| d.auto_visibility.as_deref())
                .copied()
                .unwrap_or_default();
            if !skipped && !state.skipped {
                if let Some(content) =
                    doc.window()
                        .box_area_query_without_reflow(node, BoxAreaType::Content, true)
                {
                    state.remembered = Some((
                        content.size.width.to_f32_px(),
                        content.size.height.to_f32_px(),
                    ));
                }
            }
            if !state.initialized || state.skipped != skipped {
                changes.push((Dom::from_ref(&*element), skipped));
            }
            let rebuild = state.forced || skipped != state.skipped;
            state.initialized = true;
            state.skipped = skipped;
            state.forced = false;
            any_skipped |= skipped;
            **element
                .ensure_rare_data(no_gc)
                .auto_visibility
                .get_or_insert_with(Default::default) = state;
            if rebuild {
                element.restyle(no_gc, NodeDamage::Other);
                changed = true;
            }
            true
        });
        self.has_skipped.set(any_skipped);
        if schedule && !changes.is_empty() {
            let document = Trusted::new(doc);
            doc.owner_global()
                .task_manager()
                .dom_manipulation_task_source()
                .queue(task!(notify_content_visibility: move |cx|{
                    let doc=document.root();
                    doc.auto_visibility().dispatch(cx,&doc);
                }));
        }
        changed
    }

    fn dispatch(&self, cx: &mut JSContext, doc: &Document) {
        // Event handlers can detach later targets and trigger GC.
        let pending: Vec<_> = self
            .changes
            .take()
            .into_iter()
            .map(|(entry, skipped)| (DomRoot::from_ref(&*entry), skipped))
            .collect();
        for (element, skipped) in pending {
            let node = element.upcast::<Node>();
            if node.is_connected() && &*node.owner_doc() == doc && is_auto(&element) {
                ContentVisibilityAutoStateChangeEvent::notify(
                    cx,
                    doc.window(),
                    element.upcast::<EventTarget>(),
                    skipped,
                );
            }
        }
    }
}

fn is_auto(element: &Element) -> bool {
    element.style_without_reflow().is_some_and(|style| {
        *style.get_box().get_content_visibility() == ContentVisibility::Auto
            && !style.get_box().get_display().is_none()
            && !style.get_box().get_display().is_contents()
            && !style.get_box().display.is_inline_flow()
    })
}
