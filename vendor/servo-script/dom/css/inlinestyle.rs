/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Shared CSS style block state and processing for inline style elements.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};

use html5ever::local_name;
use js::context::{JSContext, NoGC};
use script_bindings::cell::DomRefCell;
use script_bindings::root::Dom;
use servo_arc::Arc;
use style::media_queries::MediaList as StyleMediaList;
use style::stylesheets::{Stylesheet, StylesheetInDocument, UrlExtraData};

use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::root::{DomRoot, MutNullableDom};
use crate::dom::bindings::str::DOMString;
use crate::dom::csp::{CspReporting, InlineCheckType};
use crate::dom::css::cssstylesheet::CSSStyleSheet;
use crate::dom::css::stylesheetcontentscache::{
    StylesheetContentsCache, StylesheetContentsCacheKey,
};
use crate::dom::documentorshadowroot::StylesheetSource;
use crate::dom::element::attributes::storage::AttrRef;
use crate::dom::element::{AttributeMutation, Element, ElementCreator};
use crate::dom::medialist::MediaList;
use crate::dom::node::{Node, NodeTraits};

#[derive(JSTraceable, MallocSizeOf)]
pub(crate) struct InlineStyle {
    #[conditional_malloc_size_of]
    #[no_trace]
    stylesheet: DomRefCell<Option<Arc<Stylesheet>>>,
    #[no_trace]
    stylesheetcontents_cache_key: DomRefCell<Option<StylesheetContentsCacheKey>>,
    cssom_stylesheet: MutNullableDom<CSSStyleSheet>,
    /// <https://html.spec.whatwg.org/multipage/#a-style-sheet-that-is-blocking-scripts>
    parser_inserted: Cell<bool>,
    in_stack_of_open_elements: Cell<bool>,
    pending_loads: Cell<u32>,
    any_failed_load: Cell<bool>,
}

impl InlineStyle {
    pub(crate) fn new(creator: ElementCreator) -> Self {
        Self {
            stylesheet: DomRefCell::new(None),
            stylesheetcontents_cache_key: DomRefCell::new(None),
            cssom_stylesheet: MutNullableDom::new(None),
            parser_inserted: Cell::new(creator.is_parser_created()),
            in_stack_of_open_elements: Cell::new(creator.is_parser_created()),
            pending_loads: Cell::new(0),
            any_failed_load: Cell::new(false),
        }
    }

    pub(crate) fn children_or_connection_changed(&self, owner: &Element, cx: &mut JSContext) {
        // Parser-created elements wait until their end tag.
        if !self.in_stack_of_open_elements.get() {
            self.update_a_style_block(owner, cx);
        }
    }

    pub(crate) fn did_pop(&self, owner: &Element, cx: &mut JSContext) {
        self.in_stack_of_open_elements.set(false);
        self.update_a_style_block(owner, cx);
    }

    #[inline]
    fn create_media_list(&self, owner: &Element, mq_str: &str) -> StyleMediaList {
        MediaList::parse_media_list(mq_str, &owner.owner_window())
    }

