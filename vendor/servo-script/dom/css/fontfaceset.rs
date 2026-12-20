/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::cell::Cell;
use std::cmp::Reverse;
use std::ptr;
use std::rc::Rc;
use std::sync::atomic::Ordering;

use cssparser::{Parser, UnicodeRange};
use dom_struct::dom_struct;
use fonts::{FontFaceRuleInfo, FontMatchDistance, ScriptFont, stylesheet_face_distance};
use js::context::JSContext;
use js::rust::HandleObject;
use layout_api::{QueryMsg, ReflowGoal};
use rustc_hash::FxHashSet;
use script_bindings::cell::DomRefCell;
use script_bindings::codegen::GenericBindings::FontFaceBinding::{
    FontFaceLoadStatus, FontFaceMethods,
};
use script_bindings::like::Setlike;
use script_bindings::reflector::reflect_weak_referenceable_dom_object_with_proto;
use servo_arc::Arc as ServoArc;
use style::font_face::FamilyName;
use style::properties::shorthands::font;
use style::stylesheets::{CssRuleType, UrlExtraData};
use style::values::computed::font::{FontFamilyList, SingleFontFamily};
use style::values::specified::font as specified_font;
use style_traits::ParsingMode;
use stylo_atoms::Atom;

use crate::css::css::{
    FontAttributes, parser_context_for_document, parser_context_for_worker, resolve_font_attributes,
};
use crate::dom::bindings::codegen::Bindings::FontFaceSetBinding::{
    FontFaceSetLoadStatus, FontFaceSetMethods,
};
use crate::dom::bindings::codegen::Bindings::WindowBinding::WindowMethods;
use crate::dom::bindings::error::{Error, Fallible};
use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::refcounted::{Trusted, TrustedPromise};
use crate::dom::bindings::reflector::DomGlobal;
use crate::dom::bindings::root::{Dom, DomRoot};
use crate::dom::bindings::str::DOMString;
use crate::dom::css::fontfacesetloadevent::FontFaceSetLoadEvent;
use crate::dom::event::Event;
use crate::dom::eventtarget::EventTarget;
use crate::dom::fontface::FontFace;
use crate::dom::globalscope::GlobalScope;
use crate::dom::promise::{Promise, RootedPromise, TracedPromise, wait_for_all_promise};
use crate::dom::window::Window;
use crate::dom::workerglobalscope::WorkerGlobalScope;
use crate::realms::enter_auto_realm;

/// <https://drafts.csswg.org/css-font-loading/#FontFaceSet-interface>
#[dom_struct]
pub(crate) struct FontFaceSet {
    target: EventTarget,

    /// <https://drafts.csswg.org/css-font-loading/#dom-fontfaceset-readypromise-slot>
    promise: DomRefCell<TracedPromise>,

    set_entries: DomRefCell<Vec<Dom<FontFace>>>,

    /// <https://drafts.csswg.org/css-font-loading/#dom-fontfaceset-status>
    status: Cell<FontFaceSetLoadStatus>,

    /// <https://drafts.csswg.org/css-font-loading/#dom-fontfaceset-loadingfonts-slot>
    loading_fonts: DomRefCell<Vec<Dom<FontFace>>>,

    /// <https://drafts.csswg.org/css-font-loading/#dom-fontfaceset-loadedfonts-slot>
    loaded_fonts: DomRefCell<Vec<Dom<FontFace>>>,

    /// <https://drafts.csswg.org/css-font-loading/#dom-fontfaceset-failedfonts-slot>
    failed_fonts: DomRefCell<Vec<Dom<FontFace>>>,
}

impl FontFaceSet {
    fn new_inherited(promise: &RootedPromise) -> Self {
        FontFaceSet {
            target: EventTarget::new_inherited(),
            promise: DomRefCell::new(promise.to_traced()),
            set_entries: Default::default(),
            // The environment may keep ready pending without a font
            // request. Only an actual load starts an event cycle.
            status: Cell::new(FontFaceSetLoadStatus::Loaded),
            loading_fonts: Default::default(),
            loaded_fonts: Default::default(),
            failed_fonts: Default::default(),
        }
    }

