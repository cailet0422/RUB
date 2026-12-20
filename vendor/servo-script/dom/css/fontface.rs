/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::borrow::Cow;
use std::cell::{Cell, Ref, RefCell};

use cssparser::Parser;
use dom_struct::dom_struct;
use fonts::{
    FontContext, FontContextWebFontMethods, FontFaceRuleInfo, FontTemplate, LowercaseFontFamilyName,
    ScriptFont,
};
use js::context::JSContext;
use js::rust::HandleObject;
use script_bindings::cell::DomRefCell;
use script_bindings::domstring::TracedDOMString;
use script_bindings::reflector::{Reflector, reflect_dom_object_with_proto};
use script_bindings::weakref::WeakRef;
use servo_arc::Arc as ServoArc;
use style::error_reporting::ParseErrorReporter;
use style::font_face::SourceList;
use style::properties::font_face::Descriptors;
use style::stylesheets::{CssRuleType, FontFaceRule, UrlExtraData};
use style_traits::{ParsingMode, ToCss};

use crate::css::css::{parser_context_for_document_with_reporter, parser_context_for_worker};
use crate::dom::bindings::buffer_source::get_buffer_source_copy;
use crate::dom::bindings::codegen::Bindings::DocumentBinding::DocumentMethods;
use crate::dom::bindings::codegen::Bindings::FontFaceBinding::{
    FontFaceDescriptors as FontFaceInputDescriptors, FontFaceLoadStatus, FontFaceMethods,
};
use crate::dom::bindings::codegen::Bindings::WindowBinding::WindowMethods;
use crate::dom::bindings::codegen::UnionTypes;
use crate::dom::bindings::codegen::UnionTypes::StringOrArrayBufferViewOrArrayBuffer;
use crate::dom::bindings::error::{Error, ErrorResult, Fallible};
use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::refcounted::Trusted;
use crate::dom::bindings::reflector::DomGlobal;
use crate::dom::bindings::root::DomRoot;
use crate::dom::bindings::str::DOMString;
use crate::dom::css::fontfaceset::FontFaceSet;
use crate::dom::globalscope::GlobalScope;
use crate::dom::promise::{Promise, RootedPromise, TracedPromise};
use crate::dom::window::Window;

/// <https://drafts.csswg.org/css-font-loading/#fontface-interface>
#[dom_struct]
pub struct FontFace {
    reflector: Reflector,
    status: Cell<FontFaceLoadStatus>,
    family_name: DomRefCell<TracedDOMString>,

    #[no_trace = "Does not contain managed objects"]
    descriptors: DomRefCell<FontFaceDescriptors>,

    /// A face may be shared with another same-origin document. A retained
    /// face must not keep a detached frame or its font set alive.
    associated_sets: DomRefCell<Vec<WeakRef<FontFaceSet>>>,

    /// Keep the sanitized font available for subsequent script registration.
    #[no_trace = "Does not contain managed objects"]
    template: RefCell<Option<ScriptFont>>,

    #[no_trace = "Does not contain managed objects"]
    /// <https://drafts.csswg.org/css-font-loading/#m-fontface-urls-slot>
    urls: DomRefCell<Option<SourceList>>,

    /// <https://drafts.csswg.org/css-font-loading/#dom-fontface-fontstatuspromise-slot>
    font_status_promise: TracedPromise,

    /// The `@font-face` rule that this `FontFace` object is [css-connected] to, if any.
    ///
    /// [css-connected]: https://drafts.csswg.org/css-font-loading/#css-connected
    #[no_trace]
    #[conditional_malloc_size_of]
    css_font_face_rule: DomRefCell<Option<ServoArc<FontFaceRuleInfo>>>,
}

