/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Text measurement for SVG DOM queries and pointing devices.
//! <https://svgwg.org/svg2-draft/text.html#TextLayoutAlgorithm>
use app_units::Au;
use fonts::{FontContext, FontRef, ShapedText, ShapingFlags, ShapingOptions};
use html5ever::{LocalName, ns};
use icu_locale_core::LanguageIdentifier;
use kurbo::{Affine, Point, Rect, Vec2};
use servo_arc::Arc as ServoArc;
use std::ops::Range;
use style::dom::OpaqueNode;
use style::properties::ComputedValues;
use style::values::computed::{FontVariantLigatures, TextAnchor};
use svgtypes::{LengthListParser, LengthUnit, NumberListParser};
use unicode_bidi::{BidiInfo, Level};
use unicode_script::Script;

use super::text_path::TextPath;
use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::root::DomRoot;
use crate::dom::characterdata::CharacterData;
use crate::dom::element::Element;
use crate::dom::node::{Node, NodeTraits};
use crate::dom::svg::hit_test::{display_none, resolve_style};
use crate::dom::svg::svggeometryelement::{length, resolve_length};
use crate::dom::text::Text;

pub(super) const MAX_UNITS: usize = 65536;
pub(super) const MAX_NODES: usize = 2048;

/// The SVG DOM indexes UTF-16 code units, while the shaper indexes Unicode
/// scalar values. One typographic character may cover several of either.
#[derive(Clone)]
pub(super) struct Cell {
    pub units: Range<usize>,
    pub source_start: (OpaqueNode, u32),
    pub source_end: (OpaqueNode, u32),
    pub start: Point,
    pub end: Point,
    pub bounds: Rect,
    pub rendered: bool,
    pub angle: f64,
    pub advance: f64,
}

#[derive(Default)]
pub(super) struct Metrics {
    pub cells: Vec<Cell>,
    pub count: usize,
}

#[derive(Default)]
struct Position {
    x: Option<f64>,
    y: Option<f64>,
    dx: f64,
    dy: f64,
    angle: f64,
}

struct PositionList {
    x: Vec<f64>,
    y: Vec<f64>,
    dx: Vec<f64>,
    dy: Vec<f64>,
    angle: Vec<f64>,
    first: usize,
}

impl PositionList {
    fn new(element: &Element, size: f64, first: usize, budget: &mut usize) -> Self {
        let mut numbers = |key: &str, reference: &str| {
            let Some(attr) = element.get_attribute_string_ref(&LocalName::from(key)) else {
                return Vec::new();
            };
            let value = attr.value();
            let raw: &str = value.as_ref();
            *budget = budget.saturating_sub(raw.len());
            if *budget == 0 {
                return Vec::new();
            }
            if key == "rotate" {
                return NumberListParser::from(raw)
                    .take(MAX_UNITS)
                    .map_while(Result::ok)
                    .filter(|x| x.is_finite())
                    .collect();
            }
            LengthListParser::from(raw)
                .take(MAX_UNITS)
                .map_while(|value| {
                    let value = value.ok()?;
                    let px = match value.unit {
                        LengthUnit::Em => value.number * size,
                        LengthUnit::Ex => value.number * size * 0.5,
                        _ => resolve_length(element, reference, value)?,
                    };
                    (px.is_finite() && px.abs() < 1e12).then_some(px)
                })
                .collect()
        };
        Self {
            x: numbers("x", "x"),
            y: numbers("y", "y"),
            dx: numbers("dx", "x"),
            dy: numbers("dy", "y"),
            angle: numbers("rotate", "rotate"),
            first,
        }
    }

    fn apply(&self, index: usize, position: &mut Position) {
        let i = index - self.first;
        if let Some(value) = self.x.get(i) {
            position.x = Some(*value);
        }
        if let Some(value) = self.y.get(i) {
            position.y = Some(*value);
        }
        if let Some(value) = self.dx.get(i) {
            position.dx = *value;
        }
        if let Some(value) = self.dy.get(i) {
            position.dy = *value;
        }
        if let Some(value) = self.angle.get(i).or_else(|| self.angle.last()) {
            position.angle = *value;
        }
    }
}

struct Letter {
    source: (OpaqueNode, u32),
    scalar: char,
    position: Position,
    owner: usize,
    selected: bool,
    start: usize,
}

#[derive(Clone, Copy, Default)]
enum Baseline {
    #[default]
    Alphabetic,
    Middle,
    Central,
    Hanging,
    Before,
    After,
}