    pub(crate) fn new(
        cx: &mut JSContext,
        global: &GlobalScope,
        proto: Option<HandleObject>,
    ) -> DomRoot<Self> {
        let promise = Promise::new(cx, global);
        reflect_weak_referenceable_dom_object_with_proto(
            cx,
            Rc::new(FontFaceSet::new_inherited(&promise)),
            global,
            proto,
        )
    }

    pub(super) fn handle_font_face_status_changed(&self, cx: &mut JSContext, font_face: &FontFace) {
        match font_face.Status() {
            FontFaceLoadStatus::Loading => {
                self.switch_to_loading(cx);
                // Append font face to the FontFaceSet’s [[LoadingFonts]] list.
                self.loading_fonts
                    .safe_borrow_mut(cx.no_gc())
                    .push(Dom::from_ref(font_face));
            },
            FontFaceLoadStatus::Loaded => {
                // Add font face to the FontFaceSet’s [[LoadedFonts]] list.
                // Remove font face from the FontFaceSet’s [[LoadingFonts]] list.
                //
                // The font may not be in [[LoadingFonts]] if it was already loaded when it was
                // added to this set, or if it was deleted from this set while loading. In those
                // cases it did not finish loading as part of this set, so it is not reported.
                if self.remove_from_loading_fonts(cx, font_face) {
                    self.loaded_fonts
                        .safe_borrow_mut(cx.no_gc())
                        .push(Dom::from_ref(font_face));
                }

                let template = font_face
                    .template()
                    .expect("A loaded web font should have a template");
                let global = self.global();
                global.font_context().register_script_font(&template);
                match global.downcast::<Window>() {
                    Some(window) => window.Document().dirty_all_nodes(cx.no_gc()),
                    None => self.maybe_switch_worker_set_to_loaded(cx),
                }
            },
            FontFaceLoadStatus::Error => {
                // Add font face to the FontFaceSet’s [[FailedFonts]] list.
                // Remove font face from the FontFaceSet’s [[LoadingFonts]] list.
                //
                // See the comment in the `Loaded` case above for why the font may not be there.
                if self.remove_from_loading_fonts(cx, font_face) {
                    self.failed_fonts
                        .safe_borrow_mut(cx.no_gc())
                        .push(Dom::from_ref(font_face));
                }
                self.maybe_switch_worker_set_to_loaded(cx);
            },
            _ => {},
        }
    }

    /// Removes a face from the [[LoadingFonts]] list, returning true if it was in the list.
    fn remove_from_loading_fonts(&self, cx: &mut JSContext, target: &FontFace) -> bool {
        let mut loading_fonts = self.loading_fonts.safe_borrow_mut(cx.no_gc());
        let Some(index) = loading_fonts.iter().position(|face| &**face == target) else {
            return false;
        };
        loading_fonts.remove(index);
        true
    }

    /// Workers are never pending on the environment, so their font face set switches to
    /// loaded as soon as none of its fonts are loading. For documents this is done by
    /// `Document::maybe_fulfill_font_ready_promise`.
    ///
    /// <https://drafts.csswg.org/css-font-loading/#switch-the-fontfaceset-to-loaded>
    pub(crate) fn maybe_switch_worker_set_to_loaded(&self, cx: &mut JSContext) {
        if !self.global().is::<WorkerGlobalScope>() {
            return;
        }
        let any_loading = self
            .set_entries
            .borrow()
            .iter()
            .any(|font_face| font_face.Status() == FontFaceLoadStatus::Loading);
        if !any_loading {
            self.fulfill_ready_promise_if_needed(cx);
        }
    }

    fn css_order(face: &Dom<FontFace>) -> Reverse<Option<usize>> {
        Reverse(face.css_font_face_rule().as_ref().map(|rule| {
            rule.cascade_index.load(Ordering::Relaxed)
        }))
    }

    /// Cascade indices can be reassigned by a stylesheet update. Always
    /// verify the rule identity before notifying a DOM face.
    fn connected_face(
        entries: &[Dom<FontFace>],
        rule: &ServoArc<FontFaceRuleInfo>,
    ) -> Option<DomRoot<FontFace>> {
        let key = Reverse(Some(rule.cascade_index.load(Ordering::Relaxed)));
        let candidate = entries.binary_search_by_key(&key, Self::css_order)
            .ok()
            .and_then(|index| entries.get(index))
            .filter(|face| face.is_connected_to_font_face_rule(rule));
        // A script re-entering during a sheet update may observe a set
        // before its order is synchronized.
        candidate.or_else(|| entries.iter().find(|face| {
            face.is_connected_to_font_face_rule(rule)
        })).map(|face| face.as_rooted())
    }

