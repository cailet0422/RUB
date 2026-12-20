/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use style::counter_style::{CounterStyle, Symbol, SymbolsType};

pub(super) fn symbol_text(symbol: &Symbol) -> &str {
    match symbol {
        Symbol::String(text) => text,
        Symbol::Ident(ident) => &ident.0,
    }
}

/// Index digits once, then emit symbols in visual string order. Avoid
/// repeated insertion at the front for multi-scalar CSS symbols.
fn digits(
    mut value: usize,
    base: usize,
    alphabetic: bool,
    mut emit: impl FnMut(usize, &mut String),
) -> Option<String> {
    if base < 2 || (alphabetic && value == 0) {
        return None;
    }
    let mut digits = [0; 32];
    let mut index = digits.len();
    loop {
        if alphabetic {
            value -= 1;
        }
        index = index.checked_sub(1)?;
        digits[index] = value % base;
        value /= base;
        if value == 0 {
            break;
        }
    }
    let mut text = String::with_capacity(digits.len() - index);
    for digit in &digits[index..] {
        emit(*digit, &mut text);
    }
    Some(text)
}

pub(super) fn symbols_value(value: i64, ty: SymbolsType, symbols: &[Symbol]) -> Option<String> {
    let count = symbols.len();
    if count == 0 {
        return None;
    }
    let position = usize::try_from(value).ok().and_then(|n| n.checked_sub(1));
    match ty {
        SymbolsType::Cyclic => {
            let index = (value - 1).rem_euclid(count as i64);
            Some(symbol_text(&symbols[index as usize]).to_owned())
        }
        SymbolsType::Fixed => Some(symbol_text(symbols.get(position?)?).to_owned()),
        SymbolsType::Numeric => {
            let mut text = digits(
                value.unsigned_abs() as usize,
                count,
                false,
                |digit, text| text.push_str(symbol_text(&symbols[digit])),
            )?;
            if value < 0 {
                text.insert(0, '-');
            }
            Some(text)
        }
        SymbolsType::Alphabetic => {
            digits(usize::try_from(value).ok()?, count, true, |digit, text| {
                text.push_str(symbol_text(&symbols[digit]))
            })
        }
        SymbolsType::Symbolic => {
            let index = position?;
            let symbol = symbol_text(&symbols[index % count]);
            let repeats = index / count + 1;
            if symbol.is_empty() {
                return Some(String::new());
            }
            // Counter values are author-controlled and can approach i32::MAX.
            // Bound expansion and fall back to decimal rather than allocating
            // an arbitrarily large generated string.
            (repeats <= 4096 && repeats.checked_mul(symbol.len())? <= 65536)
                .then(|| symbol.repeat(repeats))
        }
    }
}

fn decimal(value: i32, zero: char) -> String {
    value
        .to_string()
        .chars()
        .map(|c| match c.to_digit(10) {
            Some(digit) => char::from_u32(u32::from(zero) + digit).unwrap_or(c),
            None => c,
        })
        .collect()
}

fn roman(value: i32, upper: bool) -> Option<String> {
    if !(1..=3999).contains(&value) {
        return None;
    }
    let mut current = value;
    let mut output = String::new();
    for (weight, token) in [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ] {
        while current >= weight {
            output.push_str(token);
            current -= weight;
        }
    }
    if !upper {
        output.make_ascii_lowercase();
    }
    Some(output)
}

fn alphabet(value: i32, symbols: &str) -> Option<String> {
    digits(
        usize::try_from(value).ok()?,
        symbols.chars().count(),
        true,
        |index, text| {
            // The index is always smaller than the alphabet.
            text.push(symbols.chars().nth(index).unwrap());
        },
    )
}

