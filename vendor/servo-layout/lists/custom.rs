/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! CSS Counter Styles § 2 and § 3. Resolve named styles using the
//! document's cascade, under the existing stylesheet read guards.
//! <https://drafts.csswg.org/css-counter-styles-3/#generate-a-counter>

use icu_segmenter::GraphemeClusterSegmenter;
use smallvec::SmallVec;
use style::counter_style::{
    AdditiveSymbols, CounterBound, CounterStyleRule, Descriptors, Negative, Pad, SymbolsType,
    System,
};
use stylo_atoms::{Atom, atom};

use super::format::{named, roman, symbol_text, symbols_value};
use super::marker_suffix;
use crate::context::LayoutContext;

// Neither circular chains nor acyclic author input should consume the
// layout stack. Bound both descriptor inheritance and fallback traversals.
const MAX_CHAIN: usize = 32;
const MAX_REPEATS: usize = 4096;
const MAX_BYTES: usize = 64 * 1024;

pub(super) fn lookup<'a>(
    context: &'a LayoutContext<'_>,
    name: &Atom,
) -> Option<&'a CounterStyleRule> {
    match *name {
        // CSS forbids redefining these names. Avoid lookups for ordinary
        // decimal counters and the common default bullet markers.
        atom!("decimal")
        | atom!("disc")
        | atom!("circle")
        | atom!("square")
        | atom!("disclosure-open")
        | atom!("disclosure-closed") => return None,
        _ => {}
    }
    let style = &context.style_context;
    style
        .stylist
        .iter_extra_data_origins()
        .find_map(|(data, origin)| {
            let rule = data.counter_styles.get(name)?;
            Some(rule.read_with(style.guards.for_origin(origin)))
        })
}

struct Resolved<'a> {
    rules: SmallVec<[&'a CounterStyleRule; 4]>,
    builtin: Option<&'a Atom>,
}

impl<'a> Resolved<'a> {
    fn resolve(context: &'a LayoutContext<'_>, rule: &'a CounterStyleRule) -> Self {
        let mut rules = SmallVec::<[&CounterStyleRule; 4]>::new();
        let mut current = rule;
        let mut builtin = None;
        loop {
            rules.push(current);
            let System::Extends(base) = current.resolved_system() else {
                break;
            };
            if rules.len() >= MAX_CHAIN {
                break;
            }
            let Some(next) = lookup(context, &base.0) else {
                builtin = Some(&base.0);
                break;
            };
            if let Some(index) = rules.iter().position(|seen| std::ptr::eq(*seen, next)) {
                // Each member of a cycle behaves as though it extended
                // decimal directly. Keep the path up to its first member.
                rules.truncate(index + 1);
                break;
            }
            current = next;
        }
        Self { rules, builtin }
    }

    fn descriptor<T>(&self, get: impl Fn(&'a Descriptors) -> Option<&'a T>) -> Option<&'a T> {
        self.rules.iter().find_map(|rule| get(rule.descriptors()))
    }

