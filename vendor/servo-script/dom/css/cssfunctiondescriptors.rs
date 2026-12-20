/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use cssparser::Parser;
use dom_struct::dom_struct;
use js::context::{JSContext, NoGC};
use script_bindings::reflector::reflect_dom_object;
use style::Atom;
use style::custom_properties::parse_name;
use style::stylesheets::FunctionDeclarations;

use super::cssfunctiondeclarations::CSSFunctionDeclarations;
use super::cssrule::{CSSRule, SpecificCSSRule};
use super::cssstyledeclaration::{CSSModificationAccess, CSSStyleDeclaration, CSSStyleOwner};
use crate::dom::GlobalScope;
use crate::dom::bindings::codegen::Bindings::CSSFunctionDescriptorsBinding::CSSFunctionDescriptorsMethods;
use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::root::{Dom, DomRoot};
use crate::dom::bindings::str::DOMString;

#[dom_struct]
pub(crate) struct CSSFunctionDescriptors {
    declaration: CSSStyleDeclaration,
    owner: Dom<CSSFunctionDeclarations>,
}

impl CSSFunctionDescriptors {
    pub(crate) fn new(
        cx: &mut JSContext,
        global: &GlobalScope,
        owner: &CSSFunctionDeclarations,
    ) -> DomRoot<Self> {
        // Ordinary CSS properties do not apply. All descriptor mutations
        // below go through the rule, never through a style declaration block.
        reflect_dom_object(
            cx,
            Box::new(Self {
                declaration: CSSStyleDeclaration::new_inherited(
                    CSSStyleOwner::Null,
                    None,
                    CSSModificationAccess::Readonly,
                ),
                owner: Dom::from_ref(owner),
            }),
            global,
        )
    }

    fn key(name: &str) -> Result<Option<Atom>, ()> {
        if name.eq_ignore_ascii_case("result") {
            Ok(None)
        } else {
            parse_name(name).map(|local| Some(Atom::from(local)))
        }
    }

    pub(crate) fn parent(&self) -> DomRoot<CSSRule> {
        DomRoot::from_ref(self.owner.upcast())
    }

    pub(crate) fn length(&self) -> u32 {
        self.owner.read(|block| block.values.len() as u32)
    }

    pub(crate) fn item(&self, index: u32) -> Option<DOMString> {
        self.owner.read(|block| {
            let (key, _) = block.values.get(index as usize)?;
            Some(match key {
                Some(name) => format!("--{name}").into(),
                None => DOMString::from_static("result"),
            })
        })
    }

    pub(crate) fn get_property_value(&self, name: &str) -> DOMString {
        let Ok(key) = Self::key(name) else {
            return DOMString::new();
        };
        self.owner.read(|block| {
            block
                .values
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| DOMString::from(v.css_text()))
                .unwrap_or_default()
        })
    }

    pub(crate) fn remove_property(&self, no_gc: &NoGC, name: &str) -> DOMString {
        let Ok(key) = Self::key(name) else {
            return DOMString::new();
        };
        let mut old = DOMString::new();
        self.owner.edit(no_gc, |_, block| {
            let Some(index) = block.values.iter().position(|(k, _)| *k == key) else {
                return false;
            };
            old = block.values.remove(index).1.css_text().into();
            true
        });
        old
    }

    pub(crate) fn set_property(&self, no_gc: &NoGC, name: &str, value: &str, priority: &str) {
        if value.is_empty() {
            self.remove_property(no_gc, name);
            return;
        }
        if !priority.is_empty() || Self::key(name).is_err() {
            return;
        }
        self.owner.edit(no_gc, |context, block| {
            let Ok((key, value)) =
                FunctionDeclarations::parse_descriptor(context, name, &mut Parser::new(value))
            else {
                return false;
            };
            if let Some((_, old)) = block.values.iter_mut().find(|(k, _)| *k == key) {
                *old = value;
            } else {
                block.values.push((key, value));
            }
            true
        });
    }

    pub(crate) fn text(&self) -> DOMString {
        self.owner.get_css()
    }

    pub(crate) fn set_text(&self, no_gc: &NoGC, text: &str) {
        self.owner.replace_text(no_gc, text);
    }
}

impl CSSFunctionDescriptorsMethods<crate::DomTypeHolder> for CSSFunctionDescriptors {
    fn IndexedGetter(&self, index: u32) -> Option<DOMString> {
        self.item(index)
    }

    fn Length(&self, _: &JSContext) -> u32 {
        self.length()
    }

    fn Result(&self) -> DOMString {
        self.get_property_value("result")
    }

    fn SetResult(&self, no_gc: &NoGC, value: DOMString) {
        self.set_property(no_gc, "result", &value.str(), "");
    }
}