    pub(crate) fn start_requested_stylesheet_loads(&self, cx: &mut JSContext) {
        let requests = self.global().font_context().take_stylesheet_font_requests();
        if requests.is_empty() {
            return;
        }
        let entries = self.set_entries.borrow();
        let targets: Vec<_> = requests.into_iter()
            .filter_map(|rule| Self::connected_face(&entries, &rule))
            .collect();
        drop(entries);
        for face in targets {
            let _ = face.Load(cx);
        }
    }

    /// Respond to CSS loads after layout has registered the matching DOM objects.
    /// Snapshot the targets before resolving promises so no borrow spans script.
    pub(crate) fn complete_stylesheet_loads(&self, cx: &mut JSContext) {
        let results = self.global().font_context().take_stylesheet_font_completions();
        if results.is_empty() {
            return;
        }
        let entries = self.set_entries.borrow();
        let targets: Vec<_> = results
            .into_iter()
            .filter_map(|(rule, result)| {
                Self::connected_face(&entries, &rule).map(|face| (face, result))
            })
            .collect();
        drop(entries);
        for (face, result) in targets {
            let list = if result.is_some() {
                &self.loaded_fonts
            } else {
                &self.failed_fonts
            };
            list.safe_borrow_mut(cx.no_gc()).push(Dom::from_ref(&face));
            face.complete_stylesheet_load(cx, result);
        }
    }

    /// Fulfill the font ready promise, returning true if it was not already fulfilled beforehand.
    pub(crate) fn fulfill_ready_promise_if_needed(&self, cx: &mut JSContext) -> bool {
        // A synchronous failure can unblock ready before its notification arrives.
        self.complete_stylesheet_loads(cx);
        let promise = self.promise.borrow().root(cx);
        if promise.is_fulfilled() {
            return false;
        }

        // <https://drafts.csswg.org/css-font-loading/#switch-the-fontfaceset-to-loaded>
        // Steps 3 and 4. Initial environment readiness is independent
        // of font downloads. Do not synthesize an empty loadingdone.
        let previous = self.status.replace(FontFaceSetLoadStatus::Loaded);
        promise.resolve_native(cx, self);
        if previous == FontFaceSetLoadStatus::Loaded {
            return true;
        }

        // Step 5. Queue a task to perform the following steps synchronously:
        let trusted_this = Trusted::new(self);
        self.global()
            .task_manager()
            .font_loading_task_source()
            .queue(task!(fire_font_set_loadingdone_event: move |cx| {
                let this = trusted_this.root();

                // Step 5.1. Let loaded fonts be the (possibly empty) contents of font face set’s
                // [[LoadedFonts]] slot.
                // Step 5.2. Let failed fonts be the (possibly empty) contents of font face set’s
                // [[FailedFonts]] slot.
                // Step 5.3. Reset the [[LoadedFonts]] and [[FailedFonts]] slots to empty lists.
                let loaded_fonts: Vec<DomRoot<FontFace>> = this
                    .loaded_fonts
                    .safe_borrow_mut(cx.no_gc())
                    .drain(..)
                    .map(|font_face| font_face.as_rooted())
                    .collect();
                let failed_fonts: Vec<DomRoot<FontFace>> = this
                    .failed_fonts
                    .safe_borrow_mut(cx.no_gc())
                    .drain(..)
                    .map(|font_face| font_face.as_rooted())
                    .collect();

                // Step 5.4. Fire a font load event named loadingdone at font face set with loaded fonts.
                this.fire_font_load_event(cx, Atom::from("loadingdone"), &loaded_fonts);

                // Step 5.5. If font face set’s failed fonts is non-empty, fire a font load event
                // named loadingerror at font face set with failed fonts.
                if !failed_fonts.is_empty() {
                    this.fire_font_load_event(cx, Atom::from("loadingerror"), &failed_fonts);
                }
            }));

        true
    }

    pub(crate) fn waiting_to_fullfill_promise(&self) -> bool {
        !self.promise.borrow().is_fulfilled()
    }