/// Given the various font face descriptors, construct the equivalent `@font-face` css rule as a
/// string and parse it using `style` crate. Returns `Err(Error::Syntax)` if parsing fails.
///
/// Due to lack of support in the `style` crate, parsing the whole `@font-face` rule is much easier
/// to implement than parsing each declaration on its own.
fn parse_font_face_descriptors(
    global: &GlobalScope,
    family_name: &TracedDOMString,
    sources: Option<&DOMString>,
    input_descriptors: &FontFaceDescriptors,
) -> Fallible<FontFaceRule> {
    let document = global.downcast::<Window>().map(|window| window.Document());
    let url_data = UrlExtraData(global.api_base_url().get_arc());
    let error_reporter = FontFaceErrorReporter {
        not_encountered_error: Cell::new(true),
    };
    let parser_context = match &document {
        Some(document) => parser_context_for_document_with_reporter(
            document,
            CssRuleType::FontFace,
            ParsingMode::DEFAULT,
            &url_data,
            &error_reporter,
        ),
        // Workers have no document, so the descriptors are parsed against the worker's URL.
        None => parser_context_for_worker(
            CssRuleType::FontFace,
            ParsingMode::DEFAULT,
            &url_data,
            Some(&error_reporter),
        ),
    };

    let FontFaceDescriptors {
        ascent_override,
        descent_override,
        display,
        feature_settings,
        line_gap_override,
        width,
        style,
        unicode_range,
        variation_settings,
        weight,
    } = input_descriptors;

    let maybe_sources = sources.map_or_else(String::new, |sources| format!("src: {sources};"));
    let font_face_rule = format!(
        r"
        ascent-override: {ascent_override};
        descent-override: {descent_override};
        font-display: {display};
        font-family: {family_name};
        font-feature-settings: {feature_settings};
        font-style: {style};
        font-variation-settings: {variation_settings};
        font-weight: {weight};
        font-width: {width};
        line-gap-override: {line_gap_override};
        unicode-range: {unicode_range};
        {maybe_sources}
    "
    );

    // TODO: Should this be the source location in the script that invoked the font face API?
    let location = cssparser::SourceLocation { line: 0, column: 0 };
    let mut parser = Parser::new(&font_face_rule);
    let parsed_font_face_rule =
        style::font_face::parse_font_face_block(&parser_context, &mut parser, location);

    // Validate the format list without reversing or cloning it. The loader
    // skips unsupported entries and pops the remaining URLs in author order.
    if let Some(sources) = &parsed_font_face_rule.descriptors.src &&
        !sources.0.iter().any(FontContext::is_supported_web_font_source)
    {
        error_reporter.not_encountered_error.set(false);
    }

    if error_reporter.not_encountered_error.get() {
        Ok(parsed_font_face_rule)
    } else {
        Err(Error::Syntax(Some(
            "Failed to parse `@font-face` descriptors".into(),
        )))
    }
}

/// CSS serializations are Rust strings. A DOMString field would register
/// a long-lived script root for every descriptor of every stylesheet face.
/// Keep default values borrowed and materialize DOM strings at the API.
#[derive(Clone, MallocSizeOf)]
pub(crate) struct FontFaceDescriptors {
    ascent_override: Cow<'static, str>,
    descent_override: Cow<'static, str>,
    display: Cow<'static, str>,
    feature_settings: Cow<'static, str>,
    line_gap_override: Cow<'static, str>,
    style: Cow<'static, str>,
    unicode_range: Cow<'static, str>,
    variation_settings: Cow<'static, str>,
    weight: Cow<'static, str>,
    width: Cow<'static, str>,
}

impl From<&FontFaceInputDescriptors> for FontFaceDescriptors {
    fn from(descriptors: &FontFaceInputDescriptors) -> Self {
        Self {
            ascent_override: descriptors.ascentOverride.to_string().into(),
            descent_override: descriptors.descentOverride.to_string().into(),
            display: descriptors.display.to_string().into(),
            feature_settings: descriptors.featureSettings.to_string().into(),
            line_gap_override: descriptors.lineGapOverride.to_string().into(),
            style: descriptors.style.to_string().into(),
            unicode_range: descriptors.unicodeRange.to_string().into(),
            variation_settings: descriptors.variationSettings.to_string().into(),
            weight: descriptors.weight.to_string().into(),
            width: descriptors
                .width
                .as_ref()
                .unwrap_or(&descriptors.stretch)
                .to_string()
                .into(),
        }
    }
}

