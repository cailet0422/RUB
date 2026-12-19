/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::cell::RefCell;

use cssparser::{Parser, Token, TokenSerializationType};
use dom_struct::dom_struct;
use js::context::JSContext;
use js::rust::HandleObject;
use script_bindings::reflector::reflect_dom_object_with_proto;
use style::typed_om::{UnparsedSegment, UnparsedValue};

use super::cssstylevalue::CSSStyleValue;
use super::cssvariablereferencevalue::CSSVariableReferenceValue;
use crate::dom::bindings::codegen::Bindings::CSSUnparsedValueBinding::CSSUnparsedValueMethods;
use crate::dom::bindings::codegen::Bindings::CSSVariableReferenceValueBinding::CSSVariableReferenceValueMethods;
use crate::dom::bindings::codegen::UnionTypes::StringOrCSSVariableReferenceValue as Member;
use crate::dom::bindings::error::{Error, ErrorResult};
use crate::dom::bindings::root::{Dom, DomRoot};
use crate::dom::bindings::str::DOMString;
use crate::dom::globalscope::GlobalScope;

#[derive(JSTraceable, MallocSizeOf)]
enum Segment {
    Text(String),
    Reference(Dom<CSSVariableReferenceValue>),
}
impl From<&Member> for Segment {
    fn from(member: &Member) -> Self {
        match member {
            Member::String(text) => Self::Text(text.str().to_string()),
            Member::CSSVariableReferenceValue(r) => Self::Reference(Dom::from_ref(r)),
        }
    }
}

#[dom_struct]
pub(crate) struct CSSUnparsedValue {
    base: CSSStyleValue,
    segments: RefCell<Vec<Segment>>,
}

impl CSSUnparsedValue {
    pub(super) fn from_typed(
        cx: &mut JSContext,
        global: &GlobalScope,
        typed: &UnparsedValue,
        depth: u8,
    ) -> Option<DomRoot<Self>> {
        if depth >= 64 {
            return None;
        }
        let mut members = Vec::with_capacity(typed.len());
        for item in typed {
            members.push(match item {
                UnparsedSegment::String(s) => Member::String(DOMString::from(&**s)),
                UnparsedSegment::VariableReference(v) => {
                    let fallback = if v.has_fallback {
                        Some(Self::from_typed(cx, global, &v.fallback, depth + 1)?)
                    } else {
                        None
                    };
                    Member::CSSVariableReferenceValue(
                        CSSVariableReferenceValue::Constructor(
                            cx,
                            global,
                            None,
                            DOMString::from(&*v.variable),
                            fallback.as_deref(),
                        )
                        .ok()?,
                    )
                }
            });
        }
        Some(Self::Constructor(cx, global, None, members))
    }

    /// Objects are mutable and a fallback can point back to an ancestor.
    /// Track the active path rather than rejecting repeated siblings.
    pub(super) fn serialize(&self) -> Option<String> {
        let mut result = String::new();
        self.write(&mut result, &mut Vec::new(), &mut 65536)?;
        Some(result)
    }

    fn write(
        &self,
        out: &mut String,
        active: &mut Vec<*const Self>,
        budget: &mut usize,
    ) -> Option<()> {
        if active.len() >= 64 || active.contains(&std::ptr::from_ref(self)) {
            return None;
        }
        active.push(std::ptr::from_ref(self));
        let mut last = TokenSerializationType::Nothing;
        for member in self.segments.borrow().iter() {
            *budget = (*budget).checked_sub(1)?;
            match member {
                Segment::Text(text) => {
                    if out.len().saturating_add(text.len()) > 4 * 1024 * 1024 {
                        return None;
                    }
                    let mut input = Parser::new(text);
                    let mut first = true;
                    while let Ok(token) = input.next_including_whitespace() {
                        let kind = token.serialization_type();
                        if first && last.needs_separator_when_before(kind) {
                            out.push_str("/**/");
                        }
                        first = false;
                        last = match token {
                            Token::Function(_)
                            | Token::ParenthesisBlock
                            | Token::SquareBracketBlock
                            | Token::CurlyBracketBlock => TokenSerializationType::Other,
                            _ => kind,
                        };
                    }
                    out.push_str(text);
                }
                Segment::Reference(reference) => {
                    if last.needs_separator_when_before(TokenSerializationType::Function) {
                        out.push_str("/**/");
                    }
                    out.push_str("var(");
                    reference.write_variable(out);
                    if let Some(fallback) = reference.fallback() {
                        out.push(',');
                        fallback.write(out, active, budget)?;
                    }
                    out.push(')');
                    last = TokenSerializationType::Other;
                }
            }
            if out.len() > 4 * 1024 * 1024 {
                return None;
            }
        }
        active.pop();
        Some(())
    }
}

impl CSSUnparsedValueMethods<crate::DomTypeHolder> for CSSUnparsedValue {
    fn Constructor(
        cx: &mut JSContext,
        global: &GlobalScope,
        proto: Option<HandleObject>,
        members: Vec<Member>,
    ) -> DomRoot<Self> {
        let segments = members.iter().map(Segment::from).collect();
        reflect_dom_object_with_proto(
            cx,
            Box::new(Self {
                base: CSSStyleValue::new_inherited(String::new()),
                segments: RefCell::new(segments),
            }),
            global,
            proto,
        )
    }
    fn Length(&self) -> u32 {
        self.segments.borrow().len() as u32
    }
    fn IndexedGetter(&self, index: u32) -> Option<Member> {
        Some(match self.segments.borrow().get(index as usize)? {
            Segment::Text(text) => Member::String(DOMString::from(text.as_str())),
            Segment::Reference(r) => Member::CSSVariableReferenceValue(DomRoot::from_ref(r)),
        })
    }
    fn IndexedSetter(&self, index: u32, value: Member) -> ErrorResult {
        let mut items = self.segments.borrow_mut();
        let index = index as usize;
        if index > items.len() {
            return Err(Error::Range(c"Invalid CSS unparsed value index".to_owned()));
        }
        if index == items.len() {
            items.push(Segment::from(&value));
        } else {
            items[index] = Segment::from(&value);
        }
        Ok(())
    }
}