struct Owner {
    path: Option<usize>,
    baseline: Baseline,
    space_preserve: bool,
    element: DomRoot<Element>,
    style: ServoArc<ComputedValues>,
    span: Range<usize>,
}

struct Builder {
    paths: Vec<Option<TextPath>>,
    path_segments: usize,
    letters: Vec<Letter>,
    units: usize,
    pending_space: bool,
    positions: Vec<PositionList>,
    owners: Vec<Owner>,
    bytes: usize,
    nodes: usize,
}

impl Builder {
    fn from_text(element: &Element, root: &Element, no_gc: &js::context::NoGC) -> Self {
        let mut builder = Builder {
            paths: Vec::new(),
            path_segments: 65536,
            letters: Vec::new(),
            owners: Vec::new(),
            positions: Vec::new(),
            bytes: 1024 * 1024,
            nodes: MAX_NODES,
            pending_space: false,
            units: 0,
        };
        builder.collect(element, no_gc, false, None, root);
        if builder.pending_space {
            builder.letters.pop();
        }
        builder
    }

    fn collect(
        &mut self,
        target: &Element,
        no_gc: &js::context::NoGC,
        parent_selected: bool,
        parent: Option<usize>,
        element: &Element,
    ) {
        if self.positions.len() >= 64 || self.units >= MAX_UNITS || self.bytes == 0 {
            return;
        }
        let Some(style) = resolve_style(element) else {
            return;
        };
        if display_none(element, &style) {
            return;
        }
        let selected = parent_selected || target == element;
        let first = self.letters.len();
        let size = f64::from(style.get_font().font_size.computed_size().px())
            / f64::from(style.effective_zoom.value());
        let owner = self.owners.len();
        let path = if &**element.local_name() == "textPath" {
            let id = self.paths.len();
            self.paths.push(TextPath::new(
                no_gc,
                element,
                size,
                &mut self.bytes,
                &mut self.path_segments,
            ));
            Some(id)
        } else {
            parent.and_then(|p| self.owners[p].path)
        };
        self.positions
            .push(PositionList::new(element, size, first, &mut self.bytes));
        let baseline = element
            .get_attribute_string_ref(&LocalName::from("dominant-baseline"))
            .map(|attr| match attr.value().as_ref() {
                "middle" => Baseline::Middle,
                "central" => Baseline::Central,
                "hanging" => Baseline::Hanging,
                "text-before-edge" | "text-top" => Baseline::Before,
                "text-after-edge" | "text-bottom" => Baseline::After,
                _ => Baseline::Alphabetic,
            })
            .unwrap_or_else(|| parent.map(|i| self.owners[i].baseline).unwrap_or_default());
        let space_preserve = element
            .attribute_str_ref(&ns!(xml), &LocalName::from("space"))
            .map(|attr| attr.value().as_ref() == "preserve")
            .unwrap_or_else(|| parent.is_some_and(|i| self.owners[i].space_preserve));
        use style::computed_values::white_space_collapse::T as WhiteSpaceCollapse;
        let preserve = space_preserve
            || matches!(
                style.get_inherited_text().white_space_collapse,
                WhiteSpaceCollapse::Preserve
                    | WhiteSpaceCollapse::BreakSpaces
                    | WhiteSpaceCollapse::PreserveSpaces
            );
        self.owners.push(Owner {
            path,
            element: DomRoot::from_ref(element),
            style,
            span: first..first,
            baseline,
            space_preserve,
        });
        for child in element.upcast::<Node>().children() {
            if self.units >= MAX_UNITS || self.bytes == 0 || self.nodes == 0 {
                break;
            }
            self.nodes -= 1;
            if let Some(text) = child.downcast::<Text>() {
                let data = text.upcast::<CharacterData>().data();
                if data.len() > self.bytes {
                    self.bytes = 0;
                    break;
                }
                self.bytes -= data.len();
                let source = child.to_opaque();
                let mut offset = 0;
                for ch in data.chars() {
                    let start = offset;
                    offset += ch.len_utf16() as u32;
                    if self.units >= MAX_UNITS {
                        break;
                    }
                    let whitespace = matches!(ch, ' ' | '\t' | '\r' | '\n');
                    if whitespace && !preserve {
                        if self.pending_space || self.letters.is_empty() {
                            continue;
                        }
                        self.pending_space = true;
                    } else {
                        self.pending_space = false;
                    }
                    let scalar = if whitespace { ' ' } else { ch };
                    let mut position = Position::default();
                    for list in &self.positions {
                        list.apply(self.letters.len(), &mut position);
                    }
                    self.letters.push(Letter {
                        source: (source, start),
                        scalar,
                        position,
                        owner,
                        selected,
                        start: self.units,
                    });
                    self.units += scalar.len_utf16();
                }
            } else if let Some(child) = child.downcast::<Element>() {
                if matches!(&**child.local_name(), "a" | "textPath" | "tspan") {
                    self.collect(target, no_gc, selected, Some(owner), child);
                }
            }
        }
        self.owners[owner].span.end = self.letters.len();
        self.positions.pop();
    }
}