    fn unregister_fonts(&self, cx: &mut JSContext, fonts: &[ScriptFont]) {
        let global = self.global();
        if global.font_context().unregister_script_fonts(fonts) &&
            let Some(window) = global.downcast::<Window>()
        {
            window.Document().dirty_all_nodes(cx.no_gc());
        }
    }

    fn contains_face(&self, target: &FontFace) -> bool {
        self.set_entries
            .borrow()
            .iter()
            .any(|face| &**face == target)
    }

    /// Removes a face from the set's set entries.
    fn delete_face(&self, target: &FontFace) -> bool {
        let mut set_entries = self.set_entries.borrow_mut();
        let Some(index) = set_entries.iter().position(|face| &**face == target) else {
            return false;
        };
        set_entries.remove(index);
        true
    }

    /// <https://drafts.csswg.org/css-font-loading/#switch-the-fontfaceset-to-loading>
    pub(super) fn switch_to_loading(&self, cx: &mut JSContext) {
        // CSS and script requests can overlap. Both sources contribute
        // to a single cycle, independent of which one started first.
        if self.status.replace(FontFaceSetLoadStatus::Loading) == FontFaceSetLoadStatus::Loading {
            return;
        }

        // Step 3. If font face set’s [[ReadyPromise]] slot currently holds a fulfilled
        // promise, replace it with a fresh pending promise.
        if self.promise.borrow().is_fulfilled() {
            let promise = Promise::new(cx, &self.global());
            *self.promise.safe_borrow_mut(cx.no_gc()) = promise.to_traced()
        }

        // Step 4. Queue a task to fire a font load event named loading at font face set.
        let trusted_this = Trusted::new(self);
        self.global()
            .task_manager()
            .font_loading_task_source()
            .queue(task!(fire_font_set_loading_event: move |cx| {
                let this = trusted_this.root();
                this.fire_font_load_event(cx, Atom::from("loading"), &[]);
            }));
    }

    /// <https://drafts.csswg.org/css-font-loading/#fire-a-font-load-event>
    fn fire_font_load_event(
        &self,
        cx: &mut JSContext,
        event_name: Atom,
        font_faces: &[DomRoot<FontFace>],
    ) {
        // The fontfaces attribute is initialized to the given list of FontFace objects,
        // filtered to only those contained in the FontFaceSet.
        let font_faces: Vec<DomRoot<FontFace>> = font_faces
            .iter()
            .filter(|font_face| self.contains_face(font_face))
            .cloned()
            .collect();

        let event = FontFaceSetLoadEvent::new(cx, &self.global(), event_name, &font_faces);
        event.upcast::<Event>().fire(cx, self.upcast());
    }

    /// Runs the CSS cascade to ensure that new `@font-face` rules have
    /// an entry in this set.
    fn flush_author_font_set(&self, cx: &mut JSContext) {
        // FIXME: Use a new sort of ReflowGoal that only runs the CSS cascade without
        //        building a new box tree or running any sort of layout really.
        //        We query for the box area here, but we're not interested in the result.
        // Workers have no stylesheets, so there is nothing to flush for them.
        if let Some(window) = DomRoot::downcast::<Window>(self.global()) {
            let document = window.Document();
            if document.stylesheets_changed_since_last_reflow() {
                window.reflow(cx, ReflowGoal::LayoutQuery(QueryMsg::BoxArea));
            }
        }
    }

    /// <https://drafts.csswg.org/css-font-loading/#font-face-set-entries>
    /// CSS-connected faces precede script faces in stylesheet order. The
    /// cascade numbers rules from highest to lowest precedence, so reverse
    /// those indices. Stable sorting preserves insertion order for scripts.
    pub(crate) fn sync_css_order(&self, cx: &mut JSContext) {
        self.set_entries.safe_borrow_mut(cx.no_gc()).sort_by_key(Self::css_order);
    }

