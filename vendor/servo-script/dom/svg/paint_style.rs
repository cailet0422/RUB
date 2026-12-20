/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Inline SVG is rasterized from a private XML snapshot. The rasterizer
//! cannot see rules outside that XML or inherit CSS from its HTML parent.

use html5ever::{LocalName, QualName, ns};
use style::attr::AttrValue;
use style::properties::{ComputedValues, LonghandId, NonCustomPropertyId, PropertyDeclarationId};
use style::rule_tree::CascadeOrigin;
use style::shared_lock::StylesheetGuards;
use style::values::computed::SVGPaintKind;

use crate::dom::element::Element;
use crate::dom::node::NodeTraits;
use crate::dom::svg::bounds::non_rendering_container;
use crate::dom::svg::hit_test::resolve_style_with_cache;

/// Only non-resource SVG presentation attributes. External references,
/// local paint servers and the original inline declarations stay in XML.
const PAINT: &[LonghandId] = {
    use LonghandId::*;
    &[
        Color,
        Fill,
        Stroke,
        FillOpacity,
        FillRule,
        StrokeOpacity,
        StrokeWidth,
        StrokeLinecap,
        StrokeLinejoin,
        StrokeMiterlimit,
        StrokeDasharray,
        StrokeDashoffset,
        Visibility,
        Display,
        Opacity,
        FontSize,
        FontWeight,
        FontStyle,
        FontFamily,
        TextAnchor,
        LetterSpacing,
        WordSpacing,
    ]
};

/// Return a bit mask of properties actually declared on this element.
/// Preserve inheritance through the serialized tree instead of putting
/// default fills and strokes on every shape (especially <use> sources).
fn declarations(element: &Element, style: &ComputedValues) -> u32 {
    let Some(rules) = style.rules.as_ref() else {
        return 0;
    };
    let document = element.owner_document();
    let locks = document.shared_style_locks();
    let guards = StylesheetGuards {
        author: &locks.author.read(),
        ua_or_user: &locks.ua_or_user.read(),
    };
    let mut mask = 0;
    for rule in rules.self_and_ancestors() {
        let level = rule.cascade_level();
        // SVG children have UA display:none to suppress HTML layout.
        // Presentation hints are already present in the serialized XML.
        if matches!(level.origin(), CascadeOrigin::UA | CascadeOrigin::PresHints) {
            continue;
        }
        let Some(source) = rule.style_source() else {
            continue;
        };
        let block = source.read(level.guard(&guards));
        for (i, id) in PAINT.iter().enumerate() {
            if block.contains(PropertyDeclarationId::Longhand(*id)) {
                mask |= 1 << i;
            }
        }
    }
    mask
}

#[derive(Default)]
pub(crate) struct SvgPaint {
    depth: usize,
    skipped: Option<usize>,
    // Valid only during this synchronous, bounded XML traversal. Never
    // reuse undisplayed ancestors across DOM edits or separate images.
    ancestors: style::traversal::UndisplayedStyleCache,
    nodes: usize,
    bytes: usize,
}

impl SvgPaint {
    pub(crate) fn close(&mut self) {
        if self.skipped == Some(self.depth) {
            self.skipped = None;
        }
        self.depth -= 1;
    }

    pub(crate) fn open(&mut self, element: &Element, attributes: &mut Vec<(QualName, AttrValue)>) {
        self.depth += 1;
        if self.skipped.is_some() || self.nodes >= 1024 || self.bytes >= 256 * 1024 {
            return;
        }
        if self.depth > 64 || element.namespace() != &ns!(svg) || non_rendering_container(element) {
            self.skipped = Some(self.depth);
            return;
        }
        self.nodes += 1;
        // resolve_style returns the primary unvisited style. Never read
        // visited_style or serialize CSS text, selectors, or URL values.
        // Stylo also inserts leaves. Retain at most one small batch of
        // otherwise unstyled nodes and their bounded ancestor chain.
        if self.ancestors.len() >= 128 {
            self.ancestors.clear();
        }
        // The outer SVG already has layout style. Its direct children
        // have no unstyled SVG ancestor, so flat icons need no cache.
        let cache = (self.depth > 2).then_some(&mut self.ancestors);
        let Some(style) = resolve_style_with_cache(element, cache) else {
            return;
        };
        let mask = declarations(element, &style);
        let root = self.depth == 1;
        let text = &**element.local_name() == "text";
        if mask == 0 && !root && !text {
            return;
        }
        let svg = style.get_inherited_svg();
        for (i, id) in PAINT.iter().copied().enumerate() {
            use LonghandId::*;
            let declared = mask & (1 << i) != 0;
            let inherit = (root && matches!(id, Color | Fill | Stroke))
                || (text && matches!(id, FontSize | FontWeight | FontFamily | FontStyle));
            if !declared && !inherit {
                continue;
            }
            if root && matches!(id, Opacity | Visibility | Display) {
                continue;
            }
            if id == Fill && !matches!(svg.fill.kind, SVGPaintKind::None | SVGPaintKind::Color(_))
                || id == Stroke
                    && !matches!(svg.stroke.kind, SVGPaintKind::None | SVGPaintKind::Color(_))
            {
                continue;
            }
            let name = NonCustomPropertyId::from(id).name();
            let attr = attributes
                .iter_mut()
                .find(|(q, _)| q.ns == ns!() && &*q.local == name);
            if attr.is_some() && !declared {
                continue;
            }
            let value = style.computed_value_to_string(PropertyDeclarationId::Longhand(id));
            if value.is_empty() || value.len() > 4096 || value.contains('\0') {
                continue;
            }
            if !declared
                && root
                && matches!(
                    (id, value.as_str()),
                    (Color | Fill, "rgb(0, 0, 0)") | (Stroke, "none")
                )
            {
                continue;
            }
            self.bytes += value.len() + name.len() + 4;
            // xml5ever escapes quotes and ampersands but permits a raw '<'
            // inside attributes. Keep the CSS value intact using a CSS escape
            // in a quoted family name, and reject it elsewhere.
            let value = if value.contains('<') {
                if id != FontFamily {
                    continue;
                }
                value.replace('<', "\\3c ")
            } else {
                value
            };
            let value = AttrValue::String(value);
            if let Some((_, old)) = attr {
                *old = value;
            } else {
                attributes.push((QualName::new(None, ns!(), LocalName::from(name)), value));
            }
        }
    }
}