struct Cluster {
    range: Range<usize>,
    level: Level,
    advance: f64,
    gap_after: f64,
    ascent: f64,
    descent: f64,
    x_height: f64,
}

struct Run {
    font: FontRef,
    script: Script,
    first: usize,
    level: Level,
}

impl Builder {
    fn shape(&self, context: &FontContext) -> Vec<Cluster> {
        let mut bytes = Vec::with_capacity(self.letters.len() + 1);
        let mut text = String::with_capacity(self.letters.len());
        for letter in &self.letters {
            bytes.push(text.len());
            text.push(letter.scalar);
        }
        bytes.push(text.len());
        let rtl = !self.owners[0].style.writing_mode.is_bidi_ltr();
        let levels = BidiInfo::new(&text, Some(if rtl { Level::rtl() } else { Level::ltr() }));
        let mut clusters = Vec::new();
        let mut i = 0;
        while i < self.letters.len() {
            let owner = self.letters[i].owner;
            let style = &self.owners[owner].style;
            let font_style = style.clone_font();
            let language = font_style._x_lang.0.clone();
            let fallback = LanguageIdentifier::try_from_locale_bytes(language.as_bytes())
                .unwrap_or(LanguageIdentifier::UNKNOWN)
                .language;
            let group = context.font_group(font_style);
            let mut run: Option<Run> = None;
            let mut finish = |run: Run, end: usize| {
                let word = &text[bytes[run.first]..bytes[end]];
                run.shape(word, style, &mut clusters);
            };
            while i < self.letters.len() && self.letters[i].owner == owner {
                let c = self.letters[i].scalar;
                let script = Script::from(c);
                let next = self.letters.get(i + 1).map(|l| l.scalar);
                let level = levels.levels[bytes[i]];
                if script == Script::Inherited && run.is_some() {
                    i += 1;
                    continue;
                }
                let font = group
                    .find_by_codepoint(context, c, next, fallback)
                    .or_else(|| group.first(context));
                let Some(font) = font else {
                    i += 1;
                    continue;
                };
                if let Some(current) = run.as_mut() {
                    if current.font == font
                        && current.level == level
                        && (current.script == script
                            || script == Script::Common
                            || current.script == Script::Common)
                    {
                        if current.script == Script::Common {
                            current.script = script;
                        }
                        i += 1;
                        continue;
                    }
                }
                if let Some(prev) = run.replace(Run {
                    font,
                    script,
                    first: i,
                    level,
                }) {
                    finish(prev, i);
                }
                i += 1;
            }
            if let Some(run) = run {
                finish(run, i);
            }
        }
        clusters
    }
}

