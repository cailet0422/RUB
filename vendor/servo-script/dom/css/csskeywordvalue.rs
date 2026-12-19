/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use super::cssstylevalue::CSSStyleValue;
use crate::dom::bindings::codegen::Bindings::CSSKeywordValueBinding::CSSKeywordValueMethods;
use crate::dom::bindings::error::{Error, ErrorResult, Fallible};
use crate::dom::bindings::root::DomRoot;
use crate::dom::bindings::str::DOMString;
use crate::dom::globalscope::GlobalScope;
use dom_struct::dom_struct;
use js::context::JSContext;
use js::rust::HandleObject;
use script_bindings::reflector::reflect_dom_object_with_proto;
use std::cell::RefCell;

#[dom_struct]
pub(crate) struct CSSKeywordValue {
    base: CSSStyleValue,
    keyword: RefCell<String>,
}

impl CSSKeywordValue {
    pub(crate) fn serialize(&self) -> String {
        let mut text = String::new();
        let _ = cssparser::serialize_identifier(&self.keyword.borrow(), &mut text);
        text
    }

    fn keyword(value: DOMString) -> Fallible<String> {
        if value.is_empty() {
            return Err(Error::Type(c"Empty keyword".to_owned()));
        }
        Ok(value.str().to_string())
    }
}

impl CSSKeywordValueMethods<crate::DomTypeHolder> for CSSKeywordValue {
    fn Constructor(
        cx: &mut JSContext,
        global: &GlobalScope,
        proto: Option<HandleObject>,
        value: DOMString,
    ) -> Fallible<DomRoot<Self>> {
        let keyword = Self::keyword(value)?;
        Ok(reflect_dom_object_with_proto(
            cx,
            Box::new(Self {
                base: CSSStyleValue::new_inherited(String::new()),
                keyword: RefCell::new(keyword),
            }),
            global,
            proto,
        ))
    }
    fn Value(&self) -> DOMString {
        DOMString::from(&**self.keyword.borrow())
    }
    fn SetValue(&self, value: DOMString) -> ErrorResult {
        *self.keyword.borrow_mut() = Self::keyword(value)?;
        Ok(())
    }
}