    /// Marks the entries corresponding to removed `@font-face` rules as not [css-connected].
    ///
    /// [css-connected]: https://drafts.csswg.org/css-font-loading/#css-connected
    pub(crate) fn notify_font_face_rules_removed(
        &self,
        cx: &mut JSContext,
        removed_font_face_rules: &[ServoArc<FontFaceRuleInfo>],
    ) {
        // Compare pointer identity just as ServoArc::ptr_eq does. The
        // removed rules stay alive for this pass. Index only larger batches
        // to keep single-rule changes allocation-free.
        let rule_ids = (removed_font_face_rules.len() > 8).then(|| {
            removed_font_face_rules.iter()
                .map(|rule| ptr::from_ref(&**rule))
                .collect::<FxHashSet<_>>()
        });
        let removed: Vec<_> = self
            .set_entries
            .safe_borrow_mut(cx.no_gc())
            .extract_if(.., |face| {
                if let Some(ids) = &rule_ids {
                    return face.css_font_face_rule().as_deref().is_some_and(|rule| {
                        ids.contains(&ptr::from_ref(rule))
                    });
                }
                removed_font_face_rules.iter().any(|rule| {
                    face.is_connected_to_font_face_rule(rule)
                })
            })
            .map(|face| face.as_rooted())
            .collect();
        // https://drafts.csswg.org/css-font-loading/#font-face-css-connection
        // Re-adding a rule must create a fresh CSS-connected FontFace.
        for face in removed {
            face.disconnect_from_css(cx);
        }
    }

    /// Uses the font matching rules to select font faces within `self` that can be used to
    /// render the provided text.
    ///
    /// This is used to implement Step 6 of
    /// <https://drafts.csswg.org/css-font-loading/#find-the-matching-font-faces>.
    fn query_fonts(
        &self,
        global: &GlobalScope,
        target_family: &FamilyName,
        attributes: &FontAttributes,
        sample_text: &str,
    ) -> Vec<DomRoot<FontFace>> {
        let mut matching_fonts = Vec::new();
        if sample_text.is_empty() {
            return matching_fonts;
        }

        let mut best = FontMatchDistance::MAX;
        for font in self.set_entries.borrow().iter() {
            // Stylesheet faces already have parsed descriptors. For a script
            // face use the same descriptor parser as FontFace.load().
            let rule = font.css_font_face_rule();
            let parsed;
            let descriptors = if let Some(rule) = rule.as_ref() {
                &rule.descriptors
            } else {
                let Ok(script_rule) = font.font_face_rule(global) else {
                    continue;
                };
                parsed = script_rule;
                &parsed.descriptors
            };
            let Some(family) = descriptors.font_family.as_ref() else {
                continue;
            };
            // Quoting changes the syntax, not the family name.
            if !family.name.eq_ignore_ascii_case(&target_family.name) &&
                (family.name.is_ascii() && target_family.name.is_ascii() ||
                    family.name.to_lowercase() != target_family.name.to_lowercase())
            {
                continue;
            }

            // Step 6 selects the style before step 8 filters each face's
            // character coverage. A missing glyph falls back to another
            // family, never a worse variant of this one.
            let distance = stylesheet_face_distance(
                descriptors,
                attributes.width,
                attributes.style,
                attributes.weight,
            );
            if distance > best {
                continue;
            }
            if distance < best {
                best = distance;
                matching_fonts.clear();
            }
            if descriptors.unicode_range.as_ref().is_some_and(|ranges| {
                !any_character_in_any_unicode_range(sample_text, ranges)
            }) {
                continue;
            }

            matching_fonts.push(font.as_rooted());
        }

        matching_fonts
    }

    /// <https://drafts.csswg.org/css-font-loading/#find-the-matching-font-faces>
    fn find_the_matching_font_faces(
        &self,
        global: &GlobalScope,
        font: &str,
        sample_text: &str,
    ) -> Result<Vec<DomRoot<FontFace>>, FontQuerySyntaxError> {
        // Step 1. (Parse "font") and Step 2. (Unpack font shorthand) are implemented
        // in FontQueryParameters::parse.
        let parameters = FontQueryParameters::parse(global, font)?;

        // Step 2. If text was not explicitly provided, let it be a string containing a
        // single space character (U+0020 SPACE).
        // Note: "text" is not optional in our implementation yet.

        // Step 4. Let available font faces be the available font faces within source.
        // If the allow system fonts flag is specified, add all system fonts to available font faces.

        // Step 5. Let matched font faces initially be an empty list.
        let mut matched_faces = vec![];

        // Step 6. For each family in font family list, use the font matching rules to select the font faces
        // from available font faces that match the font style, and add them to matched font faces.
        // The use of the unicodeRange attribute means that this may be more than just a single font face.
        // Step 7. If matched font faces is empty, set the found faces flag to false. Otherwise, set it to true.
        // Note We don't need this yet.
        // Step 8. For each font face in matched font faces, if its defined unicode-range does not include the
        // codepoint of at least one character in text, remove it from the list.
        for family in parameters.families.list.iter() {
            let SingleFontFamily::FamilyName(target_family) = family else {
                continue; // Skip generic font faces
            };

            matched_faces.extend(self.query_fonts(
                global,
                target_family,
                &parameters.attributes,
                sample_text,
            ));
        }

        // Step 9. Return matched font faces and the found faces flag.
        Ok(matched_faces)
    }
}

