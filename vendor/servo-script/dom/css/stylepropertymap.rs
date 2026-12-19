/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use dom_struct::dom_struct;
use js::context::JSContext;
use script_bindings::reflector::reflect_dom_object;

use super::cssstyledeclaration::CSSStyleDeclaration;
use super::cssstylevalue::{StyleSnapshot, property_id};
use super::stylepropertymapreadonly::StylePropertyMapReadOnly;
use crate::dom::bindings::codegen::Bindings::CSSStyleDeclarationBinding::CSSStyleDeclarationMethods;
use crate::dom::bindings::codegen::Bindings::StylePropertyMapBinding::StylePropertyMapMethods;
use crate::dom::bindings::codegen::UnionTypes::CSSStyleValueOrString;
use crate::dom::bindings::error::{Error, ErrorResult, Fallible};
use crate::dom::bindings::reflector::DomGlobal;
use crate::dom::bindings::root::DomRoot;
use crate::dom::bindings::str::DOMString;
use crate::dom::globalscope::GlobalScope;

#[dom_struct]
pub(crate) struct StylePropertyMap {
    base: StylePropertyMapReadOnly,
}

impl StylePropertyMap {
    pub(crate) fn new(
        cx: &mut JSContext,
        global: &GlobalScope,
        declaration: &CSSStyleDeclaration,
    ) -> DomRoot<Self> {
        reflect_dom_object(
            cx,
            Box::new(Self {
                base: StylePropertyMapReadOnly::for_declaration(declaration),
            }),
            global,
        )
    }

    fn declaration(&self) -> Fallible<&CSSStyleDeclaration> {
        self.base.declaration().ok_or(Error::InvalidState(None))
    }
    fn update(
        &self,
        cx: &mut JSContext,
        property: DOMString,
        values: Vec<CSSStyleValueOrString>,
        append: bool,
    ) -> ErrorResult {
        let declaration = self.declaration()?;
        let name = property.str();
        let id = property_id(&name)?;
        if append && (!is_list(&name) || declaration.pending_substitution(&id)) {
            return Err(Error::Type(c"Cannot append to this property".to_owned()));
        }
        if values.is_empty() {
            if append {
                return Ok(());
            }
            return Err(Error::Type(c"CSS property needs a value".to_owned()));
        }
        if values.len() > 1 && !is_list(&name) {
            return Err(Error::Type(c"CSS property is not list-valued".to_owned()));
        }
        let multiple = values.len() > 1;
        let mut text = if append {
            declaration
                .GetPropertyValue(cx.no_gc(), property.clone())
                .str()
                .to_string()
        } else {
            String::new()
        };
        for value in values {
            let input = match value {
                CSSStyleValueOrString::String(s) => s.str().to_string(),
                CSSStyleValueOrString::CSSStyleValue(v) => {
                    v.for_property(&self.global(), &name, &id)?
                }
            };
            if append || multiple {
                let parsed = StyleSnapshot::parse(&self.global(), &name, &input)?;
                if parsed.typed.as_ref().is_some_and(|list| {
                    list.values
                        .iter()
                        .any(|item| matches!(item, style::typed_om::TypedValue::Unparsed(_)))
                }) {
                    return Err(Error::Type(
                        c"Cannot combine unresolved variables".to_owned(),
                    ));
                }
            }
            if !text.is_empty() {
                text.push_str(", ");
            }
            text.push_str(&input);
        }
        // Validate before mutating. CSSStyleDeclaration silently drops invalid
        // values, while Typed OM must throw without touching the current value.
        StyleSnapshot::parse(&self.global(), &name, &text)?;
        drop(name);
        declaration.SetProperty(cx, property, DOMString::from(text), DOMString::new())
    }
}

fn is_list(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "animation-name"
            | "animation-duration"
            | "animation-delay"
            | "animation-timing-function"
            | "animation-iteration-count"
            | "animation-direction"
            | "animation-fill-mode"
            | "animation-play-state"
            | "transition-property"
            | "transition-duration"
            | "transition-delay"
            | "transition-timing-function"
            | "transition-behavior"
            | "background-image"
            | "background-position-x"
            | "background-position-y"
            | "background-clip"
            | "background-attachment"
            | "background-blend-mode"
            | "background-origin"
            | "background-repeat"
            | "background-size"
            | "box-shadow"
            | "text-shadow"
            | "font-family"
            | "mask-image"
            | "mask-origin"
            | "mask-clip"
            | "mask-repeat"
            | "mask-size"
            | "mask-composite"
            | "mask-mode"
            | "will-change"
    )
}

impl StylePropertyMapMethods<crate::DomTypeHolder> for StylePropertyMap {
    fn Set(
        &self,
        cx: &mut JSContext,
        property: DOMString,
        values: Vec<CSSStyleValueOrString>,
    ) -> ErrorResult {
        self.update(cx, property, values, false)
    }
    fn Append(
        &self,
        cx: &mut JSContext,
        property: DOMString,
        values: Vec<CSSStyleValueOrString>,
    ) -> ErrorResult {
        self.update(cx, property, values, true)
    }
    fn Delete(&self, cx: &mut JSContext, property: DOMString) -> ErrorResult {
        property_id(&property.str())?;
        self.declaration()?.RemoveProperty(cx, property).map(|_| ())
    }
    fn Clear(&self, cx: &mut JSContext) -> ErrorResult {
        self.declaration()?.SetCssText(cx, DOMString::new())
    }
}