    /// <https://html.spec.whatwg.org/multipage/#update-a-style-block>
    fn update_a_style_block(&self, owner: &Element, cx: &mut JSContext) {
        // Step 2. If element has an associated CSS style sheet, remove the CSS style sheet in question.
        self.remove_stylesheet(owner, cx.no_gc());

        // Step 3. If element is not connected, then return.
        let node = owner.upcast::<Node>();
        if !node.is_connected() {
            return;
        }
        assert!(
            node.is_in_a_document_tree() || node.is_in_a_shadow_tree(),
            "This stylesheet does not have an owner, so there's no reason to parse its contents"
        );

        // Step 4. If element's type attribute is present and its value is neither the empty string
        // nor an ASCII case-insensitive match for "text/css", then return.
        let mut type_attribute = owner.get_string_attribute(&local_name!("type"));
        type_attribute.make_ascii_lowercase();
        if !type_attribute.is_empty() && type_attribute != "text/css" {
            return;
        }

        // Step 5: If the Should element's inline behavior be blocked by Content Security Policy? algorithm
        // returns "Blocked" when executed upon the style element, "style",
        // and the style element's child text content, then return. [CSP]
        // Parse exactly the child text checked by CSP. Descendant text
        // in a nested element is not part of a style block's source.
        let data = node.child_text_content();
        let doc = owner.owner_document();
        let global = &owner.owner_global();
        if global.call_on_csp_list(|csp_list| {
            csp_list.should_elements_inline_type_behavior_be_blocked(
                cx,
                global,
                owner,
                InlineCheckType::Style,
                &data.str(),
                doc.get_current_parser_line(),
            )
        }) {
            return;
        }

        // Step 6. Create a CSS style sheet with the following properties:
        let shared_lock = node.owner_doc().style_shared_author_lock().clone();
        let mq = Arc::new(shared_lock.wrap(self.create_media_list(
            owner,
            &owner.get_string_attribute(&local_name!("media")).str(),
        )));

        // For duplicate style sheets with identical content, `StylesheetContents` can be reused
        // to avoid redundant parsing of the style sheets. Additionally, the cache hit rate of
        // stylo's `CascadeDataCache` can now be significantly improved. When shared `StylesheetContents`
        // is modified, copy-on-write will occur, see `CSSStyleSheet::will_modify`.
        let (cache_key, contents) = StylesheetContentsCache::get_or_insert_with(
            &data.str(),
            &shared_lock,
            UrlExtraData(doc.base_url().get_arc()),
            doc.quirks_mode(),
            owner,
        );

        let sheet = Arc::new(Stylesheet {
            contents: shared_lock.wrap(contents),
            shared_lock,
            media: mq,
            disabled: AtomicBool::new(false),
            selected: AtomicBool::new(doc.select_stylesheet(owner, false)),
        });

        // From here we differ from the spec. Since we have a cache,
        // we have two situations:
        //
        // 1. We hit the cache. No fetch ever runs, hence we don't
        // need to muddy with render-/load-blocking
        // 2. We don't hit the cache. In this scenario, we once again
        // have two sub-scenarios:
        //   a. We synchronously parse the contents without any `@import`.
        //      This means we can proceed as in situation 1
        //   b. We synchronously parse the contents and we encounter 1+
        //      `@import` rules. In that case, we do start to load urls.
        //
        // For situation 1 and 2a, we can immediately fire the load event
        // since we are done.
        if self.pending_loads.get() == 0 {
            // Step 4 of https://html.spec.whatwg.org/multipage/#the-style-element:critical-subresources
            //
            // Step 4. Queue an element task on the networking task source given element and the following steps:
            // Step 4.1. If success is true, fire an event named load at element.
            owner
                .owner_global()
                .task_manager()
                .networking_task_source()
                .queue_simple_event(owner.upcast(), atom!("load"));
        }

        // For situation 2b, we need to do more work.
        // Therefore, the following steps are actually implemented in
        // `ElementStylesheetLoader::load_with_element`.
        //
        //     Step 7. If element contributes a script-blocking style sheet,
        //     append element to its node document's script-blocking style sheet set.
        //
        //     Step 8. If element's media attribute's value matches the environment
        //     and element is potentially render-blocking, then block rendering on element.

        // Finally, update our stylesheet, regardless of which scenario we ran into
        self.set_stylesheet(owner, cx.no_gc(), sheet, cache_key);
    }

    // FIXME(emilio): This is duplicated with HTMLLinkElement::set_stylesheet.
    //
    // With the reuse of `StylesheetContent` for same stylesheet string content,
    // this function has a bit difference with `HTMLLinkElement::set_stylesheet` now.
    fn set_stylesheet(
        &self,
        owner: &Element,
        no_gc: &NoGC,
        stylesheet: Arc<Stylesheet>,
        cache_key: Option<StylesheetContentsCacheKey>,
    ) {
        *self.stylesheet.safe_borrow_mut(no_gc) = Some(stylesheet.clone());
        *self.stylesheetcontents_cache_key.safe_borrow_mut(no_gc) = cache_key;
        owner
            .stylesheet_list_owner()
            .add_owned_stylesheet(no_gc, owner, stylesheet);
    }

    pub(crate) fn will_modify_stylesheet(&self, owner: &Element, no_gc: &NoGC) {
        if let Some(stylesheet_with_owned_contents) = self.create_owned_contents_stylesheet(no_gc) {
            // Keep the live CSSOM wrapper attached. The pending mutation
            // must target the private rules, leaving other users of the
            // shared contents unchanged.
            self.remove_from_stylesheet_list(owner, no_gc);
            if let Some(cssom_stylesheet) = self.cssom_stylesheet.get() {
                let guard = stylesheet_with_owned_contents.shared_lock.read();
                cssom_stylesheet.update_style_stylesheet(&stylesheet_with_owned_contents, &guard);
            }
            self.set_stylesheet(owner, no_gc, stylesheet_with_owned_contents, None);
        }
    }

    pub(crate) fn get_stylesheet(&self) -> Option<Arc<Stylesheet>> {
        self.stylesheet.borrow().clone()
    }

    pub(crate) fn get_cssom_stylesheet(
        &self,
        owner: &Element,
        cx: &mut JSContext,
    ) -> Option<DomRoot<CSSStyleSheet>> {
        self.get_stylesheet().map(|sheet| {
            self.cssom_stylesheet.or_init(|| {
                CSSStyleSheet::new(
                    cx,
                    &owner.owner_window(),
                    Some(owner),
                    DOMString::from_static("text/css"),
                    None,
                    sheet,
                    None, // constructor_document
                )
            })
        })
    }