impl FontFaceSetMethods<crate::DomTypeHolder> for FontFaceSet {
    /// <https://drafts.csswg.org/css-font-loading/#dom-fontfaceset-ready>
    fn Ready(&self, cx: &mut JSContext) -> RootedPromise {
        if self.promise.borrow().is_fulfilled() {
            // There may be pending style changes that cause new web fonts to start loading,
            // re-initializing document.fonts.ready.
            self.flush_author_font_set(cx);
            self.start_requested_stylesheet_loads(cx);
        }
        self.promise.borrow().root(cx)
    }

    /// <https://drafts.csswg.org/css-font-loading/#dom-fontfaceset-status>
    fn Status(&self) -> FontFaceSetLoadStatus {
        self.status.get()
    }

    // <https://drafts.csswg.org/css-font-loading/#dom-fontfaceset-onloading>
    event_handler!(loading, GetOnloading, SetOnloading);

    // <https://drafts.csswg.org/css-font-loading/#dom-fontfaceset-onloadingdone>
    event_handler!(loadingdone, GetOnloadingdone, SetOnloadingdone);

    // <https://drafts.csswg.org/css-font-loading/#dom-fontfaceset-onloadingerror>
    event_handler!(loadingerror, GetOnloadingerror, SetOnloadingerror);

    /// <https://drafts.csswg.org/css-font-loading/#dom-fontfaceset-add>
    fn Add(&self, cx: &mut JSContext, font_face: &FontFace) -> Fallible<DomRoot<FontFaceSet>> {
        // Step 1. If font is already in the FontFaceSet’s set entries,
        // skip to the last step of this algorithm immediately.
        if self.contains_face(font_face) {
            return Ok(DomRoot::from_ref(self));
        }

        // Step 2. If font is CSS-connected, throw an InvalidModificationError
        // exception and exit this algorithm immediately.
        if font_face.is_css_connected() {
            return Err(Error::InvalidModification(Some(
                "Cannot add CSS-connected FontFace to FontFaceSet".to_owned(),
            )));
        }

        // Step 3. Add the font argument to the FontFaceSet’s set entries.
        self.set_entries
            .safe_borrow_mut(cx.no_gc())
            .push(Dom::from_ref(font_face));
        font_face.associate_with(self);

        // Step 4. If font’s status attribute is "loading":
        // Step 4.1 If the FontFaceSet’s [[LoadingFonts]] list is empty, switch the FontFaceSet to loading.
        // Step 4.2 Append font to the FontFaceSet’s [[LoadingFonts]] list.
        self.handle_font_face_status_changed(cx, font_face);

        // Step 5. Return the FontFaceSet.
        Ok(DomRoot::from_ref(self))
    }

    /// <https://drafts.csswg.org/css-font-loading/#dom-fontfaceset-delete>
    fn Delete(&self, cx: &mut JSContext, to_delete: &FontFace) -> bool {
        // Step 1. If font is CSS-connected, return false and exit this algorithm immediately.
        if to_delete.is_css_connected() {
            return false;
        }

        // Step 2. Let deleted be the result of removing font from the FontFaceSet’s set entries.
        if !self.delete_face(to_delete) {
            return false;
        }
        if let Some(template) = to_delete.disassociate_from(self) {
            self.unregister_fonts(cx, &[template]);
        }

        // Step 3. If font is present in the FontFaceSet’s [[LoadedFonts]], or [[FailedFonts]] lists, remove it.
        self.loaded_fonts
            .safe_borrow_mut(cx.no_gc())
            .retain(|face| &**face != to_delete);
        self.failed_fonts
            .safe_borrow_mut(cx.no_gc())
            .retain(|face| &**face != to_delete);

        // Step 4. If font is present in the FontFaceSet’s [[LoadingFonts]] list, remove it. If font was the last
        // item in that list (and so the list is now empty), switch the FontFaceSet to loaded.
        let was_loading = self.remove_from_loading_fonts(cx, to_delete);
        let now_empty = self.loading_fonts.borrow().is_empty();
        if was_loading && now_empty {
            self.maybe_switch_worker_set_to_loaded(cx);
        }

        // Step 5. Return deleted.
        true
    }

