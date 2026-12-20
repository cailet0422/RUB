/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::default::Default;
use std::hash::{Hash, Hasher};
use std::iter;
use std::sync::{Arc, LazyLock};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use app_units::Au;
use content_security_policy::Violation;
use fonts_traits::{
    CSSFontFaceDescriptors, FontDescriptor, FontFaceRuleInfo, FontIdentifier, FontTemplate,
    FontMatchDistance, FontTemplateDescriptor, FontTemplateRef, FontTemplateRefMethods,
    StylesheetWebFontLoadFinishedCallback, WebFontLoadEvent, WebFontSetDifference,
};
use log::{debug, trace};
use malloc_size_of::MallocSizeOf;
use malloc_size_of_derive::MallocSizeOf;
use net_traits::blob_url_store::UrlWithBlobClaim;
use net_traits::policy_container::PolicyContainer;
use net_traits::request::{
    CredentialsMode, Destination, Referrer, RequestBuilder, RequestClient, RequestMode,
    ServiceWorkersMode,
};
use net_traits::{
    CoreResourceThread, FetchResponseMsg, ResourceFetchTiming, ResourceThreads, fetch_async,
};
use paint_api::CrossProcessPaintApi;
use parking_lot::{Mutex, RwLock};
use rustc_hash::{FxHashMap, FxHashSet};
use servo_arc::Arc as ServoArc;
use servo_base::id::{PainterId, WebViewId};
use servo_config::pref;
use servo_url::ServoUrl;
use skrifa::font::Blob;
use style::Atom;
use style::computed_values::font_variant_caps::T as FontVariantCaps;
use style::font_face::{
    FontFaceSourceFormat, FontFaceSourceFormatKeyword, Source, SourceList,
};
use style::properties::generated::font_face::Descriptors as FontFaceRuleDescriptors;
use style::properties::style_structs::Font as FontStyleStruct;
use style::shared_lock::StylesheetGuards;
use style::stylesheets::{FontFaceRule, LockedFontFaceRule, Origin};
use style::stylist::Stylist;
use style::values::computed::FontVariantAlternates;
use style::values::computed::font::{
    FamilyName, FontFamilyNameSyntax, FontStyle, FontWeight, FontWidth, SingleFontFamily,
};
use style::values::specified::font::VariantAlternates;
use url::Url;
use uuid::Uuid;
use webrender_api::{
    FontInstanceFlags, FontInstanceKey, FontInstancePlatformOptions, FontKey, FontVariation,
};

use crate::font::{BaselineCoordinates, Font, FontFamilyDescriptor, FontGroup, FontRef, FontSearchScope};
use crate::font_feature_values::{
    AlternateKindRequiringResolution, FontFeatureValue, FontFeatureValueMap,
    ResolvedFontVariantAlternates,
};
use crate::font_store::{CrossThreadFontStore, FontStore};
use crate::system_font_service_proxy::SystemFontServiceProxy;
use crate::{FontData, LowercaseFontFamilyName, SkrifaFont};

// Script-created buffers have v4 UUIDs. Reserve the nil UUID for this
// process-owned, in-memory face. It never enters a page's FontFaceSet.
const HANGUL_ID: FontIdentifier = FontIdentifier::ArrayBuffer(Uuid::nil());
static HANGUL: LazyLock<Option<(FontTemplateRef, WebFontData)>> = LazyLock::new(|| {
    let data = WebFontData::sanitize(include_bytes!("hangul/hangul.woff2")).ok()?;
    let font = SkrifaFont::new(Blob::Shared(Arc::new(data.data.clone())), 0)?;
    let descriptor = FontTemplateDescriptor::from_skrifa_font(&font);
    let template = FontTemplateRef::new(FontTemplate::new(HANGUL_ID, descriptor, None));
    Some((template, data))
});

static SMALL_CAPS_SCALE_FACTOR: f32 = 0.8; // Matches FireFox (see gfxFont.h)

#[derive(Eq, Hash, MallocSizeOf, PartialEq)]
pub(crate) struct FontParameters {
    pub(crate) font_key: FontKey,
    pub(crate) pt_size: Au,
    pub(crate) variations: Vec<FontVariation>,
    pub(crate) flags: FontInstanceFlags,
    pub(crate) platform_options: FontInstancePlatformOptions,
}

pub type FontGroupRef = Arc<FontGroup>;

/// A cache of [`SkrifaFont`] so that all fonts that share an identifier can share table data. This
/// explicitly caches [`None`] when font creation fails to avoid trying to create a font over and
/// over again in failure cases. Web fonts are cached per [`FontContext`] and system fonts are cached
/// per `ScriptThread`.
#[derive(Default, MallocSizeOf)]
pub struct SkrifaFontCache {
    #[conditional_malloc_size_of]
    web_fonts: RwLock<HashMap<FontIdentifier, Option<Arc<SkrifaFont>>>>,
    #[conditional_malloc_size_of]
    system_font_service_proxy: Option<Arc<SystemFontServiceProxy>>,
}

impl SkrifaFontCache {
    pub fn get(
        &self,
        font_identifier: &FontIdentifier,
        create_function: impl FnOnce() -> Option<Arc<SkrifaFont>>,
    ) -> Option<Arc<SkrifaFont>> {
        if let FontIdentifier::Local(..) = font_identifier {
            return self
                .system_font_service_proxy
                .as_ref()?
                .skrifa_font(font_identifier, create_function);
        }

        if let Some(font) = self.web_fonts.read().get(font_identifier) {
            return font.clone();
        }

        let mut fonts = self.web_fonts.write();
        if let Some(font) = fonts.get(font_identifier) {
            return font.clone();
        }

        let skrifa_font = create_function();
        fonts.insert(font_identifier.clone(), skrifa_font.clone());
        skrifa_font
    }
}

/// The only font bytes shared with native libraries and the renderer are
/// those returned by the sanitizer. Keep baseline metadata with each face.
#[derive(Clone, MallocSizeOf)]
struct WebFontData {
    data: FontData,
    baselines: Option<BaselineCoordinates>,
}

/// A standalone FontFace owns its template and sanitized bytes independently
/// of registration in any one document or of the lifetime of renderer keys.
#[derive(Clone, MallocSizeOf)]
pub struct ScriptFont {
    family_name: LowercaseFontFamilyName,
    template: FontTemplateRef,
    data: Option<WebFontData>,
}

impl ScriptFont {
    fn new(
        family_name: LowercaseFontFamilyName,
        mut template: FontTemplate,
        data: Option<WebFontData>,
    ) -> Self {
        // A previously CSS-connected face can be re-added by script.
        template.font_face_rule = None;
        Self {
            family_name,
            template: FontTemplateRef::new(template),
            data,
        }
    }
}

impl WebFontData {
    fn sanitize(source: &[u8]) -> Result<Self, fontsan::Error> {
        let mut bytes = fontsan::process(source)?;
        // OTS drops the optional BASE table. For single SFNT files only,
        // recover three signed 16-bit positions with read_fonts' checked
        // parser. No source data is retained or reinserted into the font.
        let baselines = read_fonts::FontRef::new(source)
            .ok()
            .and_then(BaselineCoordinates::read);
        // In-process FontData keeps the vector, including spare capacity.
        bytes.shrink_to_fit();
        Ok(Self {
            data: FontData::from_vec(bytes),
            baselines,
        })
    }
}

/// The FontContext represents the per-thread/thread state necessary for
/// working with fonts. It is the public API used by the layout and
/// paint code. It talks directly to the system font service where
/// required.
#[derive(MallocSizeOf)]
pub struct FontContext {
    #[conditional_malloc_size_of]
    system_font_service_proxy: Arc<SystemFontServiceProxy>,

    resource_threads: Mutex<CoreResourceThread>,

    /// A sender that can send messages and receive replies from `Paint`.
    paint_api: Mutex<CrossProcessPaintApi>,

    /// The actual instances of fonts ie a [`FontTemplate`] combined with a size and
    /// other font properties, along with the font data and a platform font instance.
    fonts: RwLock<HashMap<FontCacheKey, Option<FontRef>>>,

    /// A caching map between the specification of a font in CSS style and
    /// resolved [`FontGroup`] which contains information about all fonts that
    /// can be selected with that style.
    #[conditional_malloc_size_of]
    resolved_font_groups: RwLock<HashMap<FontGroupCacheKey, FontGroupRef>>,

    web_fonts: CrossThreadFontStore,

    /// A collection of WebRender [`FontKey`]s generated for the web fonts that this
    /// [`FontContext`] controls.
    webrender_font_keys: RwLock<HashMap<FontIdentifier, FontKey>>,

    /// A collection of WebRender [`FontInstanceKey`]s generated for the web fonts that
    /// this [`FontContext`] controls.
    webrender_font_instance_keys: RwLock<HashMap<FontParameters, FontInstanceKey>>,

    /// The data for each web font [`FontIdentifier`]. This data might be used by more than one
    /// [`FontTemplate`] as each identifier refers to a URL.
    font_data: RwLock<HashMap<FontIdentifier, WebFontData>>,

    /// A cache of `skrifa` `Font`s used to share table data between font instances.
    skrifa_font_cache: SkrifaFontCache,

    have_removed_web_fonts: AtomicBool,

    /// Maps from a URL to all the `@font-face` rules that are currently waiting for the load to
    /// finish.
    currently_downloading_fonts: Mutex<HashMap<ServoUrl, Vec<WebFontDownloadState>>>,

