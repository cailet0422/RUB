/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! CSS Counter Styles § 6. Predefined additive and algorithmic systems.
//! <https://drafts.csswg.org/css-counter-styles-3/#predefined-counters>

/// Armenian letters are assigned in four groups of nine values.
fn armenian(value: i32, lowercase: bool) -> Option<String> {
    if !(1..=9999).contains(&value) {
        return None;
    }
    let first = u32::from(if lowercase { 'ա' } else { 'Ա' });
    let mut output = String::new();
    for (index, power) in [1, 10, 100, 1000].into_iter().enumerate().rev() {
        let digit = (value / power % 10) as u32;
        if digit != 0 {
            output.push(char::from_u32(first + 9 * index as u32 + digit - 1)?);
        }
    }
    Some(output)
}

fn georgian(value: i32) -> Option<String> {
    if !(1..=19999).contains(&value) {
        return None;
    }
    let mut output = String::new();
    if value >= 10000 {
        output.push('ჵ');
    }
    for (power, symbols) in [
        (1000, "ჩცძწჭხჴჯჰ"),
        (100, "რსტჳფქღყშ"),
        (10, "იკლმნჲოპჟ"),
        (1, "აბგდევზჱთ"),
    ] {
        let digit = (value / power % 10) as usize;
        if digit != 0 {
            output.push(symbols.chars().nth(digit - 1)?);
        }
    }
    Some(output)
}

fn hebrew(value: i32) -> Option<String> {
    if !(1..=10999).contains(&value) {
        return None;
    }
    let mut output = String::new();
    let thousands = value / 1000;
    if thousands > 0 {
        output.push("אבגדהוזחטי".chars().nth(thousands as usize - 1)?);
        output.push('׳');
    }
    let mut remaining = value % 1000;
    for (weight, symbol) in [
        (400, "ת"),
        (300, "ש"),
        (200, "ר"),
        (100, "ק"),
        (90, "צ"),
        (80, "פ"),
        (70, "ע"),
        (60, "ס"),
        (50, "נ"),
        (40, "מ"),
        (30, "ל"),
        (20, "כ"),
        (16, "טז"),
        (15, "טו"),
        (10, "י"),
        (9, "ט"),
        (8, "ח"),
        (7, "ז"),
        (6, "ו"),
        (5, "ה"),
        (4, "ד"),
        (3, "ג"),
        (2, "ב"),
        (1, "א"),
    ] {
        // The spellings for 15 and 16 are exceptions, not additive
        // building blocks for larger numbers such as 17.
        if matches!(weight, 15 | 16) && remaining != weight {
            continue;
        }
        while remaining >= weight {
            output.push_str(symbol);
            remaining -= weight;
        }
    }
    Some(output)
}

fn ethiopic(value: i32) -> Option<String> {
    if value < 1 {
        return None;
    }
    let mut output = String::new();
    // There are at most five two-digit groups in a positive i32.
    for (index, power) in [1, 100, 10000, 1000000, 100000000]
        .into_iter()
        .enumerate()
        .rev()
    {
        let pair = (value / power % 100) as u32;
        let hundreds = index % 2 == 1;
        if pair > 0 {
            let suppress_one = pair == 1 && (hundreds || index > 0 && output.is_empty());
            if !suppress_one {
                if pair >= 10 {
                    output.push(char::from_u32(u32::from('፲') + pair / 10 - 1)?);
                }
                if pair % 10 != 0 {
                    output.push(char::from_u32(u32::from('፩') + pair % 10 - 1)?);
                }
            }
            if hundreds {
                output.push('፻');
            }
        }
        if !hundreds && index > 0 && (pair > 0 || !output.is_empty()) {
            output.push('፼');
        }
    }
    Some(output)
}

#[derive(Clone, Copy, PartialEq)]
enum Script {
    Japanese,
    Chinese,
    Korean,
}

struct EastAsian {
    digits: &'static str,
    powers: &'static str,
    negative: &'static str,
    script: Script,
    formal: bool,
}

impl EastAsian {
    fn new(name: &str) -> Option<Self> {
        use Script::*;
        let (digits, powers, negative, script, formal) = match name {
            "japanese" | "japanese-informal" => (
                "〇一二三四五六七八九",
                "十百千万億",
                "マイナス",
                Japanese,
                false,
            ),
            "japanese-formal" => (
                "零壱弐参四伍六七八九",
                "拾百阡萬億",
                "マイナス",
                Japanese,
                true,
            ),
            "simp-chinese" | "simp-chinese-informal" => {
                ("零一二三四五六七八九", "十百千万亿", "负", Chinese, false)
            }
            "simp-chinese-formal" => ("零壹贰叁肆伍陆柒捌玖", "拾佰仟万亿", "负", Chinese, true),
            "trad-chinese" | "trad-chinese-informal" | "cjk-ideographic" => {
                ("零一二三四五六七八九", "十百千萬億", "負", Chinese, false)
            }
            "trad-chinese-formal" => ("零壹貳參肆伍陸柒捌玖", "拾佰仟萬億", "負", Chinese, true),
            "korean-hangul" | "korean-hangul-formal" => (
                "영일이삼사오육칠팔구",
                "십백천만억",
                "마이너스 ",
                Korean,
                true,
            ),
            "korean-hanja" | "korean-hanja-informal" => (
                "零一二三四五六七八九",
                "十百千萬億",
                "마이너스 ",
                Korean,
                false,
            ),
            "korean-hanja-formal" => (
                "零壹貳參四五六七八九",
                "拾百仟萬億",
                "마이너스 ",
                Korean,
                true,
            ),
            _ => return None,
        };
        Some(Self {
            digits,
            powers,
            negative,
            script,
            formal,
        })
    }

