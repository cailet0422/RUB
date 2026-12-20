/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use layout_api::{LayoutDamage, LayoutElement, LayoutNode, PseudoElementChain};
use rustc_hash::{FxHashMap, FxHashSet};
use script::layout_dom::ServoLayoutNode;
use smallvec::SmallVec;
use style::computed_values::contain::T as Contain;
use style::counter_style::CounterStyle;
use style::data::ElementData;
use style::dom::{NodeInfo, OpaqueNode, TElement};
use style::properties::longhands::visibility::computed_value::T as Visibility;
use style::selector_parser::PseudoElement;
use style::stylesheets::Origin;
use style::values::computed::ContentVisibility;
use style::values::generics::counters::{Content, ContentItem};
use stylo_atoms::Atom;
use web_atoms::local_name;

use super::scope::{Counters, Name, Scope, Snapshot};
use crate::context::LayoutContext;
use crate::dom_traversal::NodeAndStyleInfo;

/// Box construction is parallel, but counter changes depend on tree
/// order. Compute the values after style and before parallel layout,
/// while the entire flat tree is available for a single ordered read.
/// Never retain DOM references or dereference addresses from an old tree.
#[derive(Default)]
pub(crate) struct CounterIndex {
    needed: AtomicBool,
    document_marker_rules: OnceLock<bool>,
    box_damage: AtomicBool,
    entries: OnceLock<Arc<Entries>>,
    /// Only existing labels affected indirectly by another element need
    /// extra damage. The set is discarded at the end of this reflow.
    changed: OnceLock<FxHashSet<OpaqueNode>>,
}

#[derive(Default)]
pub(crate) struct PreviousCounters(RefCell<Option<Arc<Entries>>>);

type Key = (OpaqueNode, PseudoElementChain);

/// Only explicit alternatives are retained. The accessibility tree may
/// be activated after box construction, when the stylesheet read guards
/// needed for custom counter styles are no longer available.
#[derive(Clone, Default, PartialEq)]
pub(crate) struct Alternative {
    pub before: String,
    pub replacement: Option<String>,
    pub after: String,
}

impl PreviousCounters {
    pub fn alternative(&self, node: OpaqueNode) -> Option<Arc<Alternative>> {
        self.0.borrow().as_ref()?.alternatives.get(&node).cloned()
    }
}

fn replacement_alternative<I>(content: &Content<I>) -> bool {
    matches!(content, Content::Items(items)
        if items.alt_start == 1 && items.items.len() > 1 &&
            matches!(items.items.first(), Some(ContentItem::Image(_))))
}

#[derive(Default, PartialEq)]
struct Entries {
    // Most markers belong directly to an element. Keep just its final
    // ordinal, with a separate map for pseudo-element chains.
    markers: FxHashMap<OpaqueNode, i32>,
    pseudo_markers: FxHashMap<Key, Snapshot>,
    generated: FxHashMap<(Key, usize), Snapshot>,
    history: Vec<Snapshot>,
    alternatives: FxHashMap<OpaqueNode, Arc<Alternative>>,
    rules: RuleUse,
}

/// A stylesheet or media query can change @counter-style without changing
/// the computed list-style-type or the counter value. Decimal and built-in
/// bullet markers cannot be overridden and need no additional work.
#[derive(Default, PartialEq)]
enum RuleUse {
    #[default]
    None,
    Redefinable,
    Custom,
}

impl RuleUse {
    fn observe(&mut self, context: &LayoutContext, style: &CounterStyle) {
        if *self == Self::Custom {
            return;
        }
        let CounterStyle::Name(name) = style else {
            return;
        };
        if name.0 == stylo_atoms::atom!("decimal") || style.is_bullet() {
            return;
        }
        *self = if super::custom::lookup(context, &name.0).is_some() {
            Self::Custom
        } else {
            Self::Redefinable
        };
    }
}

fn key(info: &NodeAndStyleInfo) -> Key {
    (info.node.opaque(), info.pseudo_element_chain())
}

fn numbered(style: &CounterStyle) -> bool {
    !style.is_bullet() && !matches!(style, CounterStyle::None | CounterStyle::String(_))
}