    /// The set of `@font-face` rules that are currently present in the CSS cascade. This is not necessarily
    /// equivalent to the rules that actually apply to the page, because rules that are invalid or not
    /// yet downloaded are also included.
    known_font_face_rules: Mutex<KnownFontFaceRules>,

    // Glyph matching also runs on layout workers. Only the script thread
    // creates DOM promises and starts a fetch with an up-to-date client.
    pending_font_requests: AtomicBool,
    #[ignore_malloc_size_of = "Task sender, does not retain DOM objects"]
    request_notification: Mutex<Option<Box<dyn Fn() + Send>>>,

    /// A lazily-computed map of feature names from `@font-feature-value` rules.
    font_feature_value_map: RwLock<Option<FontFeatureValueMap>>,

    /// The number of fonts that are currently loading.
    number_of_loading_web_fonts: AtomicUsize,
}

/// A callback that will be invoked on the Fetch thread if a web font download
/// results in CSP violations. This handler will be cloned each time a new
/// web font download is initiated.
pub trait CspViolationHandler: Send + std::fmt::Debug + MallocSizeOf {
    fn process_violations(&self, violations: Vec<Violation>);
    fn clone(&self) -> Box<dyn CspViolationHandler>;
}

/// A callback that will be invoked on the Fetch thread when a web font
/// download succeeds, providing timing information about the request.
pub trait NetworkTimingHandler: Send + std::fmt::Debug + MallocSizeOf {
    fn submit_timing(&self, url: ServoUrl, response: ResourceFetchTiming);
    fn clone(&self) -> Box<dyn NetworkTimingHandler>;
}

/// Document-specific data required to fetch a web font.
#[derive(Debug, MallocSizeOf)]
pub struct WebFontDocumentContext {
    #[conditional_malloc_size_of]
    pub policy_container: Arc<PolicyContainer>,
    pub request_client: RequestClient,
    pub document_url: ServoUrl,
    pub csp_handler: Box<dyn CspViolationHandler>,
    pub network_timing_handler: Box<dyn NetworkTimingHandler>,
}

impl Clone for WebFontDocumentContext {
    fn clone(&self) -> WebFontDocumentContext {
        Self {
            policy_container: self.policy_container.clone(),
            request_client: self.request_client.clone(),
            document_url: self.document_url.clone(),
            csp_handler: self.csp_handler.clone(),
            network_timing_handler: self.network_timing_handler.clone(),
        }
    }
}

impl FontContext {
    pub fn new(
        system_font_service_proxy: Arc<SystemFontServiceProxy>,
        paint_api: CrossProcessPaintApi,
        resource_threads: ResourceThreads,
    ) -> Self {
        Self::new_with_core_resource_thread(
            system_font_service_proxy,
            paint_api,
            resource_threads.core_thread,
        )
    }

    /// Creates an empty `FontContext` that uses the same services as this one. Workers use this
    /// so that the fonts they load are kept separate from the fonts of the page that created them.
    pub fn new_for_worker(&self) -> Self {
        Self::new_with_core_resource_thread(
            self.system_font_service_proxy.clone(),
            self.paint_api.lock().clone(),
            self.resource_threads.lock().clone(),
        )
    }

    fn new_with_core_resource_thread(
        system_font_service_proxy: Arc<SystemFontServiceProxy>,
        paint_api: CrossProcessPaintApi,
        core_resource_thread: CoreResourceThread,
    ) -> Self {
        Self {
            system_font_service_proxy: system_font_service_proxy.clone(),
            resource_threads: Mutex::new(core_resource_thread),
            paint_api: Mutex::new(paint_api),
            fonts: Default::default(),
            resolved_font_groups: Default::default(),
            web_fonts: Default::default(),
            webrender_font_keys: RwLock::default(),
            webrender_font_instance_keys: RwLock::default(),
            have_removed_web_fonts: AtomicBool::new(false),
            font_data: RwLock::default(),
            skrifa_font_cache: SkrifaFontCache {
                web_fonts: Default::default(),
                system_font_service_proxy: Some(system_font_service_proxy),
            },
            currently_downloading_fonts: Default::default(),
            known_font_face_rules: Default::default(),
            pending_font_requests: Default::default(),
            request_notification: Default::default(),
            font_feature_value_map: Default::default(),
            number_of_loading_web_fonts: Default::default(),
        }
    }

    pub fn web_fonts_still_loading(&self) -> usize {
        self.number_of_loading_web_fonts.load(Ordering::SeqCst)
    }

    /// Used only after author and platform fonts fail, including for SVG.
    /// The compressed source stays untouched on machines with a local face.
    pub fn bundled_hangul_template(character: char) -> Option<FontTemplateRef> {
        use unicode_script::Script;
        if Script::from(character) != Script::Hangul {
            return None;
        }
        Some(HANGUL.as_ref()?.0.clone())
    }

    fn get_font_data(&self, identifier: &FontIdentifier) -> Option<WebFontData> {
        match identifier {
            FontIdentifier::ArrayBuffer(id) if id.is_nil() => Some(HANGUL.as_ref()?.1.clone()),
            FontIdentifier::Web(_) | FontIdentifier::ArrayBuffer(_) => {
                self.font_data.read().get(identifier).cloned()
            },
            FontIdentifier::Local(_) => None,
        }
    }

    /// Returns a `FontGroup` representing fonts which can be used for layout, given the `style`.
    /// Font groups are cached, so subsequent calls with the same `style` will return a reference
    /// to an existing `FontGroup`.
    pub fn font_group(&self, style: ServoArc<FontStyleStruct>) -> FontGroupRef {
        let font_size = style.font_size.computed_size().into();
        self.font_group_with_size(style, font_size)
    }

    /// Like [`Self::font_group`], but overriding the size found in the [`FontStyleStruct`] with the given size
    /// in pixels.
    pub fn font_group_with_size(
        &self,
        style: ServoArc<FontStyleStruct>,
        size: Au,
    ) -> Arc<FontGroup> {
        let cache_key = FontGroupCacheKey { size, style };
        if let Some(font_group) = self.resolved_font_groups.read().get(&cache_key) {
            return font_group.clone();
        }

        let mut descriptor = FontDescriptor::from(&*cache_key.style);
        descriptor.pt_size = size;

        let font_group = Arc::new(FontGroup::new(&cache_key.style, descriptor));
        self.resolved_font_groups
            .write()
            .insert(cache_key, font_group.clone());
        font_group
    }

    /// Returns a font matching the parameters. Fonts are cached, so repeated calls will return a
    /// reference to the same underlying `Font`.
    pub fn font(
        &self,
        font_template: FontTemplateRef,
        font_descriptor: &FontDescriptor,
    ) -> Option<FontRef> {
        self.get_font_maybe_synthesizing_small_caps(
            font_template,
            font_descriptor,
            true, /* synthesize_small_caps */
        )
    }

    fn get_font_maybe_synthesizing_small_caps(
        &self,
        font_template: FontTemplateRef,
        font_descriptor: &FontDescriptor,
        synthesize_small_caps: bool,
    ) -> Option<FontRef> {
        // TODO: (Bug #3463): Currently we only support fake small-caps
        // painting. We should also support true small-caps (where the
        // font supports it) in the future.
        let synthesized_small_caps_font =
            if font_descriptor.variant == FontVariantCaps::SmallCaps && synthesize_small_caps {
                let mut small_caps_descriptor = font_descriptor.clone();
                small_caps_descriptor.pt_size =
                    font_descriptor.pt_size.scale_by(SMALL_CAPS_SCALE_FACTOR);
                self.get_font_maybe_synthesizing_small_caps(
                    font_template.clone(),
                    &small_caps_descriptor,
                    false, /* synthesize_small_caps */
                )
            } else {
                None
            };

        let cache_key = FontCacheKey {
            font_identifier: font_template.identifier().to_owned(),
            font_descriptor: font_descriptor.clone(),
            face_rule: font_template.font_face_rule().map(|rule| FaceRuleKey(rule.clone())),
        };

        if let Some(font) = self.fonts.read().get(&cache_key).cloned() {
            return font;
        }

        debug!(
            "FontContext::font cache miss for font_template={:?} font_descriptor={:?}",
            font_template, font_descriptor
        );

        // Check one more time whether the font is cached or not. There's a potential race
        // condition, where between the time we took the read lock above and now, another thread
        // added the font to the cache. This check makes sense, because loading a font has memory
        // implications and is much slower than checking the map again.
        let mut fonts = self.fonts.write();
        if let Some(font) = fonts.get(&cache_key).cloned() {
            return font;
        }

        // Use a shared system font cache, but only when this `FontTemplate` doesn't have a font-face
        // rule (isn't a `font-face: local()` font).
        let is_shareable_system_font =
            matches!(&*font_template.identifier(), FontIdentifier::Local(..)) &&
                font_template.borrow().font_face_rule.is_none();
        let system_font_cache = self.system_font_service_proxy.system_font_cache();
        if is_shareable_system_font && let Some(font) = system_font_cache.lock().get(&cache_key) {
            fonts.insert(cache_key, font.clone());
            return font.clone();
        }

        // TODO: Inserting `None` into the cache here is a bit bogus. Instead we should somehow
        // mark this template as invalid so it isn't tried again.
        let font = self
            .create_font(
                font_template,
                font_descriptor.to_owned(),
                synthesized_small_caps_font,
            )
            .ok();

        let font = if is_shareable_system_font {
            system_font_cache
                .lock()
                .entry(cache_key.clone())
                .or_insert_with(|| font.clone())
                .clone()
        } else {
            font
        };

        fonts.insert(cache_key, font.clone());
        font
    }