/// Converts the descriptors of a `@font-face` rule (as defined by stylo) to
/// the IDL `FontFaceDescriptors` dictionary used by the JS interface.
fn serialize_parsed_descriptors(descriptors: &Descriptors) -> FontFaceDescriptors {
    // A CSS rule need not spell out every descriptor. Expose its defaults
    // and retain them for load() if the FontFace is later disconnected.
    fn descriptor<T: ToCss>(value: &Option<T>, default: &'static str) -> Cow<'static, str> {
        value.as_ref().map_or(Cow::Borrowed(default), |v| Cow::Owned(v.to_css_string()))
    }

    FontFaceDescriptors {
        ascent_override: descriptor(&descriptors.ascent_override, "normal"),
        descent_override: descriptor(&descriptors.descent_override, "normal"),
        display: descriptor(&descriptors.font_display, "auto"),
        feature_settings: descriptor(&descriptors.font_feature_settings, "normal"),
        line_gap_override: descriptor(&descriptors.line_gap_override, "normal"),
        style: descriptor(&descriptors.font_style, "normal"),
        unicode_range: descriptor(&descriptors.unicode_range, "U+0-10FFFF"),
        variation_settings: descriptor(&descriptors.font_variation_settings, "normal"),
        weight: descriptor(&descriptors.font_weight, "normal"),
        width: descriptor(&descriptors.font_width, "normal"),
    }
}

struct FontFaceErrorReporter {
    not_encountered_error: Cell<bool>,
}

impl ParseErrorReporter for FontFaceErrorReporter {
    fn report_error(
        &self,
        _url: &UrlExtraData,
        _location: cssparser::SourceLocation,
        _error: style::error_reporting::ContextualParseError,
    ) {
        self.not_encountered_error.set(false);
    }
}

impl FontFace {
    /// Construct a [`FontFace`] to be used in the case of failure in parsing the
    /// font face descriptors.
    fn new_failed_font_face(
        cx: &mut JSContext,
        global: &GlobalScope,
        proto: Option<HandleObject>,
    ) -> DomRoot<Self> {
        let font_status_promise = Promise::new(cx, global);
        // If any of them fail to parse correctly, reject font face’s [[FontStatusPromise]] with a
        // DOMException named "SyntaxError"
        font_status_promise
            .reject_error(cx, Error::Syntax(Some("Failed to parse font face".into())));

        // set font face’s corresponding attributes to the empty string, and set font face’s status
        // attribute to "error"
        reflect_dom_object_with_proto(
            cx,
            Box::new(Self {
                reflector: Reflector::new(),
                associated_sets: DomRefCell::default(),
                font_status_promise: font_status_promise.to_traced(),
                family_name: DomRefCell::default(),
                urls: Default::default(),
                descriptors: DomRefCell::new(FontFaceDescriptors {
                    ascent_override: Cow::Borrowed(""),
                    descent_override: Cow::Borrowed(""),
                    display: Cow::Borrowed(""),
                    feature_settings: Cow::Borrowed(""),
                    line_gap_override: Cow::Borrowed(""),
                    style: Cow::Borrowed(""),
                    unicode_range: Cow::Borrowed(""),
                    variation_settings: Cow::Borrowed(""),
                    weight: Cow::Borrowed(""),
                    width: Cow::Borrowed(""),
                }),
                status: Cell::new(FontFaceLoadStatus::Error),
                template: RefCell::default(),
                css_font_face_rule: Default::default(),
            }),
            global,
            proto,
        )
    }

    /// <https://drafts.csswg.org/css-font-loading/#font-face-constructor>
    fn new_inherited(
        family_name: DOMString,
        urls: Option<SourceList>,
        descriptors: &Descriptors,
        font_status_promise: &RootedPromise,
    ) -> Self {
        Self {
            reflector: Reflector::new(),

            // Set font face’s status attribute to "unloaded".
            status: Cell::new(FontFaceLoadStatus::Unloaded),

            // Set font face’s corresponding attributes to the serialization of the parsed values.
            descriptors: DomRefCell::new(serialize_parsed_descriptors(descriptors)),

            associated_sets: DomRefCell::default(),
            family_name: DomRefCell::new(family_name.traced()),
            urls: DomRefCell::new(urls),
            template: RefCell::default(),
            font_status_promise: font_status_promise.to_traced(),
            css_font_face_rule: Default::default(),
        }
    }

    /// <https://drafts.csswg.org/css-font-loading/#font-face-constructor>
    pub(crate) fn new(
        cx: &mut JSContext,
        global: &GlobalScope,
        proto: Option<HandleObject>,
        font_family: DOMString,
        urls: Option<SourceList>,
        descriptors: &Descriptors,
        font_status_promise: &RootedPromise,
    ) -> DomRoot<Self> {
        reflect_dom_object_with_proto(
            cx,
            Box::new(Self::new_inherited(
                font_family,
                urls,
                descriptors,
                font_status_promise,
            )),
            global,
            proto,
        )
    }

    /// Constructs a unrooted `FontFace` object for a font that is backed by a `@font-face` rule.
    pub(crate) fn new_inherited_for_web_font(
        family_name: DOMString,
        descriptors: FontFaceDescriptors,
        src: Option<SourceList>,
        font_status_promise: &RootedPromise,
        font_face_rule: ServoArc<FontFaceRuleInfo>,
    ) -> Self {
        Self {
            reflector: Reflector::new(),
            status: Cell::new(FontFaceLoadStatus::Unloaded),
            descriptors: DomRefCell::new(descriptors),
            associated_sets: DomRefCell::default(),
            family_name: DomRefCell::new(family_name.traced()),
            urls: DomRefCell::new(src),
            template: RefCell::default(),
            font_status_promise: font_status_promise.to_traced(),
            css_font_face_rule: DomRefCell::new(Some(font_face_rule)),
        }
    }

    /// Constructs a `FontFace` object for a font that is backed by a `@font-face` rule.
    pub(crate) fn new_for_web_font(
        cx: &mut JSContext,
        global: &GlobalScope,
        font_face_rule: ServoArc<FontFaceRuleInfo>,
    ) -> Option<DomRoot<Self>> {
        let Some(family_name) = font_face_rule
            .descriptors
            .font_family
            .as_ref()
            .map(|name| TracedDOMString::from(name.name.clone()).root())
        else {
            // Web fonts without a family name are not loaded, and they should not appear in document.fonts either.
            return None;
        };

        // https://drafts.csswg.org/css-font-loading/#font-face-css-connection
        // > The FontFace object corresponding to a @font-face rule has its family, style, weight, stretch,
        // > unicodeRange, variant, and featureSettings attributes set to the same value as the corresponding
        // > descriptors in the @font-face rule.
        let descriptors = serialize_parsed_descriptors(&font_face_rule.descriptors);

        let font_status_promise = Promise::new(cx, global);
        // CSS may initiate loads without script ever observing this promise.
        font_status_promise.set_promise_is_handled(cx);
        Some(reflect_dom_object_with_proto(
            cx,
            Box::new(Self::new_inherited_for_web_font(
                family_name,
                descriptors,
                font_face_rule.descriptors.src.clone(),
                &font_status_promise,
                font_face_rule,
            )),
            global,
            None,
        ))
    }

    /// Mark this font face as *not* [css-connected].
    ///
    /// [css-connected]: https://drafts.csswg.org/css-font-loading/#css-connected
    pub(crate) fn disconnect_from_css(&self, cx: &mut JSContext) {
        *self.css_font_face_rule.borrow_mut() = None;
        if self.status.get() == FontFaceLoadStatus::Loading {
            // Removing the stylesheet cancels this load in the font context.
            self.status.set(FontFaceLoadStatus::Error);
            self.font_status_promise.reject_error(cx, Error::Abort(None));
        }
    }

    /// Settle the same promise returned by both loaded and load(). Layout has
    /// already installed successful CSS fonts, so no second request is needed.
    pub(super) fn complete_stylesheet_load(
        &self,
        cx: &mut JSContext,
        result: Option<(LowercaseFontFamilyName, FontTemplate)>,
    ) {
        if self.status.get() != FontFaceLoadStatus::Loading || !self.is_css_connected() {
            return;
        }
        if let Some((family, template)) = result {
            *self.template.borrow_mut() = Some(
                self.global().font_context().standalone_font_from_rule(family, template),
            );
            self.status.set(FontFaceLoadStatus::Loaded);
            self.font_status_promise.resolve_native(cx, &self);
        } else {
            self.status.set(FontFaceLoadStatus::Error);
            self.font_status_promise.reject_error(
                cx,
                Error::Network(Some("Failed to load font data".into())),
            );
        }
    }

    /// <https://drafts.csswg.org/css-font-loading/#css-connected>
    pub(crate) fn is_css_connected(&self) -> bool {
        self.css_font_face_rule().is_some()
    }

    pub(crate) fn css_font_face_rule(&self) -> Ref<'_, Option<ServoArc<FontFaceRuleInfo>>> {
        self.css_font_face_rule.borrow()
    }

    /// Return true if the `FontFace` is [css-connected] *and* was created by the provided
    /// `@font-face` rule.
    ///
    /// [css-connected]: https://drafts.csswg.org/css-font-loading/#css-connected
    pub(crate) fn is_connected_to_font_face_rule(
        &self,
        target_rule: &ServoArc<FontFaceRuleInfo>,
    ) -> bool {
        self.css_font_face_rule()
            .as_ref()
            .is_some_and(|connected_rule| ServoArc::ptr_eq(connected_rule, target_rule))
    }

    /// Step 3 of <https://drafts.csswg.org/css-font-loading/#font-face-constructor>
    fn load_from_data(&self, cx: &mut JSContext, global: &GlobalScope, data: Vec<u8>) {
        // Step 3.1 Set font face’s status attribute to "loading".
        self.status.set(FontFaceLoadStatus::Loading);

        // Step 3.2 For each FontFaceSet font face is in:
        self.notify_associated_sets(cx);

        // Asynchronously, attempt to parse the data in it as a font. When this is completed,
        // successfully or not, queue a task to run the following steps synchronously:
        // FIXME: This is not asynchronous.
        let parsed_font_face_rule = self.font_face_rule(global);
        let result = parsed_font_face_rule
            .ok()
            .and_then(|parsed_font_face_rule| {
                global
                    .font_context()
                    .construct_web_font_from_data(&data, (&parsed_font_face_rule).into())
            });

        if let Some(template) = result {
            // Step 1. If the load was successful, font face now represents the parsed font; fulfill font face’s
            // [[FontStatusPromise]] with font face, and set its status attribute to "loaded".
            self.font_status_promise.resolve_native(cx, &self);
            self.status.set(FontFaceLoadStatus::Loaded);
            *self.template.borrow_mut() = Some(template);

            // For each FontFaceSet font face is in:
            self.notify_associated_sets(cx);
        } else {
            // Step 2. Otherwise, reject font face’s [[FontStatusPromise]] with a DOMException named "SyntaxError"
            // and set font face’s status attribute to "error".
            self.font_status_promise
                .reject_error(cx, Error::Syntax(Some("Failed to parse font data".into())));
            self.status.set(FontFaceLoadStatus::Error);

            // For each FontFaceSet font face is in:
            self.notify_associated_sets(cx);
        }
    }

    fn notify_associated_sets(&self, cx: &mut JSContext) {
        // Root only the live associations for this status change and release
        // the borrow before touching promises or dispatching event tasks.
        let sets: Vec<_> = self.associated_sets.borrow().iter().filter_map(WeakRef::root).collect();
        for set in sets {
            set.handle_font_face_status_changed(cx, self);
        }
    }

    pub(super) fn associate_with(&self, set: &FontFaceSet) {
        let mut sets = self.associated_sets.borrow_mut();
        sets.retain(WeakRef::is_alive);
        sets.push(WeakRef::new(set));
    }

    pub(super) fn disassociate_from(&self, set: &FontFaceSet) -> Option<ScriptFont> {
        self.associated_sets.borrow_mut().retain(|entry| entry.is_alive() && entry != set);
        self.template()
    }

    pub(super) fn template(&self) -> Option<ScriptFont> {
        self.template.borrow().clone()
    }

    /// <https://drafts.csswg.org/css-font-loading/#fontface-interface>:
    /// On setting, parse the string according to the grammar for the corresponding @font-face
    /// descriptor. If it does not match the grammar, throw a SyntaxError; otherwise, set the attribute
    /// to the serialization of the parsed value.
    fn validate_and_set_descriptors(&self, new_descriptors: FontFaceDescriptors) -> ErrorResult {
        let global = self.global();
        let parsed_font_face_rule = parse_font_face_descriptors(
            &global,
            &self.family_name.borrow(),
            None,
            &new_descriptors,
        )?;

        *self.descriptors.borrow_mut() =
            serialize_parsed_descriptors(&parsed_font_face_rule.descriptors);
        Ok(())
    }

    pub(super) fn font_face_rule(&self, global: &GlobalScope) -> Fallible<FontFaceRule> {
        // TODO: We should not have to parse the descriptors over and over again here.
        // We can probably store them on the `FontFace` instead.
        parse_font_face_descriptors(
            global,
            &self.family_name.borrow(),
            None,
            &self.descriptors.borrow(),
        )
    }
}

