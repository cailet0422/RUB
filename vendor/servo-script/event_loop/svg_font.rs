/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::sync::{Arc, Mutex, Weak};

use app_units::Au;
use fonts::{
    FallbackFontSelectionOptions, FontContext, FontDescriptor, FontFamilyDescriptor, FontRef,
    FontSearchScope, fallback_font_families,
};
use icu_locale_core::subtags::Language;
use net_traits::image_cache::FontResolver;
use resvg::usvg::{Font, FontFamily, FontStretch, FontStyle, fontdb};
use rustc_hash::FxHashMap;
use style::computed_values::font_optical_sizing::T as FontOpticalSizing;
use style::properties::longhands::font_variant_caps::computed_value::T as FontVariantCaps;
use style::values::computed::font::{
    FamilyName, FontFamilyNameSyntax, GenericFontFamily, SingleFontFamily,
};
use style::values::computed::{
    FontStyle as ServoFontStyle, FontSynthesis, FontWeight, FontWidth as ServoFontWidth,
};
use webrender_api::FontVariation;

/// usvg starts each tree with a copy-on-write font database. A numeric
/// face ID is local to that database and can alias a different font in
/// another tree. Match its original binary source, even across COW clones,
/// without extending the lifetime of any font data.
#[derive(MallocSizeOf)]
struct CachedFace {
    id: fontdb::ID,
    #[ignore_malloc_size_of = "Weak reference to the tree's source"]
    source: Weak<dyn AsRef<[u8]> + Send + Sync>,
}

impl CachedFace {
    fn load(font: &FontRef, database: &mut Arc<fontdb::Database>) -> Option<Self> {
        let data = font.font_data_and_index().ok()?;
        let bytes: Arc<dyn AsRef<[u8]> + Send + Sync> = Arc::new(data.data.clone());
        let source = Arc::downgrade(&bytes);
        let ids = Arc::make_mut(database).load_font_source(fontdb::Source::Binary(bytes));
        Some(Self {
            id: *ids.get(data.index as usize)?,
            source,
        })
    }

    fn matches(&self, database: &fontdb::Database) -> bool {
        database.face(self.id).is_some_and(|face| {
            matches!(&face.source, fontdb::Source::Binary(data)
                if Weak::ptr_eq(&self.source, &Arc::downgrade(data)))
        })
    }
}

/// Used to dynamically query fonts used in SVGs and insert them into the fontDB used when rasterizing.
#[derive(MallocSizeOf)]
pub struct SvgFontResolver {
    /// Cache for Font to ID
    font_id_cache: Mutex<FxHashMap<Font, CachedFace>>,
    fallback_id_cache: Mutex<FxHashMap<char, Vec<CachedFace>>>,
    #[conditional_malloc_size_of]
    context: Arc<FontContext>,
}

impl SvgFontResolver {
    pub(crate) fn new(context: Arc<FontContext>) -> Self {
        Self {
            font_id_cache: Mutex::new(FxHashMap::default()),
            fallback_id_cache: Mutex::new(FxHashMap::default()),
            context,
        }
    }

    /// Insert the font into the database in [`SvgFontResolver`] and into the cache.
    fn insert_into_database(
        &self,
        font: &Font,
        database: &mut Arc<fontdb::Database>,
    ) -> Option<fontdb::ID> {
        let font_descriptor = font_to_fontdescriptor(font);

        // usvg only asks for per-character fallback after loading a primary
        // face. A missing CSS family or an unsupported Fontconfig default
        // must not suppress the entire text run, including Korean glyphs.
        let requested = font.families().iter().map(|family| {
            FontFamilyDescriptor::new(fontfamily_to_singlefontfamily(family), FontSearchScope::Any)
        });
        let generic = FontFamilyDescriptor::new(
            SingleFontFamily::Generic(GenericFontFamily::None),
            FontSearchScope::Local,
        );
        let platform = std::iter::once_with(|| fallback_font_families(Default::default()))
            .flatten()
            .map(|name| FontFamilyDescriptor::new(
                SingleFontFamily::FamilyName(FamilyName {
                    name: name.into(),
                    syntax: FontFamilyNameSyntax::Quoted,
                }),
                FontSearchScope::Local,
            ));
        for family_descriptor in requested.chain([generic]).chain(platform) {

            let Some(font_template) = self
                .context
                .resolved_templates(&font_descriptor, &family_descriptor)
                .into_iter()
                .next()
            else {
                log::debug!(
                    "Cannot find matching font_template from font {font:?}, font-descriptor {font_descriptor:?}, family_descriptor: {family_descriptor:?}"
                );
                continue;
            };

            let Some(font_ref) = self.context.font(font_template, &font_descriptor) else {
                continue;
            };

            let Some(face) = CachedFace::load(&font_ref, database) else {
                continue;
            };
            let id = face.id;
            let mut cache = self.font_id_cache.lock().unwrap();
            if cache.len() >= 256 {
                cache.clear();
            }
            cache.insert(font.clone(), face);
            return Some(id);
        }

        None
    }
}