    /// Register a task sender for font matches outside document reflows
    /// (e.g. Canvas). No network or DOM work runs on the matching thread.
    pub fn set_font_request_notification(&self, notify: Box<dyn Fn() + Send>) {
        *self.request_notification.lock() = Some(notify);
    }

    /// Skip font matching for inline SVG when no CSS faces have been declared.
    pub fn has_stylesheet_font_faces(&self) -> bool {
        !self.known_font_face_rules.lock().contents.is_empty()
    }

    /// Fast path for reflows with no newly selected stylesheet fonts.
    pub fn has_pending_font_requests(&self) -> bool {
        self.pending_font_requests.load(Ordering::Acquire)
    }

    /// Stale stylesheet entries disappear at cascade time. Never retain a
    /// separate queue of DOM nodes or removed stylesheet rules.
    pub fn take_stylesheet_font_requests(&self) -> Vec<ServoArc<FontFaceRuleInfo>> {
        if !self.pending_font_requests.swap(false, Ordering::AcqRel) {
            return vec![];
        }
        self.known_font_face_rules.lock().contents.values().flatten()
            .filter(|entry| !entry.started && entry.demanded.load(Ordering::Acquire))
            .map(|entry| entry.font_face_rule_entry.clone())
            .collect()
    }

    /// Wait for results only for selected CSS fonts. Unused @font-face
    /// declarations and unrelated FontFace.load() requests are independent.
    /// Removing the rule also removes it from this set in the same reflow.
    pub fn has_load_blocking_stylesheet_fonts(&self) -> bool {
        self.known_font_face_rules.lock().contents.values().flatten().any(|entry| {
            entry.started && !entry.delivered && entry.demanded.load(Ordering::Acquire)
        })
    }

    /// Begin a still-active CSS rule exactly once, for either text shaping
    /// or an explicit FontFace.load(). Drop all locks before local lookup,
    /// which can complete synchronously and update this context.
    pub fn request_stylesheet_font(
        self: &Arc<Self>,
        rule: &ServoArc<FontFaceRuleInfo>,
        document: &WebFontDocumentContext,
    ) -> bool {
        let Some(family) = &rule.descriptors.font_family else { return false };
        let (webview, callback) = {
            let mut rules = self.known_font_face_rules.lock();
            let Some(entry) = rules.contents.get_mut(&family.name.clone().into()).and_then(|entries| {
                entries.iter_mut().find(|entry| ServoArc::ptr_eq(rule, &entry.font_face_rule_entry))
            }) else { return false };
            if entry.started {
                return true;
            }
            entry.started = true;
            let Some(loader) = rules.loader.clone() else { return false };
            loader
        };
        self.load_single_font_face_rule(webview, rule.clone(), callback, document);
        true
    }

    pub(crate) fn stylesheet_candidates(
        &self,
        family: &FontFamilyDescriptor,
        target: &FontDescriptor,
    ) -> Vec<StylesheetCandidate> {
        if family.scope != FontSearchScope::Any {
            return Vec::new();
        }
        let SingleFontFamily::FamilyName(name) = &family.family else {
            return Vec::new();
        };
        let rules = self.known_font_face_rules.lock();
        let Some(entries) = rules.contents.get(&name.name.clone().into()) else {
            return Vec::new();
        };
        let mut best = FontMatchDistance::MAX;
        let mut candidates = Vec::new();
        for entry in entries {
            // Rank *all* faces first. Excluding an already requested match
            // would fetch the next best variant after every reflow.
            if entries.len() > 1 {
                let distance = stylesheet_face_distance(
                    &entry.font_face_rule_entry.descriptors,
                    target.width,
                    target.style,
                    target.weight,
                );
                if distance > best {
                    continue;
                }
                if distance < best {
                    best = distance;
                    candidates.clear();
                }
            }
            // Equal distances can represent disjoint unicode-range subsets.
            // Select those when shaping reaches the corresponding characters.
            if !entry.demanded.load(Ordering::Relaxed) {
                candidates.push(StylesheetCandidate {
                    rule: entry.font_face_rule_entry.clone(),
                    demanded: entry.demanded.clone(),
                });
            }
        }
        candidates
    }

    fn matching_web_font_templates(
        &self,
        descriptor_to_match: &FontDescriptor,
        family_descriptor: &FontFamilyDescriptor,
    ) -> Option<Vec<FontTemplateRef>> {
        if family_descriptor.scope != FontSearchScope::Any {
            return None;
        }

        // Do not look for generic fonts in our list of web fonts.
        let SingleFontFamily::FamilyName(ref family_name) = family_descriptor.family else {
            return None;
        };

        self.web_fonts
            .read()
            .families
            .get(&family_name.name.clone().into())
            .map(|templates| {
                let mut matching_templates =
                    templates.find_for_descriptor(Some(descriptor_to_match));
                matching_templates.sort_unstable_by_key(|template| {
                    template
                        .font_face_rule()
                        .map(|rule| rule.cascade_index.load(Ordering::SeqCst))
                        .unwrap_or(usize::MAX)
                });
                matching_templates
            })
    }

    /// Try to find matching templates in this [`FontContext`], first looking in the list of web fonts and
    /// falling back to asking the [`super::SystemFontService`] for a matching system font.
    pub fn matching_templates(
        &self,
        descriptor_to_match: &FontDescriptor,
        family_descriptor: &FontFamilyDescriptor,
    ) -> Vec<FontTemplateRef> {
        // SVG has its own resolver and requests a family without a single
        // codepoint. Ordinary shaping uses the character-aware path instead.
        for request in self.stylesheet_candidates(family_descriptor, descriptor_to_match) {
            request.demand(self, None);
        }
        self.resolved_templates(descriptor_to_match, family_descriptor)
    }

    /// Look up available faces without requesting more stylesheet sources.
    /// Inline SVG has already requested the ranges matching its characters.
    pub fn resolved_templates(
        &self,
        descriptor_to_match: &FontDescriptor,
        family_descriptor: &FontFamilyDescriptor,
    ) -> Vec<FontTemplateRef> {
        self.matching_web_font_templates(descriptor_to_match, family_descriptor)
            .unwrap_or_else(|| {
                self.system_font_service_proxy.find_matching_font_templates(
                    Some(descriptor_to_match),
                    &family_descriptor.family,
                )
            })
    }

