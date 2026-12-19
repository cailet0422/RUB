/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use dom_struct::dom_struct;
use indexmap::IndexMap;
use js::context::JSContext;
use js::rust::HandleObject;
use script_bindings::cell::{DomRefCell, RefMut};
use script_bindings::domstring::TracedDOMString;

use crate::dom::bindings::codegen::Bindings::CharacterDataBinding::CharacterDataMethods;
use crate::dom::bindings::codegen::Bindings::ProcessingInstructionBinding::ProcessingInstructionMethods;
use crate::dom::bindings::codegen::Bindings::WindowBinding::WindowMethods;
use crate::dom::bindings::error::{Error, ErrorResult, Fallible};
use crate::dom::bindings::root::DomRoot;
use crate::dom::bindings::str::DOMString;
use crate::dom::bindings::xmlname::matches_name_production;
use crate::dom::characterdata::CharacterData;
use crate::dom::document::Document;
use crate::dom::node::Node;
use crate::dom::window::Window;

/// An HTML processing instruction node.
#[dom_struct]
pub(crate) struct ProcessingInstruction {
    characterdata: CharacterData,
    target: TracedDOMString,
    #[no_trace]
    attributes: DomRefCell<Option<Attributes>>,
}

impl ProcessingInstruction {
    fn new_inherited(
        target: DOMString,
        data: DOMString,
        document: &Document,
    ) -> ProcessingInstruction {
        ProcessingInstruction {
            characterdata: CharacterData::new_inherited(data, document),
            target: target.traced(),
            attributes: DomRefCell::new(None),
        }
    }

    pub(crate) fn new(
        cx: &mut js::context::JSContext,
        target: DOMString,
        data: DOMString,
        document: &Document,
    ) -> DomRoot<ProcessingInstruction> {
        Node::reflect_node(
            cx,
            Box::new(ProcessingInstruction::new_inherited(target, data, document)),
            document,
        )
    }
}

impl ProcessingInstruction {
    pub(crate) fn target(&self) -> &TracedDOMString {
        &self.target
    }

    /// Called for every CharacterData mutation, including edits via Node and Range.
    pub(crate) fn invalidate_attributes(&self) {
        *self.attributes.borrow_mut() = None;
    }

    /// <https://dom.spec.whatwg.org/#update-attributes-from-data>
    fn attributes(&self) -> RefMut<'_, Attributes> {
        RefMut::map(self.attributes.borrow_mut(), |map| {
            map.get_or_insert_with(|| {
                parse_attributes(&self.characterdata.data()).unwrap_or_default()
            })
        })
    }

    /// <https://dom.spec.whatwg.org/#update-data-from-attributes>
    fn update_data(&self, cx: &mut JSContext) {
        let Some(attributes) = self.attributes.take() else {
            return;
        };
        let mut data = String::new();
        for (name, value) in &attributes {
            if !data.is_empty() {
                data.push(' ');
            }
            data.push_str(name);
            data.push_str("=\"");
            for c in value.chars() {
                match c {
                    '&' => data.push_str("&amp;"),
                    '<' => data.push_str("&lt;"),
                    '>' => data.push_str("&gt;"),
                    '"' => data.push_str("&quot;"),
                    _ => data.push(c),
                }
            }
            data.push('"');
        }

        // Use CharacterData's mutation records and live range adjustments.
        // The canonical serialization above already matches this map.
        self.characterdata.SetData(cx, data.into());
        *self.attributes.borrow_mut() = Some(attributes);
    }
}

type Attributes = IndexMap<String, String>;

/// <https://www.w3.org/TR/xml/#NT-S>
fn xml_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}

/// <https://www.w3.org/TR/xml/#NT-Char>
fn xml_char(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\r' | ' '..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..='\u{10FFFF}'
    )
}

/// Parse a single reference, without expanding document-defined entities or
/// scanning the replacement a second time.
fn reference(text: &str) -> Option<char> {
    match text {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        _ => {
            let number = text.strip_prefix('#')?;
            let (digits, base) = number
                .strip_prefix('x')
                .map_or((number, 10), |hex| (hex, 16));
            if !digits.chars().all(|c| c.is_digit(base)) {
                return None;
            }
            char::from_u32(u32::from_str_radix(digits, base).ok()?).filter(|c| xml_char(*c))
        }
    }
}

