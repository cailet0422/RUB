/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use super::cssstyledeclaration::CSSStyleDeclaration;
use super::cssstylevalue::property_id;
use crate::dom::bindings::codegen::Bindings::CSSStyleDeclarationBinding::CSSStyleDeclarationMethods;
use crate::dom::bindings::codegen::UnionTypes::CSSStyleValueOrUndefined;
use crate::dom::bindings::error::Fallible;
use crate::dom::bindings::iterable::Iterable;
use crate::dom::bindings::reflector::DomGlobal;
use js::context::{JSContext, NoGC};
use std::cmp::Ordering;
use std::iter::Iterator;

use dom_struct::dom_struct;
use rustc_hash::FxBuildHasher;
use script_bindings::domstring::TracedDOMString;
use script_bindings::reflector::{Reflector, reflect_dom_object};
use style::custom_properties;
use stylo_atoms::Atom;

use super::cssstylevalue::CSSStyleValue;
use crate::dom::bindings::codegen::Bindings::StylePropertyMapReadOnlyBinding::StylePropertyMapReadOnlyMethods;
use crate::dom::bindings::root::{Dom, DomRoot};
use crate::dom::bindings::str::DOMString;
use crate::dom::bindings::trace::HashMapTracedValues;
use crate::dom::globalscope::GlobalScope;

#[dom_struct]
pub(crate) struct StylePropertyMapReadOnly {
    reflector: Reflector,
    declaration: Option<Dom<CSSStyleDeclaration>>,
    entries: HashMapTracedValues<Atom, Dom<CSSStyleValue>, FxBuildHasher>,
}

impl StylePropertyMapReadOnly {
    fn new_inherited<Entries>(entries: Entries) -> StylePropertyMapReadOnly
    where
        Entries: IntoIterator<Item = (Atom, Dom<CSSStyleValue>)>,
    {
        StylePropertyMapReadOnly {
            reflector: Reflector::new(),
            declaration: None,
            entries: HashMapTracedValues(entries.into_iter().collect()),
        }
    }

    pub(crate) fn from_iter<Entries>(
        cx: &mut js::context::JSContext,
        global: &GlobalScope,
        entries: Entries,
    ) -> DomRoot<StylePropertyMapReadOnly>
    where
        Entries: IntoIterator<Item = (Atom, String)>,
    {
        let mut keys = Vec::new();
        rooted_vec!(let mut values);
        let iter = entries.into_iter();
        let (lo, _) = iter.size_hint();
        keys.reserve(lo);
        values.reserve(lo);
        for (key, value) in iter {
            let value = CSSStyleValue::new(cx, global, value);
            keys.push(key);
            values.push(Dom::from_ref(&*value));
        }
        let iter = keys.into_iter().zip(values.iter().cloned());
        reflect_dom_object(
            cx,
            Box::new(StylePropertyMapReadOnly::new_inherited(iter)),
            global,
        )
    }
}

impl StylePropertyMapReadOnly {
    pub(super) fn declaration(&self) -> Option<&CSSStyleDeclaration> {
        self.declaration.as_deref()
    }

    pub(super) fn for_declaration(decl: &CSSStyleDeclaration) -> Self {
        let mut map = Self::new_inherited(std::iter::empty());
        map.declaration = Some(Dom::from_ref(decl));
        map
    }
    pub(crate) fn computed(
        cx: &mut JSContext,
        global: &GlobalScope,
        decl: &CSSStyleDeclaration,
    ) -> DomRoot<Self> {
        reflect_dom_object(cx, Box::new(Self::for_declaration(decl)), global)
    }
    fn values(
        &self,
        cx: &mut JSContext,
        property: DOMString,
        first_only: bool,
    ) -> Fallible<Vec<DomRoot<CSSStyleValue>>> {
        if let Some(decl) = &self.declaration {
            let name = property.str();
            let id = property_id(&name)?;
            return Ok(decl
                .style_snapshot(cx, &id)
                .map_or_else(Vec::new, |s| s.reify(cx, &self.global(), &name, first_only)));
        }
        Ok(self
            .entries
            .get(&Atom::from(property))
            .map(|v| DomRoot::from_ref(&**v))
            .into_iter()
            .collect())
    }
}

impl Iterable for StylePropertyMapReadOnly {
    type Key = DOMString;
    type Value = Vec<DomRoot<CSSStyleValue>>;
    fn get_iterable_length(&self, cx: &mut JSContext) -> u32 {
        self.Size(cx.no_gc())
    }
    fn get_key_at_index(&self, cx: &mut JSContext, index: u32) -> DOMString {
        if let Some(declaration) = &self.declaration {
            return declaration.Item(cx.no_gc(), index);
        }
        self.GetProperties(cx.no_gc())
            .into_iter()
            .nth(index as usize)
            .unwrap_or_default()
    }
    fn get_value_at_index(&self, cx: &mut JSContext, index: u32) -> Self::Value {
        let name = self.get_key_at_index(cx, index);
        self.GetAll(cx, name).unwrap_or_default()
    }
}

impl StylePropertyMapReadOnlyMethods<crate::DomTypeHolder> for StylePropertyMapReadOnly {
    fn Get(&self, cx: &mut JSContext, property: DOMString) -> Fallible<CSSStyleValueOrUndefined> {
        Ok(self
            .values(cx, property, true)?
            .into_iter()
            .next()
            .map(CSSStyleValueOrUndefined::CSSStyleValue)
            .unwrap_or(CSSStyleValueOrUndefined::Undefined(())))
    }
    fn GetAll(
        &self,
        cx: &mut JSContext,
        property: DOMString,
    ) -> Fallible<Vec<DomRoot<CSSStyleValue>>> {
        self.values(cx, property, false)
    }
    fn Has(&self, cx: &mut JSContext, property: DOMString) -> Fallible<bool> {
        if let Some(decl) = &self.declaration {
            let id = property_id(&property.str())?;
            return Ok(decl
                .style_snapshot(cx, &id)
                .is_some_and(|s| !s.text.is_empty() || s.typed.is_some()));
        }
        Ok(self.entries.contains_key(&Atom::from(property)))
    }
    fn Size(&self, no_gc: &NoGC) -> u32 {
        self.declaration
            .as_ref()
            .map_or_else(|| self.entries.0.len() as u32, |d| d.Length(no_gc))
    }
    fn GetProperties(&self, no_gc: &NoGC) -> Vec<DOMString> {
        if let Some(decl) = &self.declaration {
            return (0..decl.Length(no_gc))
                .map(|i| decl.Item(no_gc, i))
                .collect();
        }
        let mut result: Vec<DOMString> = self
            .entries
            .0
            .keys()
            .map(|key| TracedDOMString::from(key.clone()).root())
            .collect();
        // https://drafts.css-houdini.org/css-typed-om-1/#dom-stylepropertymap-getproperties
        // requires this sort order
        result.sort_by(|key1, key2| {
            if let Ok(key1) = custom_properties::parse_name(&key1.str()) {
                if let Ok(key2) = custom_properties::parse_name(&key2.str()) {
                    key1.cmp(key2)
                } else {
                    Ordering::Greater
                }
            } else if custom_properties::parse_name(&key2.str()).is_ok() {
                Ordering::Less
            } else {
                key1.cmp(key2)
            }
        });
        result
    }
}