    /// Create a `Font` for use in layout calculations, from a `FontTemplateData` returned by the
    /// cache thread and a `FontDescriptor` which contains the styling parameters.
    #[servo_tracing::instrument(skip_all)]
    fn create_font(
        &self,
        font_template: FontTemplateRef,
        font_descriptor: FontDescriptor,
        synthesized_small_caps: Option<FontRef>,
    ) -> Result<FontRef, &'static str> {
        let (data, baselines) = self
            .get_font_data(&font_template.identifier())
            .map(|web| (Some(web.data), web.baselines))
            .unwrap_or_default();
        let mut font = Font::new(
            font_template,
            font_descriptor,
            data,
            synthesized_small_caps,
            &self.skrifa_font_cache,
        )?;
        if let Some(coordinates) = baselines {
            font.set_web_baselines(coordinates);
        }
        Ok(FontRef(Arc::new(font)))
    }

    pub(crate) fn create_font_instance_key(
        &self,
        font: &Font,
        painter_id: PainterId,
    ) -> FontInstanceKey {
        let font_template_identifier = font.template.identifier();
        match &*font_template_identifier {
            FontIdentifier::Local(_) => self.system_font_service_proxy.get_system_font_instance(
                font.template.identifier().to_owned(),
                font.descriptor.pt_size,
                font.webrender_font_instance_flags(),
                font.webrender_font_instance_platform_options(),
                font.variations().to_owned(),
                painter_id,
            ),
            FontIdentifier::Web(_) | FontIdentifier::ArrayBuffer(_) => self
                .create_web_font_instance(
                    font,
                    font.descriptor.pt_size,
                    font.webrender_font_instance_flags(),
                    font.webrender_font_instance_platform_options(),
                    font.variations().to_owned(),
                    painter_id,
                ),
        }
    }

    fn create_web_font_instance(
        &self,
        font: &Font,
        pt_size: Au,
        flags: FontInstanceFlags,
        platform_options: FontInstancePlatformOptions,
        variations: Vec<FontVariation>,
        painter_id: PainterId,
    ) -> FontInstanceKey {
        let identifier = font.template.identifier();
        let font_key = *self
            .webrender_font_keys
            .write()
            .entry(identifier.clone())
            .or_insert_with(|| {
                // Registration can end before an existing font is painted.
                // Successful web font construction always retains its own data.
                let font_data = font
                    .font_data_and_index()
                    .expect("Web fonts are constructed with sanitized data");
                let font_key = self.system_font_service_proxy.generate_font_key(painter_id);
                self.paint_api.lock().add_font(
                    font_key,
                    font_data.data.clone().as_ipc_shared_memory(),
                    identifier.index(),
                );
                font_key
            });

        let entry_key = FontParameters {
            font_key,
            pt_size,
            variations: variations.clone(),
            flags,
            platform_options,
        };
        *self
            .webrender_font_instance_keys
            .write()
            .entry(entry_key)
            .or_insert_with(|| {
                let font_instance_key = self
                    .system_font_service_proxy
                    .generate_font_instance_key(painter_id);
                self.paint_api.lock().add_font_instance(
                    font_instance_key,
                    font_key,
                    pt_size.to_f32_px(),
                    flags,
                    platform_options,
                    variations,
                );
                font_instance_key
            })
    }

    fn invalidate_font_groups_after_web_font_load(&self) {
        self.resolved_font_groups.write().clear();
    }

    pub fn is_supported_web_font_source(source: &Source) -> bool {
        let url_source = match source {
            Source::Url(url_source) => url_source,
            Source::Local(_) => return true,
        };
        let format_hint = match url_source.format_hint {
            Some(ref format_hint) => format_hint,
            None => return true,
        };

        if matches!(
            format_hint,
            FontFaceSourceFormat::Keyword(
                FontFaceSourceFormatKeyword::Truetype |
                    FontFaceSourceFormatKeyword::Opentype |
                    FontFaceSourceFormatKeyword::Woff |
                    FontFaceSourceFormatKeyword::Woff2
            )
        ) {
            return true;
        }

        if let FontFaceSourceFormat::String(string) = format_hint {
            if string == "truetype" || string == "opentype" || string == "woff" || string == "woff2"
            {
                return true;
            }

            return pref!(layout_css_font_variations_enabled) &&
                (string == "truetype-variations" ||
                    string == "opentype-variations" ||
                    string == "woff-variations" ||
                    string == "woff2-variations");
        }

        false
    }

    /// Adds the provided new web font request to the list of pending downloads.
    ///
    /// Returns a boolean indicating whether a new download should be started. If there is
    /// already a pending request for the same URL then there is no need to start a new one.
    pub(crate) fn handle_web_font_request_started(
        &self,
        url: ServoUrl,
        state: WebFontDownloadState,
    ) -> bool {
        let mut downloading_fonts = self.currently_downloading_fonts.lock();
        let entry = downloading_fonts.entry(url);

        // If there is no request for that URL yet then we need to start a new one.
        let needs_new_fetch_request = matches!(entry, Entry::Vacant(_));

        entry.or_default().push(state);

        needs_new_fetch_request
    }

    /// Handle a web font load finishing, adding the new font to the [`FontStore`]. If the web font
    /// load was canceled (for instance, if the stylesheet was removed), then do nothing and return
    /// false.
    ///
    /// All download states waiting for this entry to load will have their promise fulfilled.
    fn handle_web_font_request_succeeded(
        self: &Arc<Self>,
        font_data: WebFontData,
        url: ServoUrl,
    ) -> bool {
        let Some(download_states) = self.currently_downloading_fonts.lock().remove(&url) else {
            // No one is waiting for this web font to load ):
            return false;
        };
        debug_assert!(
            !download_states.is_empty(),
            "Should have removed this entry"
        );

        let identifier = FontIdentifier::Web(url);
        let decode = || SkrifaFont::new(Blob::Shared(Arc::new(font_data.data.clone())), 0);
        let decoded = if download_states.iter().any(|state| state.initiator.font_face_rule().is_some()) {
            self.skrifa_font_cache().get(&identifier, decode)
        } else {
            // A script load without a FontFaceSet registration belongs solely
            // to its FontFace, which may be dropped without ever being added.
            decode()
        };
        let Some(skrifa_font) = decoded else {
            // A decoder failure after sanitization still has waiting subscribers.
            self.retry_web_font_sources(download_states);
            return false;
        };

        let descriptor = FontTemplateDescriptor::from_skrifa_font(&skrifa_font);
        for download_state in download_states {
            let mut descriptor = descriptor.clone();
            descriptor.override_values_with_css_font_template_descriptors(
                &download_state.css_font_face_descriptors,
            );

            let new_template = FontTemplate::new(
                identifier.clone(),
                descriptor,
                download_state.initiator.font_face_rule().cloned(),
            );

            download_state.handle_web_font_load_success(new_template, Some(&font_data));
        }

        true
    }

    /// Decrement the count of font loads blocking the `document.fonts.ready` promise by one.
    pub fn decrement_count_of_loading_fonts_by_one(&self) {
        self.number_of_loading_web_fonts
            .fetch_sub(1, Ordering::SeqCst);
    }

    /// Returns true iff a `@font-face` rule is part of the active set.
    ///
    /// A font face rule might be removed from this set if its stylesheet is removed for example.
    pub(crate) fn is_font_active(&self, web_font: &ServoArc<FontFaceRuleInfo>) -> bool {
        let Some(family) = web_font.descriptors.font_family.as_ref() else {
            return false;
        };
        self.known_font_face_rules
            .lock()
            .contents
            .get(&family.name.clone().into())
            .is_some_and(|entries| {
                entries
                    .iter()
                    .any(|entry| ServoArc::ptr_eq(&entry.font_face_rule_entry, web_font))
            })
    }

    /// Record the outcome of the existing stylesheet load for its DOM FontFace.
    /// A replaced rule must never receive the result of its predecessor.
    fn record_stylesheet_font_completion(
        &self,
        rule: &ServoArc<FontFaceRuleInfo>,
        result: Option<(LowercaseFontFamilyName, FontTemplate)>,
    ) {
        let Some(family) = rule.descriptors.font_family.as_ref() else {
            return;
        };
        let mut rules = self.known_font_face_rules.lock();
        let Some(entry) = rules.contents.get_mut(&family.name.clone().into()).and_then(|entries| {
            entries
                .iter_mut()
                .find(|entry| ServoArc::ptr_eq(&entry.font_face_rule_entry, rule))
        }) else {
            return;
        };
        entry.completion = Some(result.map(Box::new).ok_or(()));
        rules.has_completions = true;
    }

    /// Drain completed CSS loads on the script thread. The lock never spans a
    /// promise resolution, which can invoke author-defined JavaScript.
    pub fn take_stylesheet_font_completions(
        &self,
    ) -> Vec<(ServoArc<FontFaceRuleInfo>, Option<(LowercaseFontFamilyName, FontTemplate)>)> {
        let mut rules = self.known_font_face_rules.lock();
        if !std::mem::take(&mut rules.has_completions) {
            return Vec::new();
        }
        rules.contents
            .values_mut()
            .flatten()
            .filter_map(|entry| {
                let result = entry.completion.take()?;
                entry.delivered = true;
                Some((
                    entry.font_face_rule_entry.clone(),
                    result.ok().map(|template| *template),
                ))
            })
            .collect()
    }

    pub(crate) fn skrifa_font_cache(&self) -> &SkrifaFontCache {
        &self.skrifa_font_cache
    }
}

/// Tracks the progress of loading a single `@font-face` rule by trying all specified
/// sources in order.
#[derive(MallocSizeOf)]
pub(crate) struct WebFontDownloadState {
    webview_id: Option<WebViewId>,
    css_font_face_descriptors: CSSFontFaceDescriptors,
    remaining_sources: Vec<Source>,
    local_fonts: FxHashMap<Atom, Option<FontTemplateRef>>,
    #[conditional_malloc_size_of]
    pub(crate) font_context: Arc<FontContext>,
    initiator: WebFontLoadInitiator,
    document_context: WebFontDocumentContext,
}

impl WebFontDownloadState {
    fn new(
        webview_id: Option<WebViewId>,
        font_context: Arc<FontContext>,
        css_font_face_descriptors: CSSFontFaceDescriptors,
        initiator: WebFontLoadInitiator,
        sources: Vec<Source>,
        local_fonts: FxHashMap<Atom, Option<FontTemplateRef>>,
        document_context: WebFontDocumentContext,
    ) -> WebFontDownloadState {
        WebFontDownloadState {
            webview_id,
            css_font_face_descriptors,
            remaining_sources: sources,
            local_fonts,
            font_context,
            initiator,
            document_context,
        }
    }

    fn handle_web_font_load_success(self, new_template: FontTemplate, data: Option<&WebFontData>) {
        let family_name = self.css_font_face_descriptors.family_name.clone();
        match self.initiator {
            WebFontLoadInitiator::Stylesheet(initiator) => {
                if !self.font_context.is_font_active(&initiator.font_face_rule) {
                    // This font load was cancelled.
                    if self
                        .font_context
                        .number_of_loading_web_fonts
                        .fetch_sub(1, Ordering::SeqCst) ==
                        1
                    {
                        // This was the last loading font - we must inform the script thread that the load
                        // has finished because this an opportunity to resolve document.fonts.ready.
                        (initiator.callback)(WebFontLoadEvent::UnblockedFontReadyPromise);
                    }
                    return;
                }

                // Publish data and its template together, ordered as in
                // register_script_font and collect_unused_webrender_resources.
                let mut web_fonts = self.font_context.web_fonts.write();
                if let Some(data) = data {
                    self.font_context.font_data.write().insert(
                        new_template.identifier.clone(),
                        data.clone(),
                    );
                }
                web_fonts.add_new_template(family_name.clone(), new_template.clone());
                drop(web_fonts);
                self.font_context
                    .invalidate_font_groups_after_web_font_load();
                self.font_context.record_stylesheet_font_completion(
                    &initiator.font_face_rule,
                    Some((family_name, new_template)),
                );

                // Note: We intentionally do not call decrement_count_of_loading_fonts_by_one here.
                // That is handled in the callback, which avoids document.fonts.ready being resolved
                // prematurely.
                (initiator.callback)(WebFontLoadEvent::LoadedSuccessfully);
            },
            WebFontLoadInitiator::Script(callback) => {
                self.font_context.decrement_count_of_loading_fonts_by_one();
                callback(Some(ScriptFont::new(family_name, new_template, data.cloned())));
            },
        }
    }