    fn create_owned_contents_stylesheet(&self, no_gc: &NoGC) -> Option<Arc<Stylesheet>> {
        let cache_key = self
            .stylesheetcontents_cache_key
            .safe_borrow_mut(no_gc)
            .take()?;
        if cache_key.is_uniquely_owned() {
            StylesheetContentsCache::remove(cache_key);
            return None;
        }

        let stylesheet_with_shared_contents = self.stylesheet.borrow().clone()?;
        let lock = stylesheet_with_shared_contents.shared_lock.clone();
        let guard = stylesheet_with_shared_contents.shared_lock.read();
        let stylesheet_with_owned_contents = Arc::new(Stylesheet {
            contents: lock.wrap(
                stylesheet_with_shared_contents
                    .contents(&guard)
                    .deep_clone(&lock, None, &guard),
            ),
            shared_lock: lock,
            media: stylesheet_with_shared_contents.media.clone(),
            selected: AtomicBool::new(
                stylesheet_with_shared_contents.selected.load(Ordering::Relaxed),
            ),
            disabled: AtomicBool::new(
                stylesheet_with_shared_contents
                    .disabled
                    .load(Ordering::SeqCst),
            ),
        });

        Some(stylesheet_with_owned_contents)
    }

    fn clean_stylesheet_ownership(&self, no_gc: &NoGC) {
        if let Some(cssom_stylesheet) = self.cssom_stylesheet.get() {
            // If the CSSOMs change from having an owner node to being ownerless, they may still
            // potentially modify shared stylesheets. Thus, create an new `Stylesheet` with owned
            // `StylesheetContents` to ensure that the potentially modifications are only made on
            // the owned `StylesheetContents`.
            if let Some(stylesheet) = self.create_owned_contents_stylesheet(no_gc) {
                let guard = stylesheet.shared_lock.read();
                cssom_stylesheet.update_style_stylesheet(&stylesheet, &guard);
            }
            cssom_stylesheet.set_owner_node(None);
        }
        self.cssom_stylesheet.set(None);
    }

    fn remove_stylesheet(&self, owner: &Element, no_gc: &NoGC) {
        self.clean_stylesheet_ownership(no_gc);
        self.remove_from_stylesheet_list(owner, no_gc);
    }

    fn remove_from_stylesheet_list(&self, owner: &Element, no_gc: &NoGC) {
        if let Some(s) = self.stylesheet.safe_borrow_mut(no_gc).take() {
            owner
                .stylesheet_list_owner()
                .remove_stylesheet(StylesheetSource::Element(Dom::from_ref(owner)), &s);
            let _ = self
                .stylesheetcontents_cache_key
                .safe_borrow_mut(no_gc)
                .take();
        }
    }

    pub(crate) fn attribute_mutated(
        &self,
        owner: &Element,
        cx: &mut js::context::JSContext,
        attr: AttrRef<'_>,
        mutation: AttributeMutation,
    ) {
        let node = owner.upcast::<Node>();
        if !(node.is_in_a_document_tree() || node.is_in_a_shadow_tree())
            || self.in_stack_of_open_elements.get()
        {
            return;
        }

        if attr.name() == "type" {
            if let AttributeMutation::Set(Some(old_value)) = mutation
                && **old_value == **attr.value()
            {
                return;
            }
            self.update_a_style_block(owner, cx);
        } else if attr.name() == "media"
            && let Some(ref stylesheet) = *self.stylesheet.safe_borrow_mut(cx.no_gc())
        {
            let shared_lock = node.owner_doc().style_shared_author_lock().clone();
            let mut guard = shared_lock.write();
            let media = stylesheet.media.write_with(&mut guard);
            match mutation {
                AttributeMutation::Set(_) => *media = self.create_media_list(owner, &attr.value()),
                AttributeMutation::Removed => *media = StyleMediaList::empty(),
            };
            owner.owner_document().invalidate_stylesheets(cx.no_gc());
        }
    }

    pub(crate) fn increment_pending_loads_count(&self) {
        self.pending_loads.set(self.pending_loads.get() + 1)
    }

    pub(crate) fn load_finished(&self, succeeded: bool) -> Option<bool> {
        assert!(self.pending_loads.get() > 0, "What finished?");
        if !succeeded {
            self.any_failed_load.set(true);
        }

        self.pending_loads.set(self.pending_loads.get() - 1);
        if self.pending_loads.get() != 0 {
            return None;
        }

        let any_failed = self.any_failed_load.get();
        self.any_failed_load.set(false);
        Some(any_failed)
    }

    pub(crate) fn parser_inserted(&self) -> bool {
        self.parser_inserted.get()
    }
}
