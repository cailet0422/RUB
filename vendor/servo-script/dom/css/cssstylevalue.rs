/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use cssparser::Parser;
use dom_struct::dom_struct;
use js::context::JSContext;
use script_bindings::reflector::{Reflector, reflect_dom_object};
use servo_url::ServoUrl;
use style::context::QuirksMode;
use style::properties::CSSWideKeyword;
use style::properties::{
    Importance, PropertyDeclarationBlock, PropertyId, SourcePropertyDeclaration,
    parse_one_declaration_into,
};
use style::stylesheets::{CssRuleType, Origin, UrlExtraData};
use style::typed_om::{TypedValue, TypedValueList};
use style_traits::ParsingMode;

use super::cssimagevalue::CSSImageValue;
use super::csskeywordvalue::CSSKeywordValue;
use super::cssmathvalue::CSSMathValue;
use super::cssnumericvalue::CSSNumericValue;
use super::csstransformvalue::CSSTransformValue;
use super::cssunitvalue::CSSUnitValue;
use super::cssunparsedvalue::CSSUnparsedValue;
use crate::dom::bindings::codegen::Bindings::CSSKeywordValueBinding::CSSKeywordValueMethods;
use crate::dom::bindings::codegen::Bindings::CSSStyleValueBinding::CSSStyleValueMethods;
use crate::dom::bindings::error::{Error, Fallible};
use crate::dom::bindings::inheritance::Castable;

use crate::dom::bindings::root::DomRoot;
use crate::dom::bindings::str::DOMString;
use crate::dom::globalscope::GlobalScope;
use crate::dom::window::Window;

#[dom_struct]
pub(crate) struct CSSStyleValue {
    reflector: Reflector,
    value: String,
    // Non-reified values can only be reused for the original property.
    property: Option<String>,
}

/// A snapshot outside the GC heap. Do not allocate JS objects or reenter script
/// while holding a CSS rule or layout borrow.
pub(crate) struct StyleSnapshot {
    pub(crate) text: String,
    pub(crate) typed: Option<TypedValueList>,
}

pub(super) fn property_id(property: &str) -> Fallible<PropertyId> {
    PropertyId::parse_enabled_for_all_content(property)
        .map_err(|_| Error::Type(c"Unknown CSS property".to_owned()))
}

impl StyleSnapshot {
    pub(crate) fn read(block: &PropertyDeclarationBlock, id: &PropertyId) -> Self {
        let mut text = String::new();
        let _ = block.property_value_to_css(id, &mut text);
        let typed = block.property_value_to_typed_value_list(id).ok().flatten();
        Self { text, typed }
    }

    pub(super) fn parse(global: &GlobalScope, property: &str, text: &str) -> Fallible<Self> {
        if text.is_empty() {
            return Err(Error::Type(c"CSS value cannot be empty".to_owned()));
        }
        let id = property_id(property)?;
        let mut declarations = SourcePropertyDeclaration::default();
        let quirks=global.downcast::<Window>().map_or(QuirksMode::NoQuirks,|window| {
            use crate::dom::bindings::codegen::Bindings::WindowBinding::Window_Binding::WindowMethods;
            window.Document().quirks_mode()
        });
        parse_one_declaration_into(
            &mut declarations,
            id.clone(),
            text,
            Origin::Author,
            &UrlExtraData(global.get_url().get_arc()),
            None,
            ParsingMode::DEFAULT,
            quirks,
            CssRuleType::Style,
        )
        .map_err(|_| Error::Type(c"Invalid CSS value for property".to_owned()))?;
        let mut block = PropertyDeclarationBlock::new();
        block.extend(declarations.drain(), Importance::Normal);
        Ok(Self::read(&block, &id))
    }

    pub(super) fn reify(
        self,
        cx: &mut JSContext,
        global: &GlobalScope,
        property: &str,
        first_only: bool,
    ) -> Vec<DomRoot<CSSStyleValue>> {
        if let Some(list) = self.typed {
            let mut values = Vec::new();
            for typed in list.values.iter() {
                let v = match typed {
                    TypedValue::Numeric(n) => {
                        let Some(value) = CSSNumericValue::from_typed(cx, global, n, 0) else {
                            values.clear();
                            break;
                        };
                        DomRoot::upcast(value)
                    }
                    TypedValue::Unparsed(tokens) => {
                        let Some(value) = CSSUnparsedValue::from_typed(cx, global, tokens, 0)
                        else {
                            values.clear();
                            break;
                        };
                        DomRoot::upcast(value)
                    }
                    TypedValue::Keyword(k) => {
                        let Ok(value) =
                            CSSKeywordValue::Constructor(cx, global, None, DOMString::from(&*k.0))
                        else {
                            values.clear();
                            break;
                        };
                        DomRoot::upcast(value)
                    }
                    TypedValue::Transform(operations) => {
                        let Some(value) = CSSTransformValue::from_typed(cx, global, operations)
                        else {
                            values.clear();
                            break;
                        };
                        DomRoot::upcast(value)
                    }
                    TypedValue::Image(image) => {
                        DomRoot::upcast(CSSImageValue::from_typed(cx, global, image))
                    }
                };
                values.push(v);
                if first_only {
                    break;
                }
            }
            if !values.is_empty() {
                return values;
            }
        }
        if property.starts_with("--") && !self.text.is_empty() {
            use crate::dom::bindings::codegen::Bindings::CSSUnparsedValueBinding::CSSUnparsedValueMethods;
            use crate::dom::bindings::codegen::UnionTypes::StringOrCSSVariableReferenceValue as Member;
            return vec![DomRoot::upcast(CSSUnparsedValue::Constructor(
                cx,
                global,
                None,
                vec![Member::String(DOMString::from(self.text))],
            ))];
        }
        if self.text.is_empty() {
            return Vec::new();
        }
        // Some properties do not implement ToTyped yet. A shorthand
        // is opaque except for CSS-wide keywords and variable references.
        if let Ok(id) = property_id(property) {
            let mut keyword = CSSWideKeyword::from_ident(&self.text).is_ok();
            if !id.is_shorthand() {
                if let Some((n, u)) = CSSUnitValue::parse(&self.text) {
                    return vec![DomRoot::upcast(CSSUnitValue::new(cx, global, None, n, u))];
                }
                if !keyword
                    && self.text.len() <= 64
                    && self
                        .text
                        .bytes()
                        .all(|b| b.is_ascii_alphabetic() || b == b'-')
                {
                    id.collect_property_completion_keywords(&mut |keys| {
                        keyword |= keys.iter().any(|key| self.text.eq_ignore_ascii_case(key));
                    });
                }
            }
            if keyword
                && let Ok(word) = CSSKeywordValue::Constructor(
                    cx,
                    global,
                    None,
                    DOMString::from(self.text.as_str()),
                )
            {
                return vec![DomRoot::upcast(word)];
            }
        }
        let mut value = CSSStyleValue::new_inherited(self.text);
        value.property = Some(property.to_owned());
        vec![reflect_dom_object(cx, Box::new(value), global)]
    }
}