    /// Called when we've tried all available sources and none were usable.
    pub(crate) fn handle_web_font_load_failure(self) {
        match self.initiator {
            WebFontLoadInitiator::Stylesheet(initiator) => {
                self.font_context
                    .record_stylesheet_font_completion(&initiator.font_face_rule, None);
                self.font_context.decrement_count_of_loading_fonts_by_one();
                // An individual FontFace can fail while other faces are still loading.
                (initiator.callback)(WebFontLoadEvent::UnblockedFontReadyPromise);
            },
            WebFontLoadInitiator::Script(callback) => {
                self.font_context.decrement_count_of_loading_fonts_by_one();
                callback(None);
            },
        }
    }
}

pub trait FontContextWebFontMethods {
    fn rebuild_font_face_set(
        &self,
        webview_id: WebViewId,
        stylist: &Stylist,
        guards: &StylesheetGuards<'_>,
        callback: StylesheetWebFontLoadFinishedCallback,
        document_context: &WebFontDocumentContext,
    ) -> WebFontSetDifference;
    fn load_single_font_face_rule(
        &self,
        webview_id: WebViewId,
        font_face_rule: ServoArc<FontFaceRuleInfo>,
        callback: StylesheetWebFontLoadFinishedCallback,
        document_context: &WebFontDocumentContext,
    );
    fn load_web_font_for_script(
        &self,
        webview_id: Option<WebViewId>,
        sources: SourceList,
        descriptors: CSSFontFaceDescriptors,
        finished_callback: ScriptWebFontLoadFinishedCallback,
        document_context: &WebFontDocumentContext,
    );
    fn handle_web_font_request_failed(&self, url: ServoUrl);
}

impl FontContextWebFontMethods for Arc<FontContext> {
    fn load_single_font_face_rule(
        &self,
        webview_id: WebViewId,
        font_face_rule: ServoArc<FontFaceRuleInfo>,
        callback: StylesheetWebFontLoadFinishedCallback,
        document_context: &WebFontDocumentContext,
    ) {
        let Some(sources) = font_face_rule.descriptors.src.as_ref() else {
            return;
        };

        let css_font_face_descriptors = CSSFontFaceDescriptors::from(&font_face_rule.descriptors);

        let initiator = FontFaceRuleInitiator {
            font_face_rule: font_face_rule.clone(),
            callback: callback.clone(),
        };

        self.start_loading_one_web_font(
            Some(webview_id),
            sources,
            css_font_face_descriptors,
            WebFontLoadInitiator::Stylesheet(Box::new(initiator)),
            document_context,
        );
    }
    fn rebuild_font_face_set(
        &self,
        webview_id: WebViewId,
        stylist: &Stylist,
        guards: &StylesheetGuards<'_>,
        callback: StylesheetWebFontLoadFinishedCallback,
        _document_context: &WebFontDocumentContext,
    ) -> WebFontSetDifference {
        let difference = {
            let mut rules = self.known_font_face_rules.lock();
            let difference = rules.diff_old_and_new_font_face_rules(stylist, guards);
            rules.loader = (!rules.contents.is_empty()).then_some((webview_id, callback));
            difference
        };
        for removed_rule in &difference.removed_font_faces {
            self.remove_single_font_face_rule(removed_rule, &mut self.web_fonts.write());
        }

        if !difference.is_empty() || difference.cascade_index_of_any_rule_changed {
            // Font matching may now yield different results, so invalidate resolved font groups.
            self.resolved_font_groups.write().clear();
        }

        if !difference.removed_font_faces.is_empty() {
            // Ensure that we clean up any WebRender resources on the next display list update.
            self.have_removed_web_fonts.store(true, Ordering::Relaxed);
        }

        difference
    }

    fn load_web_font_for_script(
        &self,
        webview_id: Option<WebViewId>,
        sources: SourceList,
        descriptors: CSSFontFaceDescriptors,
        finished_callback: ScriptWebFontLoadFinishedCallback,
        document_context: &WebFontDocumentContext,
    ) {
        let completion_handler = WebFontLoadInitiator::Script(finished_callback);
        self.start_loading_one_web_font(
            webview_id,
            &sources,
            descriptors,
            completion_handler,
            document_context,
        );
    }

    /// Called when a single URL for a `@font-face` failed to load.
    fn handle_web_font_request_failed(&self, url: ServoUrl) {
        let Some(subscribers) = self.currently_downloading_fonts.lock().remove(&url) else {
            return;
        };

        self.retry_web_font_sources(subscribers);
    }
}

impl FontContext {
    fn retry_web_font_sources(self: &Arc<Self>, subscribers: Vec<WebFontDownloadState>) {
        for subscriber in subscribers {
            // See if the font load was cancelled in the meantime
            if let WebFontLoadInitiator::Stylesheet(stylesheet_initiator) = &subscriber.initiator &&
                !self.is_font_active(&stylesheet_initiator.font_face_rule)
            {
                // This font load was cancelled.
                if self
                    .number_of_loading_web_fonts
                    .fetch_sub(1, Ordering::SeqCst) ==
                    1
                {
                    // This was the last loading font - we must inform the script thread that the load
                    // has finished because this an opportunity to resolve document.fonts.ready.
                    (stylesheet_initiator.callback)(WebFontLoadEvent::UnblockedFontReadyPromise);
                }
                continue;
            }

            self.process_next_web_font_source(subscriber);
        }
    }

    /// Removes all of the WebRender font resources that this `FontContext` created. This is for
    /// owners that don't have a layout thread to do it when they go away, such as workers.
    pub fn remove_all_webrender_resources(&self, painter_id: PainterId) {
        let (keys, instance_keys) = self.collect_unused_webrender_resources(true /* all */);
        self.paint_api
            .lock()
            .remove_unused_font_resources(painter_id, keys, instance_keys);
    }

    pub fn collect_unused_webrender_resources(
        &self,
        all: bool,
    ) -> (Vec<FontKey>, Vec<FontInstanceKey>) {
        if all {
            let mut webrender_font_keys = self.webrender_font_keys.write();
            let mut webrender_font_instance_keys = self.webrender_font_instance_keys.write();
            self.have_removed_web_fonts.store(false, Ordering::Relaxed);
            return (
                webrender_font_keys.drain().map(|(_, key)| key).collect(),
                webrender_font_instance_keys
                    .drain()
                    .map(|(_, key)| key)
                    .collect(),
            );
        }

        if !self.have_removed_web_fonts.load(Ordering::Relaxed) {
            return (Vec::new(), Vec::new());
        }

        // Lock everything to prevent adding new fonts while we are cleaning up the old ones.
        let web_fonts = self.web_fonts.write();
        let mut font_data = self.font_data.write();
        let _fonts = self.fonts.write();
        let _font_groups = self.resolved_font_groups.write();
        let mut skrifa_web_font_cache = self.skrifa_font_cache.web_fonts.write();
        let mut webrender_font_keys = self.webrender_font_keys.write();
        let mut webrender_font_instance_keys = self.webrender_font_instance_keys.write();

        let mut unused_identifiers: HashSet<FontIdentifier> =
            webrender_font_keys.keys().cloned().collect();
        // The built-in face belongs to the context, independently of the
        // page's CSS rule and script registrations. Drain it at teardown.
        unused_identifiers.remove(&HANGUL_ID);
        for templates in web_fonts.families.values() {
            templates.for_all_identifiers(|identifier| {
                unused_identifiers.remove(identifier);
            });
        }

        font_data.retain(|font_identifier, _| !unused_identifiers.contains(font_identifier));
        skrifa_web_font_cache
            .retain(|font_identifier, _| !unused_identifiers.contains(font_identifier));

        self.have_removed_web_fonts.store(false, Ordering::Relaxed);

        let mut removed_keys: FxHashSet<FontKey> = FxHashSet::default();
        webrender_font_keys.retain(|identifier, font_key| {
            if unused_identifiers.contains(identifier) {
                removed_keys.insert(*font_key);
                false
            } else {
                true
            }
        });

        let mut removed_instance_keys: HashSet<FontInstanceKey> = HashSet::new();
        webrender_font_instance_keys.retain(|font_param, instance_key| {
            if removed_keys.contains(&font_param.font_key) {
                removed_instance_keys.insert(*instance_key);
                false
            } else {
                true
            }
        });

        (
            removed_keys.into_iter().collect(),
            removed_instance_keys.into_iter().collect(),
        )
    }

    /// Returns `true` if any font templates were removed.
    fn remove_single_font_face_rule(
        &self,
        font_face_rule: &ServoArc<FontFaceRuleInfo>,
        font_store: &mut FontStore,
    ) -> bool {
        let Some(family) = font_face_rule.descriptors.font_family.as_ref() else {
            return false;
        };

        let lowercase_family_name: LowercaseFontFamilyName = family.name.clone().into();
        let Some(known_family) = font_store.families.get_mut(&lowercase_family_name) else {
            return false;
        };
        if !known_family.remove_template_for_font_face_rule(font_face_rule) {
            return false;
        }
        self.fonts.write().retain(|key, _| {
            !key.face_rule.as_ref().is_some_and(|rule| ServoArc::ptr_eq(&rule.0, font_face_rule))
        });

        true
    }

    /// Retain the usable face if script keeps the FontFace after its rule is removed.
    pub fn standalone_font_from_rule(
        &self,
        family_name: LowercaseFontFamilyName,
        template: FontTemplate,
    ) -> ScriptFont {
        let data = self.get_font_data(&template.identifier);
        ScriptFont::new(family_name, template, data)
    }