    /// <https://drafts.csswg.org/css-font-loading/#dom-fontfaceset-clear>
    fn Clear(&self, cx: &mut JSContext) {
        self.flush_author_font_set(cx);

        // Step 1. Remove all non-CSS-connected items from the FontFaceSet’s set entries,
        // its [[LoadedFonts]] list, and its [[FailedFonts]] list.
        let mut removed = Vec::new();
        self.set_entries.safe_borrow_mut(cx.no_gc()).retain(|face| {
            if face.is_css_connected() {
                return true;
            }
            if let Some(template) = face.disassociate_from(self) {
                removed.push(template);
            }
            false
        });
        self.unregister_fonts(cx, &removed);
        for list in [&self.loaded_fonts, &self.failed_fonts] {
            list.safe_borrow_mut(cx.no_gc())
                .retain(|face| face.is_css_connected());
        }

        // Step 2. If the FontFaceSet’s [[LoadingFonts]] list is non-empty, remove all items from it,
        // then switch the FontFaceSet to loaded.
        let was_loading = !self.loading_fonts.borrow().is_empty();
        if was_loading {
            self.loading_fonts.safe_borrow_mut(cx.no_gc()).clear();
            self.maybe_switch_worker_set_to_loaded(cx);
        }
    }

    /// <https://drafts.csswg.org/css-font-loading/#dom-fontfaceset-load>
    fn Load(&self, cx: &mut JSContext, font: DOMString, text: DOMString) -> RootedPromise {
        // Step 1. Let font face set be the FontFaceSet object this method was called on. Let
        // promise be a newly-created promise object.
        let load_promise = Promise::new(cx, &self.global());

        // Step 4. Queue a task to run the following steps synchronously:
        let trusted_this = Trusted::new(self);
        let trusted_load_promise = TrustedPromise::from(&load_promise);
        let font = font.to_string();
        let text = text.to_string();
        self.global()
            .task_manager()
            .font_loading_task_source()
            .queue(task!(resolve_font_face_set_load_task: move |cx| {
                let load_promise = trusted_load_promise.root(cx);
                let this = trusted_this.root();

                // Step 3. Find the matching font faces from font face set using the font and text
                // arguments passed to the function, and let font face list be the return value (ignoring
                // the found faces flag). If a syntax error was returned, reject promise with a SyntaxError
                // exception and terminate these steps.
                this.flush_author_font_set(cx);
                let global = this.global();
                let Ok(font_face_objects) = this.find_the_matching_font_faces(&global, &font, &text) else {
                    load_promise.reject_error(cx, Error::Syntax(Some("Failed to parse font query".into())));
                    return;
                };

                // Steps 4.1 and 4.2. Load only the matching faces, preserving
                // their order and propagating the first rejection.
                let promises = font_face_objects.iter().map(|face| face.Load(cx)).collect();
                let mut realm = enter_auto_realm(cx, &*global);
                let all = wait_for_all_promise(&mut realm.current_realm(), &global, promises);
                drop(realm);
                load_promise.resolve_native(cx, &all);
            }));

        // Step 2. Return promise. Complete the rest of these steps asynchronously.
        load_promise
    }

    /// <https://drafts.csswg.org/css-font-loading/#dom-fontfaceset-check>
    fn Check(&self, cx: &mut JSContext, font: DOMString, text: DOMString) -> Fallible<bool> {
        self.flush_author_font_set(cx);
        let matches = self
            .find_the_matching_font_faces(&self.global(), &font.str(), &text.str())
            .map_err(|_| Error::Syntax(Some("Failed to parse font query".into())))?;
        // No download can be triggered by system fallback or a missing family.
        // This does not query the user's installed fonts.
        Ok(matches.iter().all(|face| face.Status() == FontFaceLoadStatus::Loaded))
    }