    fn fallback(&self) -> Option<&'a Atom> {
        self.descriptor(|d| d.fallback.as_ref())
            .map(|fallback| &fallback.0.0)
            .or_else(|| builtin_fallback(self.builtin?))
    }

    fn marker(&self, text: String) -> String {
        let prefix = self
            .descriptor(|d| d.prefix.as_ref())
            .map(symbol_text)
            .unwrap_or_default();
        let suffix = self
            .descriptor(|d| d.suffix.as_ref())
            .map(symbol_text)
            .unwrap_or_else(|| self.builtin.map(marker_suffix).unwrap_or(". "));
        let mut result = String::with_capacity(prefix.len() + text.len() + suffix.len());
        result.push_str(prefix);
        result.push_str(&text);
        result.push_str(suffix);
        result
    }

    fn represent(&self, value: i32, rtl: bool) -> Option<String> {
        let ranges = self
            .descriptor(|d| d.range.as_ref())
            .filter(|ranges| !ranges.0.is_empty());
        if let Some(ranges) = ranges {
            let inside = ranges.0.iter().any(|range| {
                let start = match &range.start {
                    CounterBound::Infinite => true,
                    CounterBound::Integer(n) => n.resolve().is_some_and(|n| n <= value),
                };
                let end = match &range.end {
                    CounterBound::Infinite => true,
                    CounterBound::Integer(n) => n.resolve().is_some_and(|n| n >= value),
                };
                start && end
            });
            if !inside {
                return None;
            }
        }
        let rule = self.rules.last()?;
        let system = rule.resolved_system();
        let default_range = ranges.is_none();
        let magnitude = value.unsigned_abs();
        let mut negative = value < 0 && !matches!(system, System::Cyclic | System::Fixed { .. });
        let mut sign = "-";
        let text = match system {
            System::Extends(_) => {
                let name = self.builtin.map(|name| &**name).unwrap_or("decimal");
                if matches!(
                    name,
                    "disc" | "circle" | "square" | "disclosure-open" | "disclosure-closed"
                ) {
                    negative = false;
                }
                sign = super::regional::negative_sign(name);
                if !default_range && matches!(name, "upper-roman" | "lower-roman") {
                    roman(i32::try_from(magnitude).ok()?, name == "upper-roman")?
                } else if (negative && default_range) || value == i32::MIN {
                    // The default range of an alphabetic/additive style
                    // may reject negative input before adding its sign.
                    let text = named(value, name, rtl)?;
                    text.strip_prefix(sign).unwrap_or(&text).to_owned()
                } else {
                    named(magnitude as i32, name, rtl)?
                }
            }
            System::Additive => {
                if default_range && value < 0 {
                    return None;
                }
                additive(magnitude, rule.descriptors().additive_symbols.as_ref()?)?
            }
            System::Fixed { first_symbol_value } => {
                let start = match first_symbol_value {
                    Some(n) => n.resolve()?,
                    None => 1,
                };
                let index = usize::try_from(i64::from(value) - i64::from(start)).ok()?;
                let symbol = rule.descriptors().symbols.as_ref()?.0.get(index)?;
                symbol_text(symbol).to_owned()
            }
            System::Cyclic | System::Numeric | System::Alphabetic | System::Symbolic => {
                let ty = match system {
                    System::Cyclic => SymbolsType::Cyclic,
                    System::Numeric => SymbolsType::Numeric,
                    System::Alphabetic => SymbolsType::Alphabetic,
                    _ => SymbolsType::Symbolic,
                };
                if default_range
                    && value <= 0
                    && matches!(ty, SymbolsType::Alphabetic | SymbolsType::Symbolic)
                {
                    return None;
                }
                let n = if negative {
                    i64::from(magnitude)
                } else {
                    i64::from(value)
                };
                symbols_value(n, ty, &rule.descriptors().symbols.as_ref()?.0)?
            }
        };
        let (before, after) = if !negative {
            ("", "")
        } else if let Some(Negative(before, after)) = self.descriptor(|d| d.negative.as_ref()) {
            (
                symbol_text(before),
                after.as_ref().map(symbol_text).unwrap_or_default(),
            )
        } else {
            (sign, "")
        };
        decorate(text, before, after, self.descriptor(|d| d.pad.as_ref()))
    }
}

fn additive(mut remaining: u32, symbols: &AdditiveSymbols) -> Option<String> {
    let mut text = String::new();
    let mut budget = MAX_REPEATS;
    for tuple in symbols.0.iter() {
        let weight = u32::try_from(tuple.weight.resolve()?).ok()?;
        let symbol = symbol_text(&tuple.symbol);
        if weight == 0 {
            return (remaining == 0).then(|| symbol.to_owned());
        }
        let count = (remaining / weight) as usize;
        if count == 0 {
            continue;
        }
        budget = budget.checked_sub(count)?;
        if count.checked_mul(symbol.len())?.checked_add(text.len())? > MAX_BYTES {
            return None;
        }
        for _ in 0..count {
            text.push_str(symbol);
        }
        remaining %= weight;
        if remaining == 0 {
            return Some(text);
        }
    }
    None
}