    pub fn register_script_font(&self, font: &ScriptFont) {
        // Use the same lock order as collect_unused_webrender_resources.
        let mut web_fonts = self.web_fonts.write();
        let identifier = font.template.identifier();
        if let Some(data) = &font.data {
            self.font_data.write().entry(identifier.clone()).or_insert_with(|| data.clone());
        } else if !matches!(*identifier, FontIdentifier::Local(_)) {
            // Never expose a template without data to the renderer.
            return;
        }
        web_fonts
            .families
            .entry(font.family_name.clone())
            .or_default()
            .add_script_template(&font.template);
        drop(web_fonts);
        self.invalidate_font_groups_after_web_font_load();
    }

    /// Remove exactly the script registrations in this batch. A CSS rule or
    /// another script face can still be using the same physical font.
    pub fn unregister_script_fonts(&self, fonts: &[ScriptFont]) -> bool {
        if fonts.is_empty() {
            return false;
        }
        let mut removed = FxHashSet::default();
        let mut web_fonts = self.web_fonts.write();
        for font in fonts {
            let Some(family) = web_fonts.families.get_mut(&font.family_name) else {
                continue;
            };
            if family.remove_script_template(&font.template) {
                removed.insert(font.template.identifier().clone());
                if family.templates.is_empty() {
                    web_fonts.families.remove(&font.family_name);
                }
            }
        }
        if removed.is_empty() {
            return false;
        }
        self.fonts.write().retain(|key, _| {
            key.face_rule.is_some() || !removed.contains(&key.font_identifier)
        });
        // A never-painted script face may have no renderer key to collect.
        // Evict its context data as soon as the last registration goes away.
        for family in web_fonts.families.values() {
            family.for_all_identifiers(|id| {
                removed.remove(id);
            });
            if removed.is_empty() {
                break;
            }
        }
        if !removed.is_empty() {
            let mut data = self.font_data.write();
            let mut cache = self.skrifa_font_cache.web_fonts.write();
            for id in &removed {
                data.remove(id);
                cache.remove(id);
            }
            drop(cache);
            drop(data);
            self.have_removed_web_fonts.store(true, Ordering::Relaxed);
        }
        self.resolved_font_groups.write().clear();
        true
    }

    pub fn construct_web_font_from_data(
        &self,
        data: &[u8],
        descriptors: CSSFontFaceDescriptors,
    ) -> Option<ScriptFont> {
        let font_data = WebFontData::sanitize(data)
            .inspect_err(|error| {
                debug!(
                    "Sanitiser rejected FontFace font: family={} with {error:?}",
                    descriptors.family_name,
                );
            })
            .ok()?;

        let identifier = FontIdentifier::ArrayBuffer(Uuid::new_v4());
        let skrifa_font = SkrifaFont::new(Blob::Shared(Arc::new(font_data.data.clone())), 0)?;
        let descriptor = FontTemplateDescriptor::from_skrifa_font(&skrifa_font);
        let template = FontTemplate::new(identifier, descriptor, None);
        Some(ScriptFont::new(descriptors.family_name, template, Some(font_data)))
    }

    fn start_loading_one_web_font(
        self: &Arc<FontContext>,
        webview_id: Option<WebViewId>,
        source_list: &SourceList,
        css_font_face_descriptors: CSSFontFaceDescriptors,
        completion_handler: WebFontLoadInitiator,
        document_context: &WebFontDocumentContext,
    ) {
        self.number_of_loading_web_fonts
            .fetch_add(1, Ordering::SeqCst);

        // Reverse only here so popping a source preserves the author's order.
        // Each rule needs an outcome even if the URL was loaded for this family
        // earlier. Concurrent downloads of the same URL already share a request.
        let sources: Vec<Source> = source_list
            .0
            .iter()
            .rev()
            .filter(|source| Self::is_supported_web_font_source(source))
            .cloned()
            .collect();

        // Local lookup uses IPC, which isn't available later on the router thread.
        // Resolve each distinct local source only once, including misses.
        // TODO: Match full PostScript names instead of family names.
        let mut local_fonts = FxHashMap::default();
        for source in &sources {
            if let Source::Local(family_name) = source {
                local_fonts.entry(family_name.name.clone()).or_insert_with(|| {
                    let family = SingleFontFamily::FamilyName(FamilyName {
                        name: family_name.name.clone(),
                        syntax: FontFamilyNameSyntax::Quoted,
                    });
                    self.system_font_service_proxy
                        .find_matching_font_templates(None, &family)
                        .first()
                        .cloned()
                });
            }
        }

        self.process_next_web_font_source(WebFontDownloadState::new(
            webview_id,
            self.clone(),
            css_font_face_descriptors,
            completion_handler,
            sources,
            local_fonts,
            document_context.clone(),
        ));
    }

    pub(crate) fn process_next_web_font_source(
        self: &Arc<Self>,
        mut state: WebFontDownloadState,
    ) {
        // A page can provide arbitrarily many unusable sources. Local misses
        // and malformed URLs should not recurse or leave the load pending.
        while let Some(source) = state.remaining_sources.pop() {
            match source {
                Source::Url(source) => {
                    let Some(url) = source.url.url() else {
                        continue;
                    };
                    let family = state.css_font_face_descriptors.family_name.clone();
                    RemoteWebFontDownloader::download(url.clone(), self.clone(), family, state);
                    return;
                },
                Source::Local(family) => {
                    let Some(Some(local)) = state.local_fonts.get(&family.name) else {
                        continue;
                    };
                    if let Ok(template) = FontTemplate::new_for_local_web_font(
                        local.clone(),
                        &state.css_font_face_descriptors,
                        state.initiator.font_face_rule().cloned(),
                    ) {
                        state.handle_web_font_load_success(template, None);
                        return;
                    }
                },
            }
        }
        state.handle_web_font_load_failure();
    }

    /// Resolves the value of `font-variant-alternates` to a set of OpenType features to apply.
    pub fn resolve_font_variant_alternate_identifiers_for(
        &self,
        font: &FontRef,
        alternates: &FontVariantAlternates,
        stylist: &Stylist,
    ) -> ResolvedFontVariantAlternates {
        let mut resolved_alternates = ResolvedFontVariantAlternates::default();
        if alternates.is_empty() {
            return resolved_alternates;
        }
        let Some(family_name) = font.family_name() else {
            return resolved_alternates;
        };

        for alternate in alternates.iter() {
            match alternate {
                VariantAlternates::Stylistic(stylistic) => {
                    let Some(FontFeatureValue::Single(value)) = self
                        .look_up_font_feature_alternate_name(
                            family_name.clone(),
                            AlternateKindRequiringResolution::Stylistic,
                            stylistic.0.clone(),
                            stylist,
                        )
                    else {
                        continue;
                    };

                    resolved_alternates.stylistic = Some(value);
                },
                VariantAlternates::Styleset(styleset_list) => {
                    for styleset in styleset_list.iter() {
                        let Some(FontFeatureValue::Vector(value)) = self
                            .look_up_font_feature_alternate_name(
                                family_name.clone(),
                                AlternateKindRequiringResolution::Styleset,
                                styleset.0.clone(),
                                stylist,
                            )
                        else {
                            continue;
                        };

                        resolved_alternates.styleset.extend(value.0.iter());
                    }
                },
                VariantAlternates::CharacterVariant(character_variant_list) => {
                    for character_variant in character_variant_list.iter() {
                        let Some(FontFeatureValue::Pair(value)) = self
                            .look_up_font_feature_alternate_name(
                                family_name.clone(),
                                AlternateKindRequiringResolution::CharacterVariant,
                                character_variant.0.clone(),
                                stylist,
                            )
                        else {
                            continue;
                        };

                        resolved_alternates.character_variant.push(value);
                    }
                },
                VariantAlternates::Swash(swash) => {
                    let Some(FontFeatureValue::Single(value)) = self
                        .look_up_font_feature_alternate_name(
                            family_name.clone(),
                            AlternateKindRequiringResolution::Swash,
                            swash.0.clone(),
                            stylist,
                        )
                    else {
                        continue;
                    };

                    resolved_alternates.swash = Some(value);
                },
                VariantAlternates::Ornaments(ornaments) => {
                    let Some(FontFeatureValue::Single(value)) = self
                        .look_up_font_feature_alternate_name(
                            family_name.clone(),
                            AlternateKindRequiringResolution::Ornaments,
                            ornaments.0.clone(),
                            stylist,
                        )
                    else {
                        continue;
                    };

                    resolved_alternates.ornaments = Some(value);
                },
                VariantAlternates::Annotation(annotation) => {
                    let Some(FontFeatureValue::Single(value)) = self
                        .look_up_font_feature_alternate_name(
                            family_name.clone(),
                            AlternateKindRequiringResolution::Annotation,
                            annotation.0.clone(),
                            stylist,
                        )
                    else {
                        continue;
                    };

                    resolved_alternates.annotation = Some(value);
                },
                VariantAlternates::HistoricalForms => {
                    resolved_alternates.historical_forms = true;
                },
            }
        }

        resolved_alternates
    }

