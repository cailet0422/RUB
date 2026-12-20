/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! MathML Core, Appendix B, operator dictionary spacing.
//! <https://w3c.github.io/mathml-core/#operator-dictionary-table>
//! Derived from the W3C operator table, copyright © 2026 World Wide Web
//! Consortium. See docs/render-licenses.md for the W3C notice and license.
//! Only the form-dependent spacing columns are needed. Equal consecutive
//! entries are coalesced. Default infix spacing can be omitted unless an
//! alternate form would change fallback (vertical bars and tilde).

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Form {
    Prefix,
    Infix,
    Postfix,
}

impl Form {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        if value.eq_ignore_ascii_case("prefix") {
            Some(Self::Prefix)
        } else if value.eq_ignore_ascii_case("infix") {
            Some(Self::Infix)
        } else if value.eq_ignore_ascii_case("postfix") {
            Some(Self::Postfix)
        } else {
            None
        }
    }
}

/// Space on either side of an operator, in eighteenth parts of an em.
pub(crate) fn spacing(content: &[char], explicit: Option<Form>, implicit: Form) -> [u8; 2] {
    const DEFAULT: [u8; 2] = [5; 2];
    let token = match content {
        [first, '\u{338}' | '\u{20d2}'] if first.len_utf16() == 1 => &content[..1],
        other => other,
    };
    if let Some(form) = explicit {
        return lookup(form, token).unwrap_or(DEFAULT);
    }
    [implicit, Form::Infix, Form::Postfix, Form::Prefix]
        .into_iter()
        .find_map(|form| lookup(form, token))
        .unwrap_or(DEFAULT)
}