impl FontFaceMethods<crate::DomTypeHolder> for FontFace {
    /// <https://drafts.csswg.org/css-font-loading/#dom-fontface-family>
    fn Family(&self) -> DOMString {
        self.family_name.borrow().clone().root()
    }

    /// <https://drafts.csswg.org/css-font-loading/#dom-fontface-family>
    fn SetFamily(&self, family_name: DOMString) -> ErrorResult {
        let descriptors = self.descriptors.borrow();
        let global = self.global();
        let _ = parse_font_face_descriptors(&global, &family_name, None, &descriptors)?;
        *self.family_name.borrow_mut() = family_name.traced();
        Ok(())
    }

    /// <https://drafts.csswg.org/css-font-loading/#dom-fontface-style>
    fn Style(&self) -> DOMString {
        self.descriptors.borrow().style.as_ref().into()
    }

    /// <https://drafts.csswg.org/css-font-loading/#dom-fontface-style>
    fn SetStyle(&self, value: DOMString) -> ErrorResult {
        let mut new_descriptors = self.descriptors.borrow().clone();
        new_descriptors.style = value.to_string().into();
        self.validate_and_set_descriptors(new_descriptors)
    }

    /// <https://drafts.csswg.org/css-font-loading/#dom-fontface-weight>
    fn Weight(&self) -> DOMString {
        self.descriptors.borrow().weight.as_ref().into()
    }