    fn omit_one(&self, group: u32, group_index: usize, position: usize) -> bool {
        if self.formal {
            return false;
        }
        match self.script {
            Script::Japanese => position != 0,
            Script::Chinese => position == 1 && group < 20,
            Script::Korean => position != 0 || group_index == 1 && group == 1,
        }
    }

    fn render(&self, value: i32) -> Option<String> {
        let zero = self.digits.chars().next()?;
        if value == 0 {
            return Some(zero.to_string());
        }
        let mut output = String::new();
        if value < 0 {
            output.push_str(self.negative);
        }
        let magnitude = value.unsigned_abs();
        let mut previous = None;
        // Units of ten thousand and one hundred million cover the entire
        // i32 range without integer negation or floating point arithmetic.
        for (index, power) in [1, 10000, 100000000].into_iter().enumerate().rev() {
            let group = magnitude / power % 10000;
            if group == 0 {
                continue;
            }
            if let Some(previous_index) = previous {
                match self.script {
                    Script::Chinese if group < 1000 || previous_index > index + 1 => {
                        output.push(zero)
                    }
                    Script::Korean => output.push(' '),
                    _ => {}
                }
            }
            let mut started = false;
            let mut missing = false;
            for (position, scale) in [1, 10, 100, 1000].into_iter().enumerate().rev() {
                let digit = group / scale % 10;
                if digit == 0 {
                    missing |= started;
                    continue;
                }
                if missing && self.script == Script::Chinese {
                    output.push(zero);
                }
                missing = false;
                started = true;
                if digit != 1 || !self.omit_one(group, index, position) {
                    output.push(self.digits.chars().nth(digit as usize)?);
                }
                if position != 0 {
                    output.push(self.powers.chars().nth(position - 1)?);
                }
            }
            if index != 0 {
                output.push(self.powers.chars().nth(2 + index)?);
            }
            previous = Some(index);
        }
        Some(output)
    }
}

pub(super) fn negative_sign(name: &str) -> &'static str {
    EastAsian::new(name).map_or("-", |system| system.negative)
}

pub(super) fn represent(value: i32, name: &str) -> Option<String> {
    match name {
        "armenian" | "upper-armenian" | "lower-armenian" => {
            armenian(value, name == "lower-armenian")
        }
        "georgian" => georgian(value),
        "hebrew" => hebrew(value),
        "ethiopic-numeric" => ethiopic(value),
        _ => EastAsian::new(name)?.render(value),
    }
}

#[cfg(test)]
mod tests {
    use super::represent;

    #[test]
    fn additive_boundaries_and_exceptional_forms() {
        for (style, value, expected) in [
            ("armenian", 9999, "ՔՋՂԹ"),
            ("lower-armenian", 11, "ժա"),
            ("georgian", 19999, "ჵჰშჟთ"),
            ("hebrew", 1015, "א׳טו"),
            ("hebrew", 116, "קטז"),
            ("hebrew", 17, "יז"),
            ("ethiopic-numeric", 101, "፻፩"),
            ("ethiopic-numeric", 100010001, "፼፩፼፩"),
        ] {
            assert_eq!(represent(value, style).as_deref(), Some(expected));
        }
        for (style, value) in [
            ("armenian", 10000),
            ("hebrew", 11000),
            ("georgian", 20000),
            ("ethiopic-numeric", 0),
        ] {
            assert!(represent(value, style).is_none());
        }
    }

    #[test]
    fn east_asian_groups_and_signs() {
        for (style, value, expected) in [
            ("korean-hangul-formal", -10001, "마이너스 일만 일"),
            ("korean-hanja-informal", 10000, "萬"),
            ("korean-hanja-informal", 100000000, "一億"),
            ("japanese-informal", 1010, "千十"),
            ("japanese-formal", 12009, "壱萬弐阡九"),
            ("cjk-ideographic", 100000001, "一億零一"),
            ("trad-chinese-formal", 1009, "壹仟零玖"),
            (
                "simp-chinese-informal",
                i32::MIN,
                "负二十一亿四千七百四十八万三千六百四十八",
            ),
        ] {
            assert_eq!(represent(value, style).as_deref(), Some(expected));
        }
    }
}