    /// <https://drafts.csswg.org/css-font-loading/#fontfaceset-interface>
    fn Size(&self, cx: &mut JSContext) -> u32 {
        self.size(cx)
    }
}

impl Setlike for FontFaceSet {
    type Key = DomRoot<FontFace>;

    #[inline(always)]
    fn get_index(&self, cx: &mut JSContext, index: u32) -> Option<Self::Key> {
        self.flush_author_font_set(cx);
        self.set_entries
            .borrow()
            .get(index as usize)
            .map(|face| face.as_rooted())
    }

    #[inline(always)]
    fn size(&self, cx: &mut JSContext) -> u32 {
        self.flush_author_font_set(cx);
        self.set_entries.borrow().len() as u32
    }

    #[inline(always)]
    fn add(&self, cx: &mut JSContext, face: Self::Key) {
        self.set_entries
            .safe_borrow_mut(cx.no_gc())
            .push(face.as_traced());
    }

    #[inline(always)]
    fn has(&self, cx: &mut JSContext, target: Self::Key) -> bool {
        self.flush_author_font_set(cx);
        self.contains_face(&target)
    }

    #[inline(always)]
    fn clear(&self, cx: &mut JSContext) {
        self.flush_author_font_set(cx);
        self.set_entries.safe_borrow_mut(cx.no_gc()).clear();
    }

    #[inline(always)]
    fn delete(&self, cx: &mut JSContext, to_delete: Self::Key) -> bool {
        self.flush_author_font_set(cx);
        self.delete_face(&to_delete)
    }
}

/// Represents a parsed query for [`FontFaceSet::load`] and [`FontFaceSet::check`].
///
/// [`FontFaceSet::load`]: https://drafts.csswg.org/css-font-loading/#dom-fontfaceset-load
/// [`FontFaceSet::check`]: https://drafts.csswg.org/css-font-loading/#dom-fontfaceset-check
struct FontQueryParameters {
    families: FontFamilyList,
    attributes: FontAttributes,
}

/// Returned from <https://drafts.csswg.org/css-font-loading/#find-the-matching-font-faces> to indicate failure.
struct FontQuerySyntaxError;

impl FontQueryParameters {
    /// Implements Steps 1 and 3 of <https://drafts.csswg.org/css-font-loading/#find-the-matching-font-faces>.
    fn parse(global: &GlobalScope, font: &str) -> Result<Self, FontQuerySyntaxError> {
        // Step 1. Parse font using the CSS value syntax of the font property.
        // If a syntax error occurs, return a syntax error.
        // If the parsed value is a CSS-wide keyword, return a syntax error.
        // Absolutize all relative lengths against the initial values of the corresponding properties.
        // (For example, a relative font weight like bolder is evaluated against the initial value normal.)
        // Step 3. Let font family list be the list of font families parsed from font,
        // and font style be the other font style attributes parsed from font.
        let font_family;

        let document = global.downcast::<Window>().map(|window| window.Document());
        let urlextradata = UrlExtraData(global.api_base_url().get_arc());
        let parser_context = match &document {
            Some(document) => parser_context_for_document(
                document,
                CssRuleType::FontFace,
                ParsingMode::DEFAULT,
                &urlextradata,
            ),
            None => parser_context_for_worker(
                CssRuleType::FontFace,
                ParsingMode::DEFAULT,
                &urlextradata,
                None,
            ),
        };

        let mut parser = Parser::new(font);
        let Ok(font_shorthand) =
            parser.parse_entirely(|parser| font::parse_value(&parser_context, parser))
        else {
            return Err(FontQuerySyntaxError);
        };

        match font_shorthand.font_family {
            specified_font::FontFamily::Values(family_list) => font_family = family_list,
            specified_font::FontFamily::System(role) => font_family = role.font_family().families,
        }

        let attributes = resolve_font_attributes(
            font_shorthand.font_weight,
            font_shorthand.font_style,
            font_shorthand.font_width,
        )
        .ok_or(FontQuerySyntaxError)?;
        Ok(Self {
            families: font_family,
            attributes,
        })
    }
}

fn any_character_in_any_unicode_range(text: &str, unicode_ranges: &[UnicodeRange]) -> bool {
    for character in text.chars() {
        for unicode_range in unicode_ranges {
            if (unicode_range.start..=unicode_range.end).contains(&(character as u32)) {
                return true;
            }
        }
    }
    false
}