    /// <https://drafts.csswg.org/css-font-loading/#dom-fontface-weight>
    fn SetWeight(&self, value: DOMString) -> ErrorResult {
        let mut new_descriptors = self.descriptors.borrow().clone();
        new_descriptors.weight = value.to_string().into();
        self.validate_and_set_descriptors(new_descriptors)
    }

    /// <https://drafts.csswg.org/css-font-loading/#dom-fontface-width>
    fn Width(&self) -> DOMString {
        self.descriptors.borrow().width.as_ref().into()
    }

    /// <https://drafts.csswg.org/css-font-loading/#dom-fontface-width>
    fn SetWidth(&self, value: DOMString) -> ErrorResult {
        let mut new_descriptors = self.descriptors.borrow().clone();
        new_descriptors.width = value.to_string().into();
        self.validate_and_set_descriptors(new_descriptors)
    }

    /// <https://drafts.csswg.org/css-font-loading/#dom-fontface-unicoderange>
    fn UnicodeRange(&self) -> DOMString {
        self.descriptors.borrow().unicode_range.as_ref().into()
    }

    /// <https://drafts.csswg.org/css-font-loading/#dom-fontface-unicoderange>
    fn SetUnicodeRange(&self, value: DOMString) -> ErrorResult {
        let mut new_descriptors = self.descriptors.borrow().clone();
        new_descriptors.unicode_range = value.to_string().into();
        self.validate_and_set_descriptors(new_descriptors)
    }