impl CSSStyleValue {
    pub(super) fn new_inherited(value: String) -> CSSStyleValue {
        CSSStyleValue {
            reflector: Reflector::new(),
            value,
            property: None,
        }
    }

    pub(crate) fn new(
        cx: &mut JSContext,
        global: &GlobalScope,
        value: String,
    ) -> DomRoot<CSSStyleValue> {
        reflect_dom_object(cx, Box::new(CSSStyleValue::new_inherited(value)), global)
    }

    pub(super) fn for_property(
        &self,
        global: &GlobalScope,
        property: &str,
        id: &PropertyId,
    ) -> Fallible<String> {
        if let Some(value) = self.downcast::<CSSUnparsedValue>() {
            return value
                .serialize()
                .ok_or_else(|| Error::Type(c"Cyclic or overlong unparsed value".to_owned()));
        }
        if let Some(name) = &self.property {
            if !(name == property
                || (!property.starts_with("--") && name.eq_ignore_ascii_case(property)))
            {
                return Err(Error::Type(
                    c"Style value belongs to a different property".to_owned(),
                ));
            }
        } else if property.starts_with("--") && !self.is::<CSSKeywordValue>() {
            return Err(Error::Type(
                c"Custom properties require an unparsed value".to_owned(),
            ));
        }
        let text = self.serialize();
        if self.property.is_none()
            && id.is_shorthand()
            && CSSWideKeyword::from_ident(&text).is_err()
        {
            return Err(Error::Type(
                c"Shorthand requires a string or its original CSSStyleValue".to_owned(),
            ));
        }
        if let Some(unit) = self.downcast::<CSSUnitValue>() {
            // A numeric zero must not be parsed as the unitless-zero
            // shorthand for a length. A calc token retains its dimension.
            if unit.unit_name() == "number" && unit.number() == 0.0 {
                StyleSnapshot::parse(global, property, "calc(0)")?;
            }
            // Range restrictions apply at computed-value time in math
            // functions. Preserve a negative specified value as a sum if
            // the property rejects it as a bare token.
            if unit.number() < 0.0 && StyleSnapshot::parse(global, property, &text).is_err() {
                return Ok(format!("calc({text})"));
            }
        }
        Ok(text)
    }

    pub(super) fn serialize(&self) -> String {
        if let Some(v) = self.downcast::<CSSTransformValue>() {
            return v.serialize();
        }
        if let Some(value) = self.downcast::<CSSMathValue>() {
            return value.serialize();
        }
        if let Some(value) = self.downcast::<CSSUnitValue>() {
            return value.serialize();
        }
        if let Some(value) = self.downcast::<CSSKeywordValue>() {
            return value.serialize();
        }
        if let Some(value) = self.downcast::<CSSUnparsedValue>() {
            return value.serialize().unwrap_or_default();
        }
        self.value.clone()
    }

    /// Parse the value as a url(). Relative worklet URLs need a base.
    pub(crate) fn get_url(&self, base_url: ServoUrl) -> Option<ServoUrl> {
        let mut parser = Parser::new(&self.value);
        parser
            .expect_url()
            .ok()
            .and_then(|string| base_url.join(&string).ok())
    }
}

impl CSSStyleValueMethods<crate::DomTypeHolder> for CSSStyleValue {
    fn Parse(
        cx: &mut JSContext,
        global: &GlobalScope,
        property: DOMString,
        css: DOMString,
    ) -> Fallible<DomRoot<Self>> {
        let prop = property.str();
        StyleSnapshot::parse(global, &prop, &css.str())?
            .reify(cx, global, &prop, true)
            .into_iter()
            .next()
            .ok_or_else(|| Error::Type(c"Missing CSS value".to_owned()))
    }

    fn ParseAll(
        cx: &mut JSContext,
        global: &GlobalScope,
        property: DOMString,
        css: DOMString,
    ) -> Fallible<Vec<DomRoot<Self>>> {
        let prop = property.str();
        Ok(StyleSnapshot::parse(global, &prop, &css.str())?.reify(cx, global, &prop, false))
    }

    fn Stringifier(&self) -> DOMString {
        DOMString::from(self.serialize())
    }
}