impl Run {
    fn shape(self, text: &str, style: &ComputedValues, clusters: &mut Vec<Cluster>) {
        use style::computed_values::font_kerning::T as FontKerning;
        let font_style = style.get_font();
        let size = font_style.font_size.computed_size().into();
        let inherited = style.get_inherited_text();
        let letter_spacing = inherited.letter_spacing.0.to_used_value(size);
        let mut flags = ShapingFlags::empty();
        if self.level.is_rtl() {
            flags.insert(ShapingFlags::RTL_FLAG);
        }
        if font_style.font_kerning == FontKerning::None {
            flags.insert(ShapingFlags::DISABLE_KERNING_SHAPING_FLAG);
        }
        let options = ShapingOptions {
            letter_spacing,
            word_spacing: inherited.word_spacing.to_used_value(size),
            script: self.script,
            language: font_style._x_lang.0.clone(),
            language_override: None,
            ligatures: if letter_spacing == Au(0) {
                font_style.font_variant_ligatures
            } else {
                FontVariantLigatures::NONE
            },
            numeric: font_style.font_variant_numeric,
            east_asian: font_style.font_variant_east_asian,
            feature_settings: font_style.font_feature_settings.clone(),
            position: font_style.font_variant_position,
            alternates: Default::default(),
            flags,
        };
        let shaped = self.font.shape_text(text, &options);
        let zoom = f64::from(style.effective_zoom.value());
        let metrics = self.font.metrics();
        let ascent = metrics.ascent.to_f64_px() / zoom;
        let descent = metrics.descent.to_f64_px() / zoom;
        let x_height = metrics.x_height.to_f64_px() / zoom;
        let mut first = self.first;
        let mut leading = 0.;
        let run_start = clusters.len();
        let mut emit = |glyph: fonts::GlyphInfo<'_>| {
            let count = glyph.character_count().0 as usize;
            let advance = glyph.advance().to_f64_px() / zoom;
            if count == 0 {
                if clusters.len() > run_start {
                    if let Some(prev) = clusters.last_mut() {
                        prev.advance += advance;
                    }
                } else {
                    leading += advance;
                }
                return;
            }
            clusters.push(Cluster {
                range: first..first + count,
                level: self.level,
                advance: advance + leading,
                gap_after: 0.,
                ascent,
                descent,
                x_height,
            });
            first += count;
            leading = 0.;
        };
        if self.level.is_rtl() {
            shaped.glyphs().rev().for_each(&mut emit);
        } else {
            shaped.glyphs().for_each(&mut emit);
        }
    }
}

impl Builder {
    /// Handle nested textLength from inside out. Spacing belongs to gaps
    /// between clusters. Only spacingAndGlyphs changes the measured advance.
    fn adjust_lengths(&self, clusters: &mut [Cluster]) {
        for owner in self.owners.iter().rev() {
            let Some(Some(requested)) = length(&owner.element, "textLength") else {
                continue;
            };
            if !requested.is_finite() || requested <= 0. || requested > 1e12 {
                continue;
            }
            let start = clusters.partition_point(|c| c.range.start < owner.span.start);
            let end = clusters.partition_point(|c| c.range.start < owner.span.end);
            let subset = &mut clusters[start..end];
            let natural: f64 = subset.iter().map(|c| c.advance + c.gap_after).sum();
            if natural <= 0. {
                continue;
            }
            let scale = owner
                .element
                .get_attribute_string_value_with_namespace(&ns!(), &LocalName::from("lengthAdjust"))
                .as_deref()
                == Some("spacingAndGlyphs");
            if scale {
                let factor = requested / natural;
                for c in subset {
                    c.advance *= factor;
                    c.gap_after *= factor;
                }
            } else if subset.len() > 1 {
                let gaps = subset.len() - 1;
                let delta = (requested - natural) / gaps as f64;
                for c in &mut subset[..gaps] {
                    c.gap_after += delta;
                }
            }
        }
    }