    /// Resolves a single component of `font-variant-alternates`, like `stylistic(foobar)` to a font-specific
    /// set of OpenType features to apply.
    ///
    /// If the map of `@font-feature-values` rules has not yet been computed then this method
    /// will compute it.
    fn look_up_font_feature_alternate_name(
        &self,
        family_name: Atom,
        kind: AlternateKindRequiringResolution,
        name: Atom,
        stylist: &Stylist,
    ) -> Option<FontFeatureValue> {
        // First, check if the map was initialized previously.
        let read_guard = self.font_feature_value_map.read();
        if let Some(map) = &*read_guard {
            // This is the cheap case, we just need to read from the map
            map.lookup(family_name, kind, name)
        } else {
            // Map was not initialized yet - need to acquire a mutable guard and initialize it.
            drop(read_guard);
            let mut write_guard = self.font_feature_value_map.write();
            if let Some(map) = &*write_guard {
                // We lost a race, some other thread initialized the map while we were waiting
                // on the lock.
                return map.lookup(family_name, kind, name);
            }

            log::debug!("Initializing @font-feature-values map");
            let mut map = FontFeatureValueMap::default();
            stylist
                .iter_extra_data_origins_rev()
                .flat_map(|(extra_data, _)| extra_data.font_feature_values.iter())
                .for_each(|(rule, _)| map.add_rule(rule));
            let map = &*write_guard.insert(map);
            // Finally, perform the actual lookup
            map.lookup(family_name, kind, name)
        }
    }

    pub fn invalidate_font_feature_values_map(&self) {
        self.font_feature_value_map.write().take();
    }
}

pub(crate) type ScriptWebFontLoadFinishedCallback =
    Box<dyn FnOnce(Option<ScriptFont>) + Send>;

#[derive(MallocSizeOf)]
pub(crate) struct FontFaceRuleInitiator {
    #[conditional_malloc_size_of]
    font_face_rule: ServoArc<FontFaceRuleInfo>,
    #[ignore_malloc_size_of = "dyn Fn"]
    callback: StylesheetWebFontLoadFinishedCallback,
}

#[derive(MallocSizeOf)]
pub(crate) enum WebFontLoadInitiator {
    Stylesheet(Box<FontFaceRuleInitiator>),
    Script(#[ignore_malloc_size_of = "dyn Fn"] ScriptWebFontLoadFinishedCallback),
}

impl WebFontLoadInitiator {
    pub(crate) fn font_face_rule(&self) -> Option<&ServoArc<FontFaceRuleInfo>> {
        match self {
            Self::Stylesheet(initiator) => Some(&initiator.font_face_rule),
            Self::Script(_) => None,
        }
    }
}

struct RemoteWebFontDownloader {
    /// The URL of the font currently being loaded.
    url: ServoArc<Url>,
    web_font_family_name: LowercaseFontFamilyName,
    response_valid: bool,
    /// The data that has been received from the network thread so far.
    response_data: Vec<u8>,
    document_context: WebFontDocumentContext,
    font_context: Arc<FontContext>,
}

enum DownloaderResponseResult {
    InProcess,
    Finished,
    Failure,
}

impl RemoteWebFontDownloader {
    fn download(
        url: ServoArc<Url>,
        font_context: Arc<FontContext>,
        web_font_family_name: LowercaseFontFamilyName,
        state: WebFontDownloadState,
    ) {
        // https://drafts.csswg.org/css-fonts/#font-fetching-requirements
        let webview_id = state.webview_id;
        let document_context = state.document_context.clone();
        if !font_context.handle_web_font_request_started(url.clone().into(), state) {
            // This URL is already being fetched for another font, and we will be
            // notified when that request completes.
            return;
        }

        let request = RequestBuilder::new(
            webview_id,
            UrlWithBlobClaim::from_url_without_having_claimed_blob(url.clone().into()),
            Referrer::ReferrerUrl(document_context.document_url.clone()),
        )
        .destination(Destination::Font)
        .mode(RequestMode::CorsMode)
        .credentials_mode(CredentialsMode::CredentialsSameOrigin)
        .service_workers_mode(ServiceWorkersMode::All)
        .policy_container(document_context.policy_container.clone())
        .client(document_context.request_client.clone());

        let core_resource_thread_clone = font_context.resource_threads.lock().clone();

        debug!("Loading @font-face {} from {}", web_font_family_name, url);
        let mut downloader = Self {
            url,
            web_font_family_name,
            response_valid: false,
            response_data: Vec::new(),
            document_context,
            font_context: font_context.clone(),
        };

        fetch_async(
            &core_resource_thread_clone,
            request,
            None,
            Box::new(move |response_message| {
                match downloader.handle_web_font_fetch_message(response_message) {
                    DownloaderResponseResult::InProcess => {},
                    DownloaderResponseResult::Finished => {
                        downloader.process_downloaded_font_and_signal_completion()
                    },
                    DownloaderResponseResult::Failure => {
                        font_context.handle_web_font_request_failed(downloader.url.clone().into());
                    },
                }
            }),
        )
    }

    /// After a download finishes, try to process the downloaded data, returning true if
    /// the font is added successfully to the [`FontContext`] or false if it isn't.
    fn process_downloaded_font_and_signal_completion(&mut self) {
        let font_data = std::mem::take(&mut self.response_data);
        trace!(
            "Downloaded @font-face {} ({} bytes)",
            self.web_font_family_name,
            font_data.len()
        );

        let font_data = match WebFontData::sanitize(&font_data) {
            Ok(sanitized) => sanitized,
            Err(error) => {
                debug!(
                    "Sanitiser rejected web font url={:?} with {error:?}",
                    self.url.as_str(),
                );
                return self
                    .font_context
                    .handle_web_font_request_failed(self.url.clone().into());
            },
        };

        let url: ServoUrl = self.url.clone().into();
        self.font_context
            .handle_web_font_request_succeeded(font_data, url);
    }

    fn handle_web_font_fetch_message(
        &mut self,
        response_message: FetchResponseMsg,
    ) -> DownloaderResponseResult {
        match response_message {
            FetchResponseMsg::ProcessRequestBody(..) => DownloaderResponseResult::InProcess,
            FetchResponseMsg::ProcessCspViolations(_request_id, violations) => {
                self.document_context
                    .csp_handler
                    .process_violations(violations);
                DownloaderResponseResult::InProcess
            },
            FetchResponseMsg::ProcessResponse(_, meta_result) => {
                trace!(
                    "@font-face {} metadata ok={:?}",
                    self.web_font_family_name,
                    meta_result.is_ok()
                );
                self.response_valid = meta_result.is_ok();
                DownloaderResponseResult::InProcess
            },
            FetchResponseMsg::ProcessResponseChunk(_, new_bytes) => {
                trace!(
                    "@font-face {} chunk={:?}",
                    self.web_font_family_name, new_bytes
                );
                if self.response_valid {
                    self.response_data.extend(new_bytes)
                }
                DownloaderResponseResult::InProcess
            },
            FetchResponseMsg::ProcessResponseEOF(_, response, timing) => {
                trace!(
                    "@font-face {} EOF={:?}",
                    self.web_font_family_name, response
                );
                if response.is_err() || !self.response_valid {
                    return DownloaderResponseResult::Failure;
                }
                self.document_context
                    .network_timing_handler
                    .submit_timing(ServoUrl::from_url(self.url.as_ref().clone()), timing);
                DownloaderResponseResult::Finished
            },
            FetchResponseMsg::ProcessContentLength(_request_id, size) => {
                self.response_data
                    .reserve(size.saturating_sub(self.response_data.len()));
                DownloaderResponseResult::InProcess
            },
        }
    }
}

// Several @font-face rules may reference one binary or local font with
// different size and baseline overrides. Keep sharing the underlying file
// and parsed font, but never reuse a sized instance across those rules.
#[derive(Clone)]
struct FaceRuleKey(ServoArc<FontFaceRuleInfo>);

impl PartialEq for FaceRuleKey {
    fn eq(&self, other: &Self) -> bool {
        ServoArc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for FaceRuleKey {}

impl Hash for FaceRuleKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::ptr::hash(&*self.0, state);
    }
}

impl std::fmt::Debug for FaceRuleKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("@font-face")
    }
}

#[derive(Clone, Debug, Eq, Hash, MallocSizeOf, PartialEq)]
pub(crate) struct FontCacheKey {
    font_identifier: FontIdentifier,
    font_descriptor: FontDescriptor,
    #[ignore_malloc_size_of = "The originating face rule is counted by the font template."]
    face_rule: Option<FaceRuleKey>,
}

#[derive(Debug, MallocSizeOf)]
struct FontGroupCacheKey {
    #[ignore_malloc_size_of = "This is also stored as part of styling."]
    style: ServoArc<FontStyleStruct>,
    size: Au,
}

impl PartialEq for FontGroupCacheKey {
    fn eq(&self, other: &FontGroupCacheKey) -> bool {
        self.style == other.style && self.size == other.size
    }
}

impl Eq for FontGroupCacheKey {}

impl Hash for FontGroupCacheKey {
    fn hash<H>(&self, hasher: &mut H)
    where
        H: Hasher,
    {
        self.style.hash.hash(hasher)
    }
}

/// Rank an unloaded CSS font by the same width, style and weight rules
/// used for loaded templates, before considering character coverage.
/// Missing descriptors use their CSS defaults. Avoid cloning the family
/// name and unicode ranges for every comparison.
pub fn stylesheet_face_distance(
    descriptors: &FontFaceRuleDescriptors,
    width: FontWidth,
    style: FontStyle,
    weight: FontWeight,
) -> FontMatchDistance {
    let mut candidate = FontTemplateDescriptor::default();
    if let Some(range) = descriptors.font_weight.as_ref().and_then(|value| value.compute()) {
        candidate.weight = range;
    }
    if let Some(range) = descriptors.font_width.as_ref().and_then(|value| value.compute()) {
        candidate.width = range;
    }
    if let Some(range) = descriptors.font_style.as_ref().and_then(|value| value.compute()) {
        candidate.style = range;
    }
    candidate.distance_from_style(width, style, weight)
}

