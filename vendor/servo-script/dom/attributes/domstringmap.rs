/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use dom_struct::dom_struct;
use html5ever::{LocalName, ns};
use js::context::{JSContext, NoGC};
use script_bindings::reflector::{Reflector, reflect_dom_object};

use crate::dom::bindings::codegen::Bindings::DOMStringMapBinding::DOMStringMapMethods;
use crate::dom::bindings::domname::is_valid_attribute_local_name;
use crate::dom::bindings::error::{Error, ErrorResult};
use crate::dom::bindings::root::{Dom, DomRoot};
use crate::dom::bindings::str::DOMString;
use crate::dom::element::Element;
use crate::dom::node::NodeTraits;

#[dom_struct]
pub(crate) struct DOMStringMap {
    reflector_: Reflector,
    element: Dom<Element>,
}

static DATA_PREFIX: &str = "data-";
static DATA_HYPHEN_SEPARATOR: char = '\x2d';

/// <https://html.spec.whatwg.org/multipage/#concept-domstringmap-pairs>
fn to_camel_case(name: &str) -> Option<DOMString> {
    // Step 2. For each content attribute on the DOMStringMap's associated element whose
    // first five characters are the string "data-" and whose remaining characters (if any)
    // do not include any ASCII upper alphas, in the order that those attributes
    // are listed in the element's attribute list,
    // add a name-value pair to list whose name is the attribute's name with the first
    // five characters removed and whose value is the attribute's value.
    let name = name.strip_prefix(DATA_PREFIX)?;
    if name.bytes().any(|byte| byte.is_ascii_uppercase()) {
        return None;
    }
    if !name.contains(DATA_HYPHEN_SEPARATOR) {
        return Some(DOMString::from(name));
    }
    // Step 3. For each name in list, for each U+002D HYPHEN-MINUS character (-)
    // in the name that is followed by an ASCII lower alpha, remove the
    // U+002D HYPHEN-MINUS character (-) and replace the character that followed
    // it by the same character converted to ASCII uppercase.
    let mut result = String::with_capacity(name.len());
    let mut name_chars = name.chars().peekable();
    while let Some(curr_char) = name_chars.next() {
        // Note that we first need to peek, since we shouldn't advance the iterator twice
        // in case there are two consecutive dashes and then followed by a ASCII lower alpha
        if curr_char == DATA_HYPHEN_SEPARATOR &&
            name_chars
                .peek()
                .is_some_and(|next_char| next_char.is_ascii_lowercase())
        {
            result.push(
                name_chars
                    .next()
                    .expect("Already called peek")
                    .to_ascii_uppercase(),
            );
            continue;
        }
        result.push(curr_char);
    }
    // Step 1. Let list be an empty list of name-value pairs.
    // Step 4. Return list.
    //
    // We do the iteration in the calling function, to avoid needlessly computing attribute
    // values when we only need the names. Therefore, we only return the name.
    Some(DOMString::from(result))
}

/// <https://html.spec.whatwg.org/multipage/#dom-domstringmap-setitem>
/// and <https://html.spec.whatwg.org/multipage/#dom-domstringmap-removeitem>
fn attribute_name(name: &DOMString) -> Option<String> {
    let name = name.str();
    let mut result = String::with_capacity(DATA_PREFIX.len() + name.len());
    result.push_str(DATA_PREFIX);
    let mut after_hyphen = false;
    for ch in name.chars() {
        // No supported key can contain a hyphen followed by an ASCII
        // lowercase letter. Deleting such a key must leave other keys alone.
        if after_hyphen && ch.is_ascii_lowercase() {
            return None;
        }
        if ch.is_ascii_uppercase() {
            result.push(DATA_HYPHEN_SEPARATOR);
        }
        result.push(ch.to_ascii_lowercase());
        after_hyphen = ch == DATA_HYPHEN_SEPARATOR;
    }
    Some(result)
}

impl DOMStringMap {
    fn new_inherited(element: &Element) -> DOMStringMap {
        DOMStringMap {
            reflector_: Reflector::new(),
            element: Dom::from_ref(element),
        }
    }