impl CounterIndex {
    /// UA rules style the marker but do not assign content or
    /// list-style-type. With no other rule for ::marker, its type comes
    /// from its originating element. Query the rule maps once per reflow,
    /// including selectors under cascade layers. Shadow trees and nested
    /// pseudo-elements are always handled separately.
    fn document_marker_rules(&self, context: &LayoutContext) -> bool {
        *self.document_marker_rules.get_or_init(|| {
            let data = context.style_context.stylist.cascade_data();
            [Origin::Author, Origin::User].into_iter().any(|origin| {
                data.borrow_for_origin(origin)
                    .normal_rules(&[PseudoElement::Marker])
                    .is_some()
            })
        })
    }

    /// Called during the existing style traversal. Most pages only need
    /// to check display and the presence of eager pseudo-elements.
    pub fn observe<E: TElement>(&self, context: &LayoutContext, element: E, data: &ElementData) {
        if !self.box_damage.load(Ordering::Relaxed)
            && LayoutDamage::from(data.damage).intersects(LayoutDamage::BoxDamage)
        {
            self.box_damage.store(true, Ordering::Relaxed);
        }
        if self.needed.load(Ordering::Relaxed) {
            return;
        }
        let Some(style) = data.styles.primary.as_ref() else {
            return;
        };
        let list = style.get_box().display.is_list_item()
            && (numbered(&style.get_list().list_style_type.0)
                || self.document_marker_rules(context)
                || element.containing_shadow().is_some()
                || element.shadow_root().is_some()
                || element.assigned_slot().is_some());
        if list
            || replacement_alternative(&style.get_counters().content)
            || data
                .styles
                .pseudos
                .as_optional_array()
                .is_some_and(|styles| {
                    styles.iter().flatten().any(|style| {
                        style.get_box().display.is_list_item()
                            || matches!(&style.get_counters().content, Content::Items(items)
                        if items.alt_start < items.items.len() || items.items.iter().any(|item| matches!(item,
                            ContentItem::Counter(..) | ContentItem::Counters(..))))
                    })
                })
        {
            self.needed.store(true, Ordering::Relaxed);
        }
    }

    /// Reuse immutable values for repaint-only changes. A CSS counter may
    /// change a following sibling outside the dirty subtree, so a changed
    /// value also requires rebuilding those boxes.
    pub fn prepare(
        &self,
        context: &LayoutContext,
        previous: &PreviousCounters,
        root: ServoLayoutNode<'_>,
        stylesheets_changed: bool,
        device_changed: bool,
        has_boxes: bool,
    ) -> bool {
        let mut previous = previous.0.borrow_mut();
        let marker_rules_changed = (stylesheets_changed || device_changed)
            && has_boxes
            && self.document_marker_rules(context);
        if previous.is_none() && !self.needed.load(Ordering::Relaxed) && !marker_rules_changed {
            return false;
        }
        let mut changed = false;
        let recheck_rules = stylesheets_changed
            || marker_rules_changed
            || (device_changed
                && previous
                    .as_ref()
                    .is_some_and(|entries| entries.rules != RuleUse::None));
        if previous.is_none() || self.box_damage.load(Ordering::Relaxed) || recheck_rules {
            let entries = Entries::collect(context, root);
            if has_boxes {
                let changed_nodes = entries.changed_nodes(previous.as_deref(), recheck_rules);
                if !changed_nodes.is_empty() {
                    changed = true;
                    let _ = self.changed.set(changed_nodes);
                }
            }
            if entries.markers.is_empty()
                && entries.pseudo_markers.is_empty()
                && entries.generated.is_empty()
                && entries.alternatives.is_empty()
            {
                *previous = None;
                return changed;
            }
            *previous = Some(Arc::new(entries));
        }
        if let Some(entries) = previous.as_ref() {
            let _ = self.entries.set(Arc::clone(entries));
        }
        changed
    }

    pub fn changed_nodes(&self) -> Option<&FxHashSet<OpaqueNode>> {
        self.changed.get()
    }