    /// <https://drafts.csswg.org/css-font-loading/#dom-fontface-featuresettings>
    fn FeatureSettings(&self) -> DOMString {
        self.descriptors.borrow().feature_settings.as_ref().into()
    }

    /// <https://drafts.csswg.org/css-font-loading/#dom-fontface-featuresettings>
    fn SetFeatureSettings(&self, value: DOMString) -> ErrorResult {
        let mut new_descriptors = self.descriptors.borrow().clone();
        new_descriptors.feature_settings = value.to_string().into();
        self.validate_and_set_descriptors(new_descriptors)
    }

    /// <https://drafts.csswg.org/css-font-loading/#dom-fontface-variationsettings>
    fn VariationSettings(&self) -> DOMString {
        self.descriptors.borrow().variation_settings.as_ref().into()
    }

    /// <https://drafts.csswg.org/css-font-loading/#dom-fontface-variationsettings>
    fn SetVariationSettings(&self, value: DOMString) -> ErrorResult {
        let mut new_descriptors = self.descriptors.borrow().clone();
        new_descriptors.variation_settings = value.to_string().into();
        self.validate_and_set_descriptors(new_descriptors)
    }

    /// <https://drafts.csswg.org/css-font-loading/#dom-fontface-display>
    fn Display(&self) -> DOMString {
        self.descriptors.borrow().display.as_ref().into()
    }

    /// <https://drafts.csswg.org/css-font-loading/#dom-fontface-display>
    fn SetDisplay(&self, value: DOMString) -> ErrorResult {
        let mut new_descriptors = self.descriptors.borrow().clone();
        new_descriptors.display = value.to_string().into();
        self.validate_and_set_descriptors(new_descriptors)
    }

    /// <https://drafts.csswg.org/css-font-loading/#dom-fontface-ascentoverride>
    fn AscentOverride(&self) -> DOMString {
        self.descriptors.borrow().ascent_override.as_ref().into()
    }

    /// <https://drafts.csswg.org/css-font-loading/#dom-fontface-ascentoverride>
    fn SetAscentOverride(&self, value: DOMString) -> ErrorResult {
        let mut new_descriptors = self.descriptors.borrow().clone();
        new_descriptors.ascent_override = value.to_string().into();
        self.validate_and_set_descriptors(new_descriptors)
    }