fn lookup(form: Form, token: &[char]) -> Option<[u8; 2]> {
    use Form::*;
    Some(match (form, token) {
        (Infix, ['/' | '\u{5c}' | '_' | '\u{2061}'..='\u{2064}' | '\u{2206}']) => [0, 0],
        (Infix, [',' | ':'..=';']) => [0, 3],
        (Infix, ['%' | '*' | '.' | '?'..='@' | '^' | '\u{b7}' | '\u{d7}' | '\u{2022}'
            | '\u{2043}' | '\u{2217}'..='\u{2219}' | '\u{2240}' | '\u{2297}'
            | '\u{2299}'..='\u{229b}' | '\u{22a0}'..='\u{22a1}' | '\u{22ba}'
            | '\u{22c4}'..='\u{22c7}' | '\u{22c9}'..='\u{22cc}' | '\u{2305}'..='\u{2306}'
            | '\u{27cb}' | '\u{27cd}' | '\u{29c6}'..='\u{29c8}' | '\u{29d4}'..='\u{29d7}'
            | '\u{29e2}' | '\u{2a1d}'..='\u{2a1e}' | '\u{2a2f}'..='\u{2a37}'
            | '\u{2a3b}'..='\u{2a3d}' | '\u{2a3f}' | '\u{2a50}' | '\u{2a64}'..='\u{2a65}'
            | '\u{2adc}'..='\u{2add}' | '\u{2afe}']) => [3, 3],
        (Infix, ['*', '*'] | ['<', '>']) => [3, 3],
        (Infix, ['+' | '-' | '\u{b1}' | '\u{f7}' | '\u{2044}' | '\u{2212}'..='\u{2216}'
            | '\u{2227}'..='\u{222a}' | '\u{2236}' | '\u{2238}' | '\u{228c}'..='\u{228e}'
            | '\u{2293}'..='\u{2296}' | '\u{2298}' | '\u{229d}'..='\u{229f}'
            | '\u{22bb}'..='\u{22bd}' | '\u{22ce}'..='\u{22cf}' | '\u{22d2}'..='\u{22d3}'
            | '\u{2795}'..='\u{2797}' | '\u{29b8}' | '\u{29bc}' | '\u{29c4}'..='\u{29c5}'
            | '\u{29f5}'..='\u{29fb}' | '\u{2a1f}'..='\u{2a2e}' | '\u{2a38}'..='\u{2a3a}'
            | '\u{2a3e}' | '\u{2a40}'..='\u{2a4f}' | '\u{2a51}'..='\u{2a63}' | '\u{2adb}'
            | '\u{2af6}' | '\u{2afb}' | '\u{2afd}']) => [4, 4],
        (Infix, ['&', '&']) => [4, 4],
        (Infix, ['|' | '\u{223c}']) => [5, 5],
        (Infix, ['|', '|']) => [5, 5],
        (Postfix, ['!'..='"' | '%'..='\u{27}' | ')' | ']'..='`' | '|'..='~' | '\u{a8}'
            | '\u{af}'..='\u{b0}' | '\u{b2}'..='\u{b4}' | '\u{b8}'..='\u{b9}'
            | '\u{2c6}'..='\u{2c7}' | '\u{2c9}'..='\u{2cb}' | '\u{2cd}'
            | '\u{2d8}'..='\u{2da}' | '\u{2dc}'..='\u{2dd}' | '\u{2f7}' | '\u{302}'
            | '\u{311}' | '\u{2016}' | '\u{2019}'..='\u{201b}' | '\u{201d}'..='\u{201f}'
            | '\u{2032}'..='\u{2037}' | '\u{203e}' | '\u{2057}' | '\u{20db}'..='\u{20dc}'
            | '\u{2309}' | '\u{230b}' | '\u{2322}'..='\u{2323}' | '\u{232a}'
            | '\u{23b4}'..='\u{23b5}' | '\u{23cd}' | '\u{23dc}'..='\u{23e1}' | '\u{2773}'
            | '\u{27e7}' | '\u{27e9}' | '\u{27eb}' | '\u{27ed}' | '\u{27ef}' | '\u{2980}'
            | '\u{2984}' | '\u{2986}' | '\u{2988}' | '\u{298a}' | '\u{298c}' | '\u{298e}'
            | '\u{2990}' | '\u{2992}' | '\u{2994}' | '\u{2996}' | '\u{2998}'..='\u{2999}'
            | '\u{29d9}' | '\u{29db}' | '\u{29fd}' | '\u{1eef0}'..='\u{1eef1}']) => [0, 0],
        (Postfix, ['!', '!'] | ['+', '+'] | ['-', '-'] | ['|', '|']) => [0, 0],
        (Prefix, ['!' | '(' | '+' | '-' | '[' | '{'..='|' | '\u{ac}' | '\u{b1}'
            | '\u{2016}' | '\u{2018}' | '\u{201c}' | '\u{2200}'..='\u{2201}'
            | '\u{2203}'..='\u{2204}' | '\u{2207}' | '\u{2212}'..='\u{2213}'
            | '\u{221f}'..='\u{2222}' | '\u{2234}'..='\u{2235}' | '\u{223c}'
            | '\u{22be}'..='\u{22bf}' | '\u{2308}' | '\u{230a}' | '\u{2310}' | '\u{2319}'
            | '\u{2329}' | '\u{2772}' | '\u{2795}'..='\u{2796}' | '\u{27c0}' | '\u{27e6}'
            | '\u{27e8}' | '\u{27ea}' | '\u{27ec}' | '\u{27ee}' | '\u{2980}' | '\u{2983}'
            | '\u{2985}' | '\u{2987}' | '\u{2989}' | '\u{298b}' | '\u{298d}' | '\u{298f}'
            | '\u{2991}' | '\u{2993}' | '\u{2995}' | '\u{2997}' | '\u{2999}'
            | '\u{299b}'..='\u{29af}' | '\u{29d8}' | '\u{29da}' | '\u{29fc}'
            | '\u{2aec}'..='\u{2aed}']) => [0, 0],
        (Prefix, ['|', '|']) => [0, 0],
        (Prefix, ['\u{2145}'..='\u{2146}' | '\u{2202}' | '\u{221a}'..='\u{221c}']) => [3, 0],
        (Prefix, ['\u{220f}'..='\u{2211}' | '\u{222b}'..='\u{2233}'
            | '\u{22c0}'..='\u{22c3}' | '\u{2a00}'..='\u{2a1e}' | '\u{2afc}' | '\u{2aff}']) => [3, 3],
        _ => return None,
    })
}