    fn layout(&self, clusters: &[Cluster], selected: Range<usize>) -> Metrics {
        let mut cells = Vec::with_capacity(clusters.len().min(selected.len()));
        let mut pen = Point::ZERO;
        let mut first = 0;
        while first < clusters.len() {
            let mut end = first + 1;
            let path_at = |n: usize| self.owners[self.letters[clusters[n].range.start].owner].path;
            let path_id = path_at(first);
            if first > 0 && path_at(first - 1) != path_id {
                pen = if path_id.is_some() {
                    Point::ZERO
                } else {
                    path_at(first - 1)
                        .and_then(|id| self.paths[id].as_ref())
                        .and_then(TextPath::exit)
                        .unwrap_or(pen)
                };
            }
            while end < clusters.len() {
                let next = &self.letters[clusters[end].range.start];
                if next.position.x.is_some() || next.position.y.is_some() || path_at(end) != path_id
                {
                    break;
                }
                end += 1;
            }
            let chunk = &clusters[first..end];
            let start = &self.letters[chunk[0].range.start];
            let style = &self.owners[start.owner].style;
            let mode = style.writing_mode;
            let vertical = mode.is_vertical();
            let rtl = !mode.is_bidi_ltr();
            let backwards = vertical && mode.is_inline_tb() == rtl;
            let axis = if vertical {
                Vec2::new(0., if backwards { -1. } else { 1. })
            } else {
                Vec2::new(1., 0.)
            };
            let anchor = match style.get_inherited_svg().text_anchor {
                TextAnchor::Middle => 0.5,
                TextAnchor::Start => {
                    if rtl {
                        1.
                    } else {
                        0.
                    }
                }
                TextAnchor::End => {
                    if rtl {
                        0.
                    } else {
                        1.
                    }
                }
            };
            if let Some(x) = start.position.x {
                pen.x = x;
            }
            if let Some(y) = start.position.y {
                pen.y = y;
            }
            let width: f64 = chunk.iter().map(|c| c.advance + c.gap_after).sum();
            pen -= axis * (width * anchor);
            let levels: Vec<_> = chunk.iter().map(|c| c.level).collect();
            for index in BidiInfo::reorder_visual(&levels) {
                let cluster = &chunk[index];
                let letter = &self.letters[cluster.range.start];
                let pos = &letter.position;
                pen += Vec2::new(pos.dx, pos.dy);
                let destination = pen + axis * cluster.advance;
                let last = &self.letters[cluster.range.end - 1];
                if letter.selected {
                    let style = &self.owners[letter.owner].style;
                    let mode = style.writing_mode;
                    let upright = mode.is_upright()
                        || (vertical
                            && !mode.is_sideways()
                            && ShapedText::upright_in_mixed_text(letter.scalar));
                    let nominal_angle = if !vertical || upright {
                        0.
                    } else if backwards {
                        -90.
                    } else {
                        90.
                    };
                    let angle = pos.angle + nominal_angle;
                    let (start, end) = if cluster.level.is_rtl() {
                        (destination, pen)
                    } else {
                        (pen, destination)
                    };
                    let rect = if vertical {
                        let half = (cluster.ascent + cluster.descent) / 2.;
                        Rect::new(
                            pen.x - half,
                            pen.y.min(destination.y),
                            pen.x + half,
                            pen.y.max(destination.y),
                        )
                    } else {
                        // Baseline alignment moves the painted cell only. SVG
                        // position queries stay on the unshifted reference line.
                        let shift = match self.owners[letter.owner].baseline {
                            Baseline::Alphabetic => 0.,
                            Baseline::Middle => cluster.x_height / 2.,
                            Baseline::Central => (cluster.ascent - cluster.descent) / 2.,
                            Baseline::Hanging => cluster.ascent * 0.8,
                            Baseline::Before => cluster.ascent,
                            Baseline::After => -cluster.descent,
                        };
                        Rect::new(
                            pen.x,
                            pen.y + shift - cluster.ascent,
                            destination.x,
                            pen.y + shift + cluster.descent,
                        )
                        .abs()
                    };
                    let rotation = Affine::rotate_about(pos.angle.to_radians(), start);
                    let placement = if let Some(id) = path_id {
                        self.paths[id]
                            .as_ref()
                            .and_then(|path| path.placement(start.midpoint(end), axis))
                    } else {
                        Some((Affine::IDENTITY, 0.))
                    };
                    let (start, end, bounds, angle) = if let Some((matrix, delta)) = placement {
                        let transform = matrix * rotation;
                        (
                            matrix * start,
                            transform * end,
                            transform.transform_rect_bbox(rect),
                            angle + delta,
                        )
                    } else {
                        // Addressable characters beyond a path retain their
                        // indices, but have no rendered cell or hit area.
                        (Point::ZERO, Point::ZERO, Rect::ZERO, 0.)
                    };
                    let units = (letter.start - selected.start)
                        ..(last.start + last.scalar.len_utf16() - selected.start);
                    cells.push(Cell {
                        source_start: letter.source,
                        source_end: (
                            last.source.0,
                            last.source.1 + last.scalar.len_utf16() as u32,
                        ),
                        units,
                        start,
                        end,
                        rendered: placement.is_some(),
                        bounds,
                        angle,
                        advance: cluster.advance,
                    });
                }
                pen = destination + axis * cluster.gap_after;
                // Shaping can cross a relative offset on a ligature. Carry
                // that shift forward without splitting the shaped glyph.
                for letter in &self.letters[cluster.range.start + 1..cluster.range.end] {
                    pen += Vec2::new(letter.position.dx, letter.position.dy);
                }
            }
            first = end;
        }
        Metrics {
            cells,
            count: selected.len(),
        }
    }
}