    pub fn marker(&self, info: &NodeAndStyleInfo) -> i32 {
        let Some(entries) = self.entries.get() else {
            return 0;
        };
        let key = key(info);
        if key.1.primary.is_none() {
            entries.markers.get(&key.0).copied().unwrap_or(0)
        } else {
            entries
                .pseudo_markers
                .get(&key)
                .map_or(0, |entry| entry.value)
        }
    }

    pub fn values(&self, info: &NodeAndStyleInfo, index: usize, all: bool) -> SmallVec<[i32; 1]> {
        let Some(entries) = self.entries.get() else {
            return SmallVec::from_buf([0]);
        };
        entries.values(info, index, all)
    }
}

enum Step<'dom> {
    Element(ServoLayoutNode<'dom>, usize, bool),
    Pseudo(ServoLayoutNode<'dom>, PseudoElement, usize),
    Leave(Scope),
}

impl Entries {
    fn values(&self, info: &NodeAndStyleInfo, index: usize, all: bool) -> SmallVec<[i32; 1]> {
        let snapshot = self
            .generated
            .get(&(key(info), index))
            .copied()
            .unwrap_or_default();
        if !all {
            return SmallVec::from_buf([snapshot.value]);
        }
        let mut output: SmallVec<[i32; 1]> = snapshot.ancestors(&self.history).collect();
        output.reverse();
        output
    }

    fn changed_nodes(&self, old: Option<&Self>, recheck_rules: bool) -> FxHashSet<OpaqueNode> {
        let mut changed = FxHashSet::default();
        let custom = recheck_rules
            && (self.rules == RuleUse::Custom
                || old.is_some_and(|old| old.rules == RuleUse::Custom));
        let history_changed = old.is_some_and(|old| old.history != self.history);
        for (key, current) in &self.markers {
            let prior = old.and_then(|old| old.markers.get(key));
            if custom || prior.is_some_and(|prior| prior != current) {
                changed.insert(*key);
            }
        }
        for (key, current) in &self.pseudo_markers {
            let prior = old.and_then(|old| old.pseudo_markers.get(key));
            if custom || prior.is_some_and(|prior| prior.value != current.value) {
                changed.insert(key.0);
            }
        }
        for (key, current) in &self.generated {
            let ((node, chain), _) = *key;
            let prior = old.and_then(|old| old.generated.get(key));
            // Unlike eager ::before/::after, lazily computed marker content
            // can appear or disappear without the host style changing.
            if custom
                || (recheck_rules && chain.innermost() == Some(PseudoElement::Marker))
                || prior.is_some_and(|prior| prior != current || history_changed)
            {
                changed.insert(node);
            }
        }
        if recheck_rules && let Some(old) = old {
            for &((node, chain), _) in old.generated.keys() {
                if chain.innermost() == Some(PseudoElement::Marker) {
                    changed.insert(node);
                }
            }
        }
        changed
    }

    fn collect(context: &LayoutContext, root: ServoLayoutNode<'_>) -> Self {
        let mut result = Self::default();
        let mut counters = Counters::default();
        // Only an automatic reversed start depends on future increments.
        // Keep these temporary references out of the retained marker map.
        let mut reversed = Vec::new();
        let mut alternatives = Vec::new();
        let mut steps = vec![Step::Element(root, 0, false)];
        let marker_rules = context.counters.document_marker_rules(context);
        let list_item = Atom::from("list-item");
        while let Some(step) = steps.pop() {
            let (info, depth, pseudo, has_pseudos, shadow) = match step {
                Step::Leave(scope) => {
                    counters.leave_children(scope);
                    continue;
                }
                Step::Element(node, depth, shadow) => {
                    let Some(element) = node.as_element() else {
                        continue;
                    };
                    if element.style_data().is_none() {
                        continue;
                    }
                    let data = element.element_data();
                    let Some(style) = data.styles.primary.as_ref() else {
                        continue;
                    };
                    let info = NodeAndStyleInfo::new(node, style.clone());
                    (
                        info,
                        depth,
                        false,
                        !data.styles.pseudos.is_empty(),
                        shadow || element.is_shadow_host(),
                    )
                }
                Step::Pseudo(node, pseudo, depth) => {
                    let Some(element) = node.as_element().and_then(|e| e.with_pseudo(pseudo))
                    else {
                        continue;
                    };
                    let style = element.style(&context.style_context);
                    if style.ineffective_content_property() {
                        continue;
                    }
                    (
                        NodeAndStyleInfo::new(element.as_node(), style),
                        depth,
                        true,
                        false,
                        false,
                    )
                }
            };
            let box_style = info.style.get_box();
            let display = box_style.display;
            if display.is_none() {
                continue;
            }
            if !display.is_contents() {
                apply_changes(&info, depth, &mut counters, &list_item);
            }
            if pseudo || replacement_alternative(&info.style.get_counters().content) {
                result.generated_values(context, &info, depth, &mut counters, &mut alternatives);
            }
            let visibility = *box_style.get_content_visibility();
            if visibility == ContentVisibility::Hidden {
                continue;
            }
            let isolated = !display.is_contents()
                && (box_style.get_contain().contains(Contain::STYLE)
                    || visibility == ContentVisibility::Auto
                    || box_style.get_container_type().is_size_container_type());
            // display:contents contributes no counter scope. Its children
            // share the parent and sibling scopes of the surrounding boxes.
            let child_depth = depth + usize::from(!display.is_contents());
            let scope =
                (!display.is_contents()).then(|| counters.enter_children(child_depth, isolated));
            if display.is_list_item() {
                // Box construction still styles and paints every marker.
                // Only resolve it twice if its content may be customized.
                let marker = if marker_rules || shadow || pseudo {
                    info.with_pseudo_element(context, PseudoElement::Marker)
                } else {
                    None
                };
                let style = marker.as_ref().map_or(&info.style, |marker| &marker.style);
                let list_type = &style.get_list().list_style_type.0;
                if numbered(list_type)
                    && marker.as_ref().is_none_or(|marker| {
                        matches!(marker.style.get_counters().content, Content::Normal)
                    })
                {
                    result.rules.observe(context, list_type);
                    let snapshot = counters.snapshot(Name::Marker, depth);
                    if pseudo {
                        result.pseudo_markers.insert(key(&info), snapshot);
                    } else {
                        let node = info.node.opaque();
                        result.markers.insert(node, snapshot.value);
                        if let Some(id) = snapshot.auto {
                            reversed.push((node, id));
                        }
                    }
                }
                if let Some(marker) = marker {
                    result.generated_values(
                        context,
                        &marker,
                        child_depth,
                        &mut counters,
                        &mut alternatives,
                    );
                }
            }
            if let Some(scope) = scope {
                if pseudo {
                    counters.leave_children(scope);
                } else {
                    steps.push(Step::Leave(scope));
                }
            }
            if pseudo {
                continue;
            }
            if has_pseudos {
                steps.push(Step::Pseudo(info.node, PseudoElement::After, child_depth));
            }
            let start = steps.len();
            steps.extend(
                info.node
                    .flat_tree_children()
                    .filter(|node| node.is_element())
                    .map(|node| Step::Element(node, child_depth, shadow)),
            );
            steps[start..].reverse();
            if has_pseudos {
                steps.push(Step::Pseudo(info.node, PseudoElement::Before, child_depth));
            }
        }
        for (node, id) in reversed {
            if let Some(value) = result.markers.get_mut(&node) {
                *value = counters.resolve_marker(id, *value);
            }
        }
        counters.resolve(
            result
                .pseudo_markers
                .values_mut()
                .chain(result.generated.values_mut()),
        );
        if !result.generated.is_empty() {
            result.history = counters.history;
        }
        for info in alternatives {
            result.resolve_alternative(context, &info);
        }
        result
    }

    fn generated_values<'dom>(
        &mut self,
        context: &LayoutContext,
        info: &NodeAndStyleInfo<'dom>,
        depth: usize,
        counters: &mut Counters,
        alternatives: &mut Vec<NodeAndStyleInfo<'dom>>,
    ) {
        let Content::Items(items) = &info.style.get_counters().content else {
            return;
        };
        if items.alt_start < items.items.len()
            && info.style.get_inherited_box().visibility == Visibility::Visible
        {
            alternatives.push(info.clone());
        }
        for (index, item) in items.items.iter().enumerate() {
            let values = match item {
                ContentItem::Counter(name, style) | ContentItem::Counters(name, _, style) => {
                    self.rules.observe(context, style);
                    counters.snapshot(Name::Css(&name.0), depth)
                }
                _ => continue,
            };
            self.generated.insert((key(info), index), values);
        }
    }

    /// CSS Content § 2.2. Counter values include any deferred reverse
    /// numbering. Never append these strings to rendered text fragments.
    fn resolve_alternative(&mut self, context: &LayoutContext, info: &NodeAndStyleInfo) {
        let Content::Items(items) = &info.style.get_counters().content else {
            return;
        };
        // Bound generated expansion, in particular counters() with a
        // repeated long separator. Preserve UTF-8 boundaries at the cap.
        fn append(text: &mut String, value: &str) -> bool {
            const LIMIT: usize = 16 * 1024;
            let mut end = value.len().min(LIMIT - text.len());
            while !value.is_char_boundary(end) {
                end -= 1;
            }
            text.push_str(&value[..end]);
            end == value.len() && text.len() < LIMIT
        }

        let mut text = String::new();
        let rtl = !info.style.writing_mode.is_bidi_ltr();
        'items: for (index, item) in items.items.iter().enumerate().skip(items.alt_start) {
            let (style, separator) = match item {
                ContentItem::String(s) => {
                    if !append(&mut text, s) {
                        break;
                    }
                    continue;
                }
                ContentItem::Counter(_, style) => (style, None),
                ContentItem::Counters(_, separator, style) => (style, Some(&**separator)),
                _ => continue,
            };
            for (position, value) in self
                .values(info, index, separator.is_some())
                .into_iter()
                .enumerate()
            {
                if position != 0 && !append(&mut text, separator.unwrap_or_default()) {
                    break 'items;
                }
                let label = super::format::represent(context, style, value, rtl, false);
                if !append(&mut text, &label) {
                    break 'items;
                }
            }
        }
        let (node, chain) = key(info);
        let value = Arc::make_mut(self.alternatives.entry(node).or_default());
        match chain.primary {
            None => value.replacement = Some(text),
            Some(PseudoElement::Before | PseudoElement::Marker) => value.before.push_str(&text),
            Some(PseudoElement::After) => value.after.push_str(&text),
            _ => {}
        }
    }
}