/// A family cache can be shared by multiple text runs. A rule is requested
/// once, and only if a shaped character intersects its unicode-range.
#[derive(MallocSizeOf)]
pub(crate) struct StylesheetCandidate {
    #[conditional_malloc_size_of]
    rule: ServoArc<FontFaceRuleInfo>,
    #[conditional_malloc_size_of]
    demanded: Arc<AtomicBool>,
}

impl StylesheetCandidate {
    pub(crate) fn demand(&self, context: &FontContext, character: Option<char>) {
        if self.demanded.load(Ordering::Relaxed) {
            return;
        }
        if let (Some(ch), Some(ranges)) = (character, &self.rule.descriptors.unicode_range) &&
            !ranges.iter().any(|range| range.start <= ch as u32 && ch as u32 <= range.end)
        {
            return;
        }
        if !self.demanded.swap(true, Ordering::Release) &&
            !context.pending_font_requests.swap(true, Ordering::AcqRel) &&
            let Some(notify) = context.request_notification.lock().as_ref()
        {
            notify();
        }
    }
}

#[derive(Default, MallocSizeOf)]
struct KnownFontFaceRules {
    /// Used to distinguish new, incoming `@font-face` rules from existing ones.
    ///
    /// Generations alternate between true and false, which is enough to tell one generation apart from
    /// the next.
    generation: bool,
    /// Maps from a font family name to a list of `@font-face` rules declaring fonts
    /// that belong to said family.
    contents: HashMap<LowercaseFontFamilyName, Vec<KnownFontFaceRule>>,
    #[ignore_malloc_size_of = "Shared with layout's stylesheet font callback"]
    loader: Option<(WebViewId, StylesheetWebFontLoadFinishedCallback)>,
    has_completions: bool,
}

#[derive(MallocSizeOf)]
struct KnownFontFaceRule {
    #[conditional_malloc_size_of]
    font_face_rule_entry: ServoArc<FontFaceRuleInfo>,
    /// Shared with the lazy family template cache, one bit per CSS rule.
    #[conditional_malloc_size_of]
    demanded: Arc<AtomicBool>,
    started: bool,
    delivered: bool,
    // One result per active rule. Removing a rule also drops any undelivered result.
    completion: Option<Result<Box<(LowercaseFontFamilyName, FontTemplate)>, ()>>,
    generation: bool,
}

#[derive(Clone, MallocSizeOf)]
struct FontFaceRuleWithOrigin {
    #[conditional_malloc_size_of]
    rule: ServoArc<LockedFontFaceRule>,
    origin: Origin,
}

impl FontFaceRuleWithOrigin {
    fn new(rule: ServoArc<LockedFontFaceRule>, origin: Origin) -> Self {
        Self { rule, origin }
    }

    fn read_with<'a>(&'a self, guards: &'a StylesheetGuards) -> &'a FontFaceRule {
        match self.origin {
            Origin::Author => self.rule.read_with(guards.author),
            Origin::UserAgent | Origin::User => self.rule.read_with(guards.ua_or_user),
        }
    }
}

impl KnownFontFaceRules {
    /// Computes the difference between the `@font-face `rules that are currently in effect
    /// and the ones that the `Stylist` knows about. The caller is notified about new or removed rules
    /// with callbacks.
    fn diff_old_and_new_font_face_rules(
        &mut self,
        stylist: &Stylist,
        guards: &StylesheetGuards<'_>,
    ) -> WebFontSetDifference {
        let mut difference = WebFontSetDifference::default();
        self.generation = !self.generation;

        let font_face_rules_in_cascade_order = stylist
            .iter_extra_data_origins()
            .flat_map(|(extra_data, origin)| {
                extra_data.font_faces.iter().rev().zip(iter::repeat(origin))
            })
            .map(|((rule, _layer), origin)| FontFaceRuleWithOrigin::new(rule.clone(), origin));

        // First, find any *new* font families that were not defined previously
        let mut number_of_unchanged_rules = 0;
        let number_of_previously_known_rules: usize = self
            .contents
            .values()
            .map(|fonts_from_family| fonts_from_family.len())
            .sum();
        for (cascade_index, rule_with_origin) in font_face_rules_in_cascade_order.enumerate() {
            let borrowed_rule = rule_with_origin.read_with(guards);

            let Some(font_family) = borrowed_rule.descriptors.font_family.as_ref() else {
                // Per https://github.com/w3c/csswg-drafts/issues/1133 an @font-face rule
                // is valid as far as the CSS parser is concerned even if it doesn’t have
                // a font-family or src declaration.
                // However, both are required for the rule to represent an actual font face.
                continue;
            };
            if borrowed_rule.descriptors.src.is_none() {
                // @font-face rules without a src don't constitute usable font faces.
                continue;
            }

            let known_font_faces_for_family =
                self.contents.entry(font_family.name.clone().into()).or_default();

            let mut conflicting_declaration_with_higher_priority_exists = false;
            let mut index_of_existing_entry_for_this_rule = None;
            for (index, known_font_face) in known_font_faces_for_family.iter().enumerate() {
                // See if this is a entry for this @font-face that existed prior to the current update
                if ServoArc::ptr_eq(
                    &known_font_face.font_face_rule_entry.rule,
                    &rule_with_origin.rule,
                ) {
                    index_of_existing_entry_for_this_rule = Some(index);
                }

                // Check if there are existing declarations with higher priority that conflict
                if conflicting_declaration_with_higher_priority_exists {
                    // We already found one conflict, no need to search for more.
                    continue;
                }
                if known_font_face.generation != self.generation {
                    // This rule was not inserted yet during this update, so it was either removed or
                    // has lower priority than the one currently being inserted.
                    continue;
                }
                if font_face_rules_conflict(
                    &known_font_face.font_face_rule_entry.descriptors,
                    &borrowed_rule.descriptors,
                ) {
                    conflicting_declaration_with_higher_priority_exists = true;
                }
            }

            if let Some(index_of_existing_entry_for_this_rule) =
                index_of_existing_entry_for_this_rule
            {
                // This @font-face rule was already present in the cascade prior to this update.
                // But if during this update we inserted a rule with higher priority that overrides this one
                // then we should not update its generation so it will be dropped at the end.
                if conflicting_declaration_with_higher_priority_exists {
                    let stale_rule =
                        known_font_faces_for_family.remove(index_of_existing_entry_for_this_rule);
                    difference
                        .removed_font_faces
                        .push(stale_rule.font_face_rule_entry);
                } else {
                    number_of_unchanged_rules += 1;

                    let previous_cascade_index_of_this_rule = known_font_faces_for_family
                        [index_of_existing_entry_for_this_rule]
                        .font_face_rule_entry
                        .cascade_index
                        .swap(cascade_index, Ordering::SeqCst);
                    difference.cascade_index_of_any_rule_changed |=
                        previous_cascade_index_of_this_rule != cascade_index;
                    known_font_faces_for_family[index_of_existing_entry_for_this_rule].generation =
                        self.generation;
                }
            } else if conflicting_declaration_with_higher_priority_exists {
                // This (new) rule does not apply to the document because another rule with higher cascade priority
                // overrides it. We can simply ignore this declaration.
                continue;
            } else {
                // This is a new rule that does not conflict with anything that previously existed, so insert it.
                let font_face_rule_entry = ServoArc::new(FontFaceRuleInfo {
                    cascade_index: AtomicUsize::new(cascade_index),
                    descriptors: borrowed_rule.descriptors.clone(),
                    rule: rule_with_origin.rule,
                });
                difference
                    .added_font_faces
                    .push(font_face_rule_entry.clone());
                known_font_faces_for_family.push(KnownFontFaceRule {
                    font_face_rule_entry,
                    demanded: Default::default(),
                    started: false,
                    delivered: false,
                    completion: None,
                    generation: self.generation,
                });
            }
        }

        if number_of_unchanged_rules == number_of_previously_known_rules {
            // This is the common case, where the new set of known @font-face rules is a superset of
            // the old one after applying the cascade. In this case there is nothing more to do,
            // because all old @font-face rules are still present.
            return difference;
        }

        // Remove all `@font-face` rules that were not updated - those no longer exist on the stylist.
        self.contents.retain(|_, known_font_faces_for_family| {
            known_font_faces_for_family
                .extract_if(.., |rule| rule.generation != self.generation)
                .for_each(|removed_rule| {
                    difference
                        .removed_font_faces
                        .push(removed_rule.font_face_rule_entry);
                });

            !known_font_faces_for_family.is_empty()
        });

        difference
    }
}

/// Returns `true` if the two `@font-face` rules cannot both apply at the same time.
///
/// Two font faces can coexist if they are different for the purposes of font matching:
/// <https://drafts.csswg.org/css-fonts-4/#font-matching-algorithm>
///
/// This method does assume that the family names have already been verified to be equal.
fn font_face_rules_conflict(
    first_rule: &FontFaceRuleDescriptors,
    second_rule: &FontFaceRuleDescriptors,
) -> bool {
    first_rule.font_width == second_rule.font_width &&
        first_rule.font_style == second_rule.font_style &&
        first_rule.font_weight == second_rule.font_weight &&
        first_rule.unicode_range == second_rule.unicode_range
}