    /// <https://drafts.csswg.org/css-font-loading/#dom-fontface-descentoverride>
    fn DescentOverride(&self) -> DOMString {
        self.descriptors.borrow().descent_override.as_ref().into()
    }

    /// <https://drafts.csswg.org/css-font-loading/#dom-fontface-descentoverride>
    fn SetDescentOverride(&self, value: DOMString) -> ErrorResult {
        let mut new_descriptors = self.descriptors.borrow().clone();
        new_descriptors.descent_override = value.to_string().into();
        self.validate_and_set_descriptors(new_descriptors)
    }

    /// <https://drafts.csswg.org/css-font-loading/#dom-fontface-linegapoverride>
    fn LineGapOverride(&self) -> DOMString {
        self.descriptors.borrow().line_gap_override.as_ref().into()
    }

    /// <https://drafts.csswg.org/css-font-loading/#dom-fontface-linegapoverride>
    fn SetLineGapOverride(&self, value: DOMString) -> ErrorResult {
        let mut new_descriptors = self.descriptors.borrow().clone();
        new_descriptors.line_gap_override = value.to_string().into();
        self.validate_and_set_descriptors(new_descriptors)
    }

    /// <https://drafts.csswg.org/css-font-loading/#dom-fontface-status>
    fn Status(&self) -> FontFaceLoadStatus {
        self.status.get()
    }

    /// The load() method of FontFace forces a url-based font face to request its font data and
    /// load. For fonts constructed from a buffer source, or fonts that are already loading or
    /// loaded, it does nothing.
    /// <https://drafts.csswg.org/css-font-loading/#font-face-load>
    fn Load(&self, cx: &mut JSContext) -> RootedPromise {
        // Step 2. If font face’s [[Urls]] slot is null, or its status attribute is anything
        // other than "unloaded", return font face’s [[FontStatusPromise]] and abort these
        // steps.
        if self.status.get() != FontFaceLoadStatus::Unloaded {
            return self.font_status_promise.root(cx);
        }
        let rule = self.css_font_face_rule().clone();
        if let Some(rule) = rule {
            let global = self.global();
            if let Some(window) = global.downcast::<Window>() {
                window.Document().Fonts(cx).switch_to_loading(cx);
            }
            self.status.set(FontFaceLoadStatus::Loading);
            if !global.font_context().request_stylesheet_font(&rule, &global.web_font_context(cx.no_gc())) {
                self.status.set(FontFaceLoadStatus::Error);
                self.font_status_promise.reject_error(cx, Error::Abort(None));
            }
            return self.font_status_promise.root(cx);
        }
        let Some(sources) = self.urls.safe_borrow_mut(cx.no_gc()).take() else {
            return self.font_status_promise.root(cx);
        };

        let global = self.global();
        let trusted = Trusted::new(self);
        let task_source = global
            .task_manager()
            .font_loading_task_source()
            .to_sendable();

        let finished_callback = Box::new(
            move |load_result: Option<ScriptFont>| {
                let trusted = trusted.clone();

                // Step 5. When the load operation completes, successfully or not, queue a task to
                // run the following steps synchronously:
                task_source.queue(task!(resolve_font_face_load_task: move |cx| {
                    let font_face = trusted.root();

                    match load_result {
                        None => {
                            // Step 5.1. If the attempt to load fails, reject font face’s
                            // [[FontStatusPromise]] with a DOMException whose name is "NetworkError"
                            // and set font face’s status attribute to "error".
                            font_face.status.set(FontFaceLoadStatus::Error);
                            font_face.font_status_promise.reject_error(cx, Error::Network(Some("Failed to load font data".into())));
                        }
                        Some(template) => {
                            // Step 5.2. Otherwise, font face now represents the loaded font;
                            // fulfill font face’s [[FontStatusPromise]] with font face and set
                            // font face’s status attribute to "loaded".
                            font_face.status.set(FontFaceLoadStatus::Loaded);
                            let old_template = font_face.template.borrow_mut().replace(template);
                            debug_assert!(old_template.is_none(), "FontFace's template must be intialized only once");
                            font_face.font_status_promise.resolve_native(cx, &font_face);
                        }
                    }

                    font_face.notify_associated_sets(cx);
                }));
            },
        );

        // We parse the descriptors again because they are stored as `DOMString`s in this `FontFace`
        // but the `load_web_font_for_script` API needs parsed values.
        let parsed_font_face_rule = match self.font_face_rule(&global) {
            Ok(rule) => rule,
            Err(error) => {
                self.status.set(FontFaceLoadStatus::Error);
                self.font_status_promise.reject_error(cx, error);
                self.notify_associated_sets(cx);
                return self.font_status_promise.root(cx);
            },
        };

        // Construct a WebFontDocumentContext object for this global.
        let document_context = global.web_font_context(cx.no_gc());

        // Step 4. Using the value of font face’s [[Urls]] slot, attempt to load a font as defined
        // in [CSS-FONTS-3], as if it was the value of a @font-face rule’s src descriptor.
        global.font_context().load_web_font_for_script(
            global.webview_id(),
            sources,
            (&parsed_font_face_rule).into(),
            finished_callback,
            &document_context,
        );

        // Step 3. Set font face’s status attribute to "loading", return font face’s
        // [[FontStatusPromise]], and continue executing the rest of this algorithm asynchronously.
        self.status.set(FontFaceLoadStatus::Loading);

        // See <https://github.com/w3c/csswg-drafts/issues/13235>:
        // All browsers switch the FontFaceSet to loading, but this is currently missing
        // from the specification.
        self.notify_associated_sets(cx);

        self.font_status_promise.root(cx)
    }