fn apply_changes(info: &NodeAndStyleInfo, depth: usize, counters: &mut Counters, list_item: &Atom) {
    let style = info.style.get_counters();
    let is_list_item = info.style.get_box().display.is_list_item();
    let mut automatic_increment = is_list_item;
    if !is_list_item
        && style.counter_reset.is_empty()
        && style.counter_increment.is_empty()
        && style.counter_set.is_empty()
    {
        return;
    }
    counters.begin_element();
    for pair in style.counter_reset.iter() {
        counters.reset(Name::Css(&pair.name.0), depth, pair.value, pair.is_reversed);
        if &pair.name.0 == list_item
            && (pair.value != 0
                || pair.is_reversed
                || !info
                    .node
                    .as_html_element()
                    .is_some_and(|element| element.local_name() == &local_name!("dir")))
        {
            counters.reset(Name::Marker, depth, pair.value, pair.is_reversed);
        }
    }
    for pair in style.counter_increment.iter() {
        if &pair.name.0 == list_item {
            automatic_increment = false;
            counters.increment(Name::Marker, depth, Some(pair.value));
        }
        counters.increment(Name::Css(&pair.name.0), depth, Some(pair.value));
    }
    if automatic_increment {
        counters.increment(Name::Marker, depth, None);
        counters.increment(Name::Css(list_item), depth, None);
    }
    for pair in style.counter_set.iter() {
        if &pair.name.0 == list_item {
            counters.set(Name::Marker, depth, pair.value);
        }
        counters.set(Name::Css(&pair.name.0), depth, pair.value);
    }
}