fn decorate(text: String, before: &str, after: &str, pad: Option<&Pad>) -> Option<String> {
    if before.is_empty() && after.is_empty() && pad.is_none() {
        return Some(text);
    }
    let mut output = String::from(before);
    if let Some(Pad(width, token)) = pad {
        // CSS pad counts grapheme clusters, including negative affixes.
        let length = [before, &text, after]
            .into_iter()
            .map(|s| {
                GraphemeClusterSegmenter::new()
                    .segment_str(s)
                    .count()
                    .saturating_sub(1)
            })
            .sum::<usize>();
        let count = usize::try_from(width.resolve()?)
            .ok()?
            .saturating_sub(length);
        let symbol = symbol_text(token);
        if count > MAX_REPEATS || count.checked_mul(symbol.len())? > MAX_BYTES {
            return None;
        }
        for _ in 0..count {
            output.push_str(symbol);
        }
    }
    output.push_str(&text);
    output.push_str(after);
    Some(output)
}

fn builtin_fallback(name: &Atom) -> Option<&'static Atom> {
    // Derived styles inherit the base fallback. Do not convert a value
    // to decimal during the initial representation, before applying a
    // possible author override of the fallback descriptor.
    static CJK_DECIMAL: Atom = atom!("cjk-decimal");
    matches!(
        &**name,
        "cjk-earthly-branch"
            | "cjk-heavenly-stem"
            | "japanese"
            | "japanese-formal"
            | "korean-hangul"
            | "korean-hanja"
            | "korean-hanja-formal"
            | "simp-chinese"
            | "simp-chinese-formal"
            | "trad-chinese"
            | "trad-chinese-formal"
    )
    .then_some(&CJK_DECIMAL)
}

fn fallback(
    context: &LayoutContext,
    original: &Atom,
    first: &Atom,
    value: i32,
    rtl: bool,
    mut budget: usize,
) -> Option<String> {
    let mut seen = SmallVec::<[&Atom; 4]>::new();
    seen.push(original);
    let mut name = first;
    while budget != 0 && !seen.contains(&name) {
        seen.push(name);
        if let Some(rule) = lookup(context, name) {
            let style = Resolved::resolve(context, rule);
            budget = budget.saturating_sub(style.rules.len());
            if let Some(text) = style.represent(value, rtl) {
                return Some(text);
            }
            name = style.fallback()?;
        } else {
            if let Some(text) = named(value, name, rtl) {
                return Some(text);
            }
            budget -= 1;
            name = builtin_fallback(name)?;
        }
    }
    None
}

/// Prefix and suffix always belong to the specified style, including
/// when a fallback style supplies the actual number.
pub(super) fn represent(
    context: &LayoutContext,
    name: &Atom,
    value: i32,
    rtl: bool,
    marker: bool,
) -> String {
    let Some(rule) = lookup(context, name) else {
        let mut text = named(value, name, rtl)
            .or_else(|| {
                fallback(
                    context,
                    name,
                    builtin_fallback(name)?,
                    value,
                    rtl,
                    MAX_CHAIN,
                )
            })
            .unwrap_or_else(|| value.to_string());
        if marker {
            text.push_str(marker_suffix(name));
        }
        return text;
    };
    let original = Resolved::resolve(context, rule);
    let text = original
        .represent(value, rtl)
        .or_else(|| {
            fallback(
                context,
                name,
                original.fallback()?,
                value,
                rtl,
                MAX_CHAIN.saturating_sub(original.rules.len()),
            )
        })
        .unwrap_or_else(|| value.to_string());
    if marker { original.marker(text) } else { text }
}