fn decode_value(raw: &str) -> Option<String> {
    if raw.contains('<') || !raw.chars().all(xml_char) {
        return None;
    }
    let mut parts = raw.split('&');
    let mut value = parts.next()?.to_owned();
    for part in parts {
        let (entity, rest) = part.split_once(';')?;
        value.push(reference(entity)?);
        value.push_str(rest);
    }
    Some(value)
}

/// <https://www.w3.org/TR/xml-stylesheet/#dt-parsing>
/// The entire string must match PseudoAtts. One malformed or repeated name
/// invalidates all the attributes, leaving the original data untouched.
fn parse_attributes(data: &str) -> Option<Attributes> {
    let mut input = data.trim_start_matches(xml_space);
    let mut result = Attributes::new();
    while !input.is_empty() {
        let (name, tail) = input.split_at(input.find(|c| c == '=' || xml_space(c))?);
        if !matches_name_production(name) || result.contains_key(name) {
            return None;
        }
        let tail = tail
            .trim_start_matches(xml_space)
            .strip_prefix('=')?
            .trim_start_matches(xml_space);
        let quote = tail.chars().next()?;
        if !matches!(quote, '\'' | '"') {
            return None;
        }
        let (raw, rest) = tail[1..].split_once(quote)?;
        result.insert(name.to_owned(), decode_value(raw)?);
        if !rest.is_empty() && !rest.starts_with(xml_space) {
            return None;
        }
        input = rest.trim_start_matches(xml_space);
    }
    Some(result)
}

impl ProcessingInstructionMethods<crate::DomTypeHolder> for ProcessingInstruction {
    /// <https://dom.spec.whatwg.org/#dom-processinginstruction-processinginstruction>
    fn Constructor(
        cx: &mut JSContext,
        window: &Window,
        proto: Option<HandleObject>,
        target: DOMString,
        data: DOMString,
    ) -> Fallible<DomRoot<Self>> {
        if !matches_name_production(&target.str()) || data.contains("?>") {
            return Err(Error::InvalidCharacter(None));
        }
        let document = window.Document();
        Ok(Node::reflect_node_with_proto(
            cx,
            Box::new(Self::new_inherited(target, data, &document)),
            &document,
            proto,
        ))
    }

    /// <https://dom.spec.whatwg.org/#dom-processinginstruction-target>
    fn Target(&self) -> DOMString {
        self.target.clone().root()
    }

    fn HasAttributes(&self) -> bool {
        !self.attributes().is_empty()
    }

    fn GetAttributeNames(&self) -> Vec<DOMString> {
        self.attributes()
            .keys()
            .map(|key| DOMString::from(key.as_str()))
            .collect()
    }

    fn GetAttribute(&self, name: DOMString) -> Option<DOMString> {
        self.attributes()
            .get(&*name.str())
            .map(|value| DOMString::from(value.as_str()))
    }

    fn HasAttribute(&self, name: DOMString) -> bool {
        self.attributes().contains_key(&*name.str())
    }

    fn SetAttribute(&self, cx: &mut JSContext, name: DOMString, value: DOMString) -> ErrorResult {
        if !matches_name_production(&name.str()) || !value.str().chars().all(xml_char) {
            return Err(Error::InvalidCharacter(None));
        }
        self.attributes().insert(name.into(), value.into());
        self.update_data(cx);
        Ok(())
    }

    fn RemoveAttribute(&self, cx: &mut JSContext, name: DOMString) {
        let removed = self.attributes().shift_remove(&*name.str());
        if removed.is_some() {
            self.update_data(cx);
        }
    }

    fn ToggleAttribute(
        &self,
        cx: &mut JSContext,
        name: DOMString,
        force: Option<bool>,
    ) -> Fallible<bool> {
        if !matches_name_production(&name.str()) {
            return Err(Error::InvalidCharacter(None));
        }
        let present = self.attributes().contains_key(&*name.str());
        if force == Some(present) {
            return Ok(present);
        }
        if present {
            self.attributes().shift_remove(&*name.str());
        } else {
            self.attributes().insert(name.into(), String::new());
        }
        self.update_data(cx);
        Ok(!present)
    }
}