fn font_to_fontdescriptor(font: &Font) -> FontDescriptor {
    let style = match font.style() {
        FontStyle::Normal => ServoFontStyle::normal(),
        FontStyle::Italic => ServoFontStyle::ITALIC,
        FontStyle::Oblique => ServoFontStyle::OBLIQUE,
    };

    let width = match font.stretch() {
        FontStretch::UltraCondensed => ServoFontWidth::ULTRA_CONDENSED,
        FontStretch::ExtraCondensed => ServoFontWidth::EXTRA_CONDENSED,
        FontStretch::Condensed => ServoFontWidth::CONDENSED,
        FontStretch::SemiCondensed => ServoFontWidth::SEMI_CONDENSED,
        FontStretch::Normal => ServoFontWidth::NORMAL,
        FontStretch::SemiExpanded => ServoFontWidth::SEMI_EXPANDED,
        FontStretch::Expanded => ServoFontWidth::EXPANDED,
        FontStretch::ExtraExpanded => ServoFontWidth::EXTRA_EXPANDED,
        FontStretch::UltraExpanded => ServoFontWidth::ULTRA_EXPANDED,
    };

    let variation_settings = font
        .variations()
        .iter()
        .map(|variation| FontVariation {
            tag: u32::from_be_bytes(variation.tag),
            value: variation.value,
        })
        .collect();

    FontDescriptor {
        weight: FontWeight::from_float(font.weight() as f32),
        width,
        style,
        variant: FontVariantCaps::Normal,
        pt_size: Au::from_px(16),
        variation_settings,
        synthesis_weight: FontSynthesis::Auto,
        optical_sizing: FontOpticalSizing::Auto,
    }
}

fn fallback_descriptor() -> FontDescriptor {
    FontDescriptor {
        weight: FontWeight::normal(),
        width: ServoFontWidth::hundred(),
        style: ServoFontStyle::normal(),
        variant: FontVariantCaps::Normal,
        pt_size: Au::from_px(16),
        variation_settings: vec![],
        synthesis_weight: FontSynthesis::Auto,
        optical_sizing: FontOpticalSizing::Auto,
    }
}

fn fontfamily_to_singlefontfamily(family: &FontFamily) -> SingleFontFamily {
    match family {
        FontFamily::Serif => SingleFontFamily::Generic(GenericFontFamily::Serif),
        FontFamily::SansSerif => SingleFontFamily::Generic(GenericFontFamily::SansSerif),
        FontFamily::Cursive => SingleFontFamily::Generic(GenericFontFamily::Cursive),
        FontFamily::Fantasy => SingleFontFamily::Generic(GenericFontFamily::Fantasy),
        FontFamily::Monospace => SingleFontFamily::Generic(GenericFontFamily::Monospace),
        FontFamily::Named(name) => SingleFontFamily::FamilyName(FamilyName {
            name: name.as_str().into(),
            syntax: FontFamilyNameSyntax::Quoted,
        }),
    }
}

impl FontResolver for SvgFontResolver {
    fn resolve(&self, font: &Font, database: &mut Arc<fontdb::Database>) -> Option<fontdb::ID> {
        {
            let id_cache = self.font_id_cache.lock().unwrap();
            if let Some(face) = id_cache.get(font).filter(|face| face.matches(database)) {
                return Some(face.id);
            }
        }
        self.insert_into_database(font, database)
    }

    fn resolve_fallback(
        &self,
        character: char,
        excluded: &[fontdb::ID],
        database: &mut Arc<fontdb::Database>,
    ) -> Option<fontdb::ID> {
        {
            let id_cache = self.fallback_id_cache.lock().unwrap();
            if let Some(face) = id_cache.get(&character).and_then(|faces| {
                faces
                    .iter()
                    .find(|face| !excluded.contains(&face.id) && face.matches(database))
            }) {
                return Some(face.id);
            }
        }
        let fallback_options =
            FallbackFontSelectionOptions::new(character, None, Language::UNKNOWN);

        let descriptor = fallback_descriptor();
        let installed = fallback_font_families(fallback_options).into_iter().flat_map(|family| {
            let family = FontFamilyDescriptor::new(
                SingleFontFamily::FamilyName(FamilyName {
                    name: family.into(),
                    syntax: FontFamilyNameSyntax::Quoted,
                }),
                FontSearchScope::Any,
            );
            self.context.resolved_templates(&descriptor, &family)
        });
        let bundled = std::iter::once_with(|| FontContext::bundled_hangul_template(character));
        for font_template in installed.chain(bundled.flatten()) {
            let Some(font_ref) = self.context.font(font_template, &descriptor) else {
                continue;
            };
            if !font_ref.has_glyph_for(character) {
                continue;
            }

            let Some(face) = CachedFace::load(&font_ref, database) else {
                continue;
            };
            let id = face.id;
            if excluded.contains(&id) {
                continue;
            }
            let mut cache = self.fallback_id_cache.lock().unwrap();
            if cache.len() >= 2048 {
                cache.clear();
            }
            let faces = cache.entry(character).or_default();
            faces.retain(|face| face.matches(database));
            if faces.len() < 16 {
                faces.push(face);
            }
            return Some(id);
        }
        None
    }
}