impl super::svgtextcontentelement::SVGTextContentElement {
    /// HTML layout stores rendered text on each text node. Replaced SVG
    /// has no such fragments. Reuse its whitespace processing and source
    /// offsets once per selection, still respecting flat-tree traversal.
    pub(crate) fn selection_text(
        no_gc: &js::context::NoGC,
        start: (&Node, u32),
        end: (&Node, u32),
    ) -> Option<rustc_hash::FxHashMap<OpaqueNode, String>> {
        use super::svgelement::SVGElement;
        use super::svgtextelement::SVGTextElement;
        use style::computed_values::visibility::T as Visibility;
        use style::values::computed::UserSelect;

        if !start.0.is::<Text>() || !end.0.is::<Text>() || start == end {
            return None;
        }
        let root = start
            .0
            .ancestors()
            .take(64)
            .take_while(|node| node.is::<SVGElement>())
            .find(|node| node.is::<SVGTextElement>())?;
        if !root.is_ancestor_of(end.0) {
            return None;
        }
        for ancestor in root
            .ancestors()
            .take(64)
            .take_while(|n| n.is::<SVGElement>())
        {
            let element = ancestor.downcast::<Element>()?;
            if super::bounds::non_rendering_container(element)
                || display_none(element, resolve_style(element)?.as_ref())
            {
                return None;
            }
        }
        let element = root.downcast::<Element>()?;
        let builder = Builder::from_text(element, element, no_gc);
        let mut visible = vec![true; builder.units];
        if !builder.paths.is_empty() {
            let metrics = root.downcast::<Self>()?.metrics_after_layout(no_gc);
            visible.fill(false);
            for cell in &metrics.cells {
                if cell.rendered {
                    visible.get_mut(cell.units.clone())?.fill(true);
                }
            }
        }
        let mut text = rustc_hash::FxHashMap::<OpaqueNode, String>::default();
        let first = start.0.to_opaque();
        let last = end.0.to_opaque();
        for letter in builder.letters {
            let (node, offset) = letter.source;
            let style = &builder.owners[letter.owner].style;
            if (node == first && offset < start.1)
                || (node == last && offset >= end.1)
                || !visible[letter.start]
                || style.get_inherited_box().visibility != Visibility::Visible
                || style.get_ui().user_select == UserSelect::None
            {
                continue;
            }
            text.entry(node).or_default().push(letter.scalar);
        }
        Some(text)
    }
}

impl Metrics {
    pub(super) fn new(element: &Element, no_gc: &js::context::NoGC) -> Self {
        let node = element.upcast::<Node>();
        if !node.is_connected() {
            return Metrics::default();
        }
        let Some(root) = node
            .inclusive_ancestors(crate::dom::iterators::ShadowIncluding::No)
            .take(64)
            .find(|n| {
                n.downcast::<Element>()
                    .is_some_and(|e| &**e.local_name() == "text")
            })
        else {
            return Metrics::default();
        };
        let Some(root) = root.downcast::<Element>() else {
            return Metrics::default();
        };
        let builder = Builder::from_text(element, root, no_gc);
        let Some(first) = builder.letters.iter().find(|letter| letter.selected) else {
            return Metrics::default();
        };
        let Some(last) = builder.letters.iter().rev().find(|letter| letter.selected) else {
            return Metrics::default();
        };
        let selected = first.start..last.start + last.scalar.len_utf16();
        let mut clusters = builder.shape(&node.owner_window().font_context());
        if clusters.iter().any(|c| c.range.end > builder.letters.len()) {
            return Metrics::default();
        }
        builder.adjust_lengths(&mut clusters);
        builder.layout(&clusters, selected)
    }

    pub(super) fn cell(&self, index: u32) -> crate::dom::bindings::error::Fallible<&Cell> {
        self.cells
            .iter()
            .find(|cell| cell.units.contains(&(index as usize)))
            .ok_or(crate::dom::bindings::error::Error::IndexSize(None))
    }

    pub(super) fn length(&self, range: Range<usize>) -> crate::dom::bindings::num::Finite<f32> {
        let length: f64 = self
            .cells
            .iter()
            .filter(|cell| range.contains(&cell.units.start))
            .fold(0., |total, cell| total + cell.advance);
        crate::dom::bindings::num::Finite::new(length as f32).unwrap_or_default()
    }

    pub(super) fn bounds(&self) -> Option<Rect> {
        self.cells
            .iter()
            .filter(|c| c.rendered)
            .map(|c| c.bounds)
            .reduce(|a, b| a.union(b))
    }
}

impl malloc_size_of::MallocSizeOf for Metrics {
    fn size_of(&self, _: &mut malloc_size_of::MallocSizeOfOps) -> usize {
        self.cells.capacity() * std::mem::size_of::<Cell>()
    }
}