    /// <https://drafts.csswg.org/css-font-loading/#dom-fontface-loaded>
    fn Loaded(&self, cx: &JSContext) -> RootedPromise {
        self.font_status_promise.root(cx)
    }

    /// <https://drafts.csswg.org/css-font-loading/#font-face-constructor>
    fn Constructor(
        cx: &mut JSContext,
        global: &GlobalScope,
        proto: Option<HandleObject>,
        family: DOMString,
        source: UnionTypes::StringOrArrayBufferViewOrArrayBuffer,
        descriptors: &FontFaceInputDescriptors,
    ) -> DomRoot<FontFace> {
        // Step 2. If the source argument was a CSSOMString, set font face’s internal [[Urls]] slot to the string.
        let url_source = if let StringOrArrayBufferViewOrArrayBuffer::String(source) = &source {
            Some(source)
        } else {
            None
        };
        // All the rest of the comments are part of step 1:

        // Parse the family argument, and the members of the descriptors argument,
        // according to the grammars of the corresponding descriptors of the CSS @font-face rule If
        // the source argument is a CSSOMString, parse it according to the grammar of the CSS src
        // descriptor of the @font-face rule.
        let parse_result =
            parse_font_face_descriptors(global, &family, url_source, &descriptors.into());

        let Ok(ref parsed_font_face_rule) = parse_result else {
            // If any of them fail to parse correctly, reject font face’s
            // [[FontStatusPromise]] with a DOMException named "SyntaxError", set font face’s
            // corresponding attributes to the empty string, and set font face’s status attribute
            // to "error".
            return Self::new_failed_font_face(cx, global, proto);
        };

        // Set its internal [[FontStatusPromise]] slot to a fresh pending Promise object.
        let font_status_promise = Promise::new(cx, global);

        let sources = parsed_font_face_rule.descriptors.src.clone();
        // Let font face be a fresh FontFace object.
        let font_face = FontFace::new(
            cx,
            global,
            proto,
            family,
            sources,
            &parsed_font_face_rule.descriptors,
            &font_status_promise,
        );

        // If font face’s status is "error", terminate this algorithm;
        // otherwise, complete the rest of these steps asynchronously.
        if font_face.Status() == FontFaceLoadStatus::Error {
            return font_face;
        }

        // Step 2. If the source argument was a BufferSource, set font face’s internal
        // [[Data]] slot to the passed argument.
        // Step 3. If font face’s [[Data]] slot is not null, queue a task to run the following steps
        // synchronously:
        let font_face_bytes = match &source {
            StringOrArrayBufferViewOrArrayBuffer::String(_) => {
                // Return font face.
                return font_face;
            },
            StringOrArrayBufferViewOrArrayBuffer::ArrayBufferView(view) => {
                get_buffer_source_copy(view.into())
            },
            StringOrArrayBufferViewOrArrayBuffer::ArrayBuffer(buffer) => {
                get_buffer_source_copy(buffer.into())
            },
        };
        let trusted_font_face = Trusted::new(&*font_face);
        let trusted_global = Trusted::new(global);
        global
            .task_manager()
            .font_loading_task_source()
            .queue(task!(
                load_font_from_arraybuffer: move |cx| {
                    let font_face = trusted_font_face.root();
                    let global = trusted_global.root();

                    font_face.load_from_data(cx, &global, font_face_bytes);
                }
            ));

        // Return font face.
        font_face
    }
}
