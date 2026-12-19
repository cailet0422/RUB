/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use html5ever::local_name;

use crate::dom::bindings::str::DOMString;
use crate::dom::element::Element;

/// <https://html.spec.whatwg.org/multipage/#idl-exposed-autofill-value>
pub(super) fn idl_value(element: &Element, hidden: bool) -> DOMString {
    let Some(attr) = element.get_attribute_string_ref(&local_name!("autocomplete")) else {
        return DOMString::new();
    };
    let raw = attr.value();

    // At most a section, mode, contact type, field name, and credential.
    // Keep slices into the attribute and allocate only the normalized value.
    let mut tokens = [""; 5];
    let mut count = 0;
    for token in raw.split_ascii_whitespace() {
        if count == tokens.len() {
            return DOMString::new();
        }
        tokens[count] = token;
        count += 1;
    }
    let mut value = tokens[..count].join(" ");
    value.make_ascii_lowercase();

    if is_valid(&value, hidden) {
        DOMString::from(value)
    } else {
        DOMString::new()
    }
}

/// <https://html.spec.whatwg.org/multipage/#determine-a-field's-category>
fn is_valid(value: &str, hidden: bool) -> bool {
    // An input in the Hidden state wears the autofill anchor mantle.
    if matches!(value, "on" | "off") {
        return !hidden;
    }
    let mut tokens = value.split_ascii_whitespace().rev().peekable();
    if tokens.next_if_eq(&"webauthn").is_some() && tokens.peek().is_none() {
        return true;
    }

    // Only a contact field may have a contact type before its name.
    match tokens.next() {
        Some(
            "tel" | "tel-country-code" | "tel-national" | "tel-area-code" | "tel-local" |
            "tel-local-prefix" | "tel-local-suffix" | "tel-extension" | "email" | "impp",
        ) => {
            tokens.next_if(|&token| matches!(token, "home" | "work" | "mobile" | "fax" | "pager"));
        },
        Some(
            "name" | "honorific-prefix" | "given-name" | "additional-name" | "family-name" |
            "honorific-suffix" | "nickname" | "organization-title" | "username" |
            "new-password" | "current-password" | "one-time-code" | "organization" |
            "street-address" | "address-line1" | "address-line2" | "address-line3" |
            "address-level4" | "address-level3" | "address-level2" | "address-level1" |
            "country" | "country-name" | "postal-code" | "cc-name" | "cc-given-name" |
            "cc-additional-name" | "cc-family-name" | "cc-number" | "cc-exp" |
            "cc-exp-month" | "cc-exp-year" | "cc-csc" | "cc-type" | "transaction-currency" |
            "transaction-amount" | "language" | "bday" | "bday-day" | "bday-month" |
            "bday-year" | "sex" | "url" | "photo",
        ) => {},
        _ => return false,
    }
    tokens.next_if(|&token| matches!(token, "shipping" | "billing"));
    tokens.next_if(|token| token.starts_with("section-"));
    tokens.next().is_none()
}