pub(super) fn named(value: i32, name: &str, rtl: bool) -> Option<String> {
    let first_digit = match name {
        "decimal" => return Some(value.to_string()),
        "decimal-leading-zero" => return Some(format!("{value:02}")),
        "disc" => return Some("•".into()),
        "circle" => return Some("◦".into()),
        "square" => return Some("▪".into()),
        "disclosure-open" => return Some("▾".into()),
        "disclosure-closed" => return Some(if rtl { "◂" } else { "▸" }.into()),
        "lower-alpha" | "lower-latin" => return alphabet(value, "abcdefghijklmnopqrstuvwxyz"),
        "upper-alpha" | "upper-latin" => return alphabet(value, "ABCDEFGHIJKLMNOPQRSTUVWXYZ"),
        "lower-greek" => return alphabet(value, "αβγδεζηθικλμνξοπρστυφχψω"),
        "lower-roman" | "upper-roman" => return roman(value, name == "upper-roman"),
        "hiragana" => {
            return alphabet(
                value,
                "あいうえおかきくけこさしすせそたちつてとなにぬねのはひふへほまみむめもやゆよらりるれろわゐゑをん",
            );
        }
        "katakana" => {
            return alphabet(
                value,
                "アイウエオカキクケコサシスセソタチツテトナニヌネノハヒフヘホマミムメモヤユヨラリルレロワヰヱヲン",
            );
        }
        "hiragana-iroha" => {
            return alphabet(
                value,
                "いろはにほへとちりぬるをわかよたれそつねならむうゐのおくやまけふこえてあさきゆめみしゑひもせす",
            );
        }
        "katakana-iroha" => {
            return alphabet(
                value,
                "イロハニホヘトチリヌルヲワカヨタレソツネナラムウヰノオクヤマケフコエテアサキユメミシヱヒモセス",
            );
        }
        "cjk-earthly-branch" if value > 0 => return alphabet(value, "子丑寅卯辰巳午未申酉戌亥"),
        "cjk-heavenly-stem" if value > 0 => return alphabet(value, "甲乙丙丁戊己庚辛壬癸"),
        "cjk-decimal" if value >= 0 => {
            return digits(value as usize, 10, false, |digit, text| {
                text.push(['〇', '一', '二', '三', '四', '五', '六', '七', '八', '九'][digit]);
            });
        }
        "arabic-indic" => '٠',
        "bengali" => '০',
        "cambodian" | "khmer" => '០',
        "devanagari" => '०',
        "gujarati" => '૦',
        "gurmukhi" => '੦',
        "kannada" => '೦',
        "lao" => '໐',
        "malayalam" => '൦',
        "mongolian" => '᠐',
        "myanmar" => '၀',
        "oriya" => '୦',
        "persian" => '۰',
        "tamil" => '௦',
        "telugu" => '౦',
        "thai" => '๐',
        "tibetan" => '༠',
        "cjk-earthly-branch" | "cjk-heavenly-stem" if value == 0 => return Some("〇".into()),
        _ => return super::regional::represent(value, name),
    };
    Some(decimal(value, first_digit))
}

/// <https://drafts.csswg.org/css-counter-styles-3/#generate-a-counter>
pub(super) fn represent(
    context: &crate::context::LayoutContext,
    style: &CounterStyle,
    value: i32,
    rtl: bool,
    marker: bool,
) -> String {
    if let CounterStyle::Name(name) = style
        && let Some(text) = super::custom::represent(context, &name.0, value, rtl, marker)
    {
        return text;
    }
    let mut text = match style {
        CounterStyle::Name(name) => named(value, &name.0, rtl),
        CounterStyle::Symbols { ty, symbols } => symbols_value(i64::from(value), *ty, &symbols.0),
        CounterStyle::None => Some(String::new()),
        CounterStyle::String(text) => Some(text.to_string()),
    }
    .unwrap_or_else(|| value.to_string());
    if marker {
        let suffix = match style {
            CounterStyle::Name(name) => super::marker_suffix(&name.0),
            CounterStyle::Symbols { .. } => " ",
            CounterStyle::String(_) | CounterStyle::None => "",
        };
        text.push_str(suffix);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::{digits, named};

    #[test]
    fn representations_respect_their_ranges() {
        assert_eq!(named(27, "upper-alpha", false).as_deref(), Some("AA"));
        assert_eq!(named(0, "lower-alpha", false), None);
        assert_eq!(
            named(3999, "lower-roman", false).as_deref(),
            Some("mmmcmxcix")
        );
        assert_eq!(named(4000, "upper-roman", false), None);
        assert_eq!(
            named(-1, "decimal-leading-zero", false).as_deref(),
            Some("-1")
        );
        assert_eq!(named(-107, "arabic-indic", false).as_deref(), Some("-١٠٧"));
        assert_eq!(named(10, "cjk-decimal", false).as_deref(), Some("一〇"));
    }

    #[test]
    fn minimum_integer_fits_in_binary() {
        let binary = digits(
            i32::MIN.unsigned_abs() as usize,
            2,
            false,
            |digit, output| {
                output.push(if digit == 0 { '0' } else { '1' });
            },
        );
        assert_eq!(binary.as_deref(), Some("10000000000000000000000000000000"));
    }
}
