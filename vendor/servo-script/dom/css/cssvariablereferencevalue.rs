/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use dom_struct::dom_struct;
use js::context::JSContext;
use js::rust::HandleObject;
use script_bindings::reflector::{Reflector, reflect_dom_object_with_proto};
use std::cell::RefCell;

use super::cssunparsedvalue::CSSUnparsedValue;
use crate::dom::bindings::codegen::Bindings::CSSVariableReferenceValueBinding::CSSVariableReferenceValueMethods;
use crate::dom::bindings::error::{Error, ErrorResult, Fallible};
use crate::dom::bindings::root::{Dom, DomRoot};
use crate::dom::bindings::str::DOMString;
use crate::dom::globalscope::GlobalScope;

#[dom_struct]
pub(crate) struct CSSVariableReferenceValue {
    reflector: Reflector,
    name: RefCell<String>,
    fallback: Option<Dom<CSSUnparsedValue>>,
}

impl CSSVariableReferenceValue {
    fn name(variable: DOMString) -> Fallible<String> {
        let text = variable.str();
        if style::custom_properties::parse_name(&text).is_err() {
            return Err(Error::Type(c"Invalid CSS custom property name".to_owned()));
        }
        Ok(text.to_string())
    }
    pub(super) fn write_variable(&self, s: &mut String) {
        let _ = cssparser::serialize_identifier(&self.name.borrow(), s);
    }
    pub(super) fn fallback(&self) -> Option<&CSSUnparsedValue> {
        self.fallback.as_deref()
    }
}

impl CSSVariableReferenceValueMethods<crate::DomTypeHolder> for CSSVariableReferenceValue {
    fn Constructor(
        cx: &mut JSContext,
        global: &GlobalScope,
        proto: Option<HandleObject>,
        variable: DOMString,
        fallback: Option<&CSSUnparsedValue>,
    ) -> Fallible<DomRoot<Self>> {
        let name = Self::name(variable)?;
        Ok(reflect_dom_object_with_proto(
            cx,
            Box::new(Self {
                reflector: Reflector::new(),
                name: RefCell::new(name),
                fallback: fallback.map(Dom::from_ref),
            }),
            global,
            proto,
        ))
    }
    fn Variable(&self) -> DOMString {
        DOMString::from(&**self.name.borrow())
    }
    fn SetVariable(&self, variable: DOMString) -> ErrorResult {
        *self.name.borrow_mut() = Self::name(variable)?;
        Ok(())
    }
    fn GetFallback(&self) -> Option<DomRoot<CSSUnparsedValue>> {
        self.fallback().map(DomRoot::from_ref)
    }
}