    pub(crate) fn new(cx: &mut JSContext, element: &Element) -> DomRoot<DOMStringMap> {
        reflect_dom_object(
            cx,
            Box::new(DOMStringMap::new_inherited(element)),
            &*element.owner_window(),
        )
    }

    fn as_element(&self) -> &Element {
        &self.element
    }
}

// https://html.spec.whatwg.org/multipage/#domstringmap
impl DOMStringMapMethods<crate::DomTypeHolder> for DOMStringMap {
    /// <https://html.spec.whatwg.org/multipage/#dom-domstringmap-removeitem>
    fn NamedDeleter(&self, cx: &mut JSContext, name: DOMString) {
        // Step 1. For each ASCII upper alpha in name, insert a U+002D HYPHEN-MINUS character (-) before the character
        // and replace the character with the same character converted to ASCII lowercase.
        // Step 2. Insert the string data- at the front of name.
        let Some(name) = attribute_name(&name) else {
            return;
        };
        // Step 3. Remove an attribute by name given name and the DOMStringMap's associated element.
        self.as_element()
            .remove_attribute(cx, &ns!(), &LocalName::from(name));
    }

    /// <https://html.spec.whatwg.org/multipage/#dom-domstringmap-setitem>
    fn NamedSetter(&self, cx: &mut JSContext, name: DOMString, value: DOMString) -> ErrorResult {
        // Step 2. For each ASCII upper alpha in name, insert a U+002D HYPHEN-MINUS character (-)
        // before the character and replace the character with the same character converted to ASCII lowercase.
        // Step 3. Insert the string data- at the front of name.
        let Some(name) = attribute_name(&name) else {
            // Step 1. If name contains a U+002D HYPHEN-MINUS character (-) followed by an ASCII lower alpha,
            // then throw a "SyntaxError" DOMException.
            return Err(Error::Syntax(Some(
                "Name contains a hyphen followed by a lowercase ASCII letter".into(),
            )));
        };
        // Step 4. If name is not a valid attribute local name, then throw an "InvalidCharacterError" DOMException.
        if !is_valid_attribute_local_name(&name) {
            return Err(Error::InvalidCharacter(Some(
                "Invalid attribute name".into(),
            )));
        }
        // Step 5. Set an attribute value for the DOMStringMap's associated element using name and value.
        let name = LocalName::from(name);
        let element = self.as_element();
        let value = element.parse_attribute(&ns!(), &name, value);
        element.set_attribute_with_namespace(cx, name.clone(), value, name, ns!(), None);
        Ok(())
    }

    /// <https://html.spec.whatwg.org/multipage/#dom-domstringmap-nameditem>
    fn NamedGetter(&self, name: DOMString) -> Option<DOMString> {
        // > To determine the value of a named property name for a DOMStringMap,
        // > return the value component of the name-value pair whose name component is
        // > name in the list returned from getting the DOMStringMap's name-value pairs.
        let attrs = self.as_element().attrs().borrow();
        if attrs.is_empty() {
            return None;
        }
        // The supported keys are exactly the inverse of attribute_name.
        // Convert the query once rather than allocating a JS-visible string
        // for each attribute passed on the way to a match.
        let wanted = attribute_name(&name)?;
        attrs
            .iter()
            .find(|attr| &**attr.local_name() == wanted.as_str())
            .map(|attr| DOMString::from(&**attr.value()))
    }

    /// <https://html.spec.whatwg.org/multipage/#the-domstringmap-interface:supported-property-names>
    fn SupportedPropertyNames(&self, _: &NoGC) -> Vec<DOMString> {
        // > The supported property names on a DOMStringMap object at any instant are
        // > the names of each pair returned from getting the DOMStringMap's name-value
        // > pairs at that instant, in the order returned.
        self.as_element()
            .attrs()
            .borrow()
            .iter()
            .filter_map(|attr| to_camel_case(attr.local_name()))
            .collect()
    }
}
