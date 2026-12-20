/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::cell::RefCell;

use cssparser::Parser;
use dom_struct::dom_struct;
use js::context::{JSContext, NoGC};
use script_bindings::reflector::reflect_dom_object;
use servo_arc::Arc;
use style::counter_style::{CounterStyleRule, DescriptorId, parse_counter_style_name_definition};
use style::parser::ParserContext;
use style::shared_lock::{Locked, ToCssWithGuard};
use style::stylesheets::{CssRuleType, StylesheetInDocument};
use style_traits::{ParsingMode, ToCss};

use super::cssrule::{CSSRule, SpecificCSSRule};
use super::cssstylesheet::CSSStyleSheet;
use crate::dom::bindings::codegen::Bindings::CSSCounterStyleRuleBinding::CSSCounterStyleRuleMethods;
use crate::dom::bindings::root::DomRoot;
use crate::dom::bindings::str::DOMString;
use crate::dom::cssgroupingrule::CSSGroupingRule;
use crate::dom::window::Window;

/// <https://drafts.csswg.org/css-counter-styles/#the-csscounterstylerule-interface>
#[dom_struct]
pub(crate) struct CSSCounterStyleRule {
    css_rule: CSSRule,
    #[ignore_malloc_size_of = "Stylo"]
    #[no_trace]
    rule: RefCell<Arc<Locked<CounterStyleRule>>>,
}

impl CSSCounterStyleRule {
    pub(crate) fn new(
        cx: &mut JSContext,
        window: &Window,
        parent_rule: Option<&CSSGroupingRule>,
        parent_stylesheet: &CSSStyleSheet,
        rule: Arc<Locked<CounterStyleRule>>,
    ) -> DomRoot<Self> {
        reflect_dom_object(
            cx,
            Box::new(Self {
                css_rule: CSSRule::new_inherited(parent_rule, parent_stylesheet),
                rule: RefCell::new(rule),
            }),
            window,
        )
    }

    pub(crate) fn update_rule(&self, rule: Arc<Locked<CounterStyleRule>>) {
        *self.rule.borrow_mut() = rule;
    }

    fn descriptor(&self, id: DescriptorId) -> DOMString {
        let guard = self.css_rule.shared_lock().read();
        let mut text = String::new();
        self.rule
            .borrow()
            .read_with(&guard)
            .descriptors()
            .get(id, &mut text)
            .expect("Writing to a String cannot fail");
        text.into()
    }

    fn set_descriptor(&self, no_gc: &NoGC, id: DescriptorId, value: DOMString) {
        let sheet = self.css_rule.parent_stylesheet();
        // Copy-on-write can replace our rule. Do not hold a borrow of the
        // rule or any stylesheet guard across either owner notification.
        sheet.will_modify(no_gc);
        let (origin, url, quirks) = {
            let guard = self.css_rule.shared_lock().read();
            let style = sheet.style_stylesheet();
            let contents = style.contents(&guard);
            (
                contents.origin,
                contents.url_data.clone(),
                contents.quirks_mode,
            )
        };
        let context = ParserContext::new(
            origin,
            &url,
            Some(CssRuleType::CounterStyle),
            ParsingMode::DEFAULT,
            quirks,
            Default::default(),
            None,
            None,
            Default::default(),
        );
        let value = value.str();
        let changed = {
            let mut guard = self.css_rule.shared_lock().write();
            self.rule
                .borrow()
                .write_with(&mut guard)
                .set_descriptor(id, &context, &mut Parser::new(&value))
                .unwrap_or(false)
        };
        if changed {
            sheet.notify_invalidations(no_gc);
        }
    }
}

impl SpecificCSSRule for CSSCounterStyleRule {
    fn ty(&self) -> CssRuleType {
        CssRuleType::CounterStyle
    }

    fn get_css(&self) -> DOMString {
        let guard = self.css_rule.shared_lock().read();
        self.rule
            .borrow()
            .read_with(&guard)
            .to_css_string(&guard)
            .into()
    }
}

macro_rules! descriptor {
    ($getter:ident, $setter:ident) => {
        fn $getter(&self) -> DOMString {
            self.descriptor(DescriptorId::$getter)
        }

        fn $setter(&self, no_gc: &NoGC, value: DOMString) {
            self.set_descriptor(no_gc, DescriptorId::$getter, value);
        }
    };
}

impl CSSCounterStyleRuleMethods<crate::DomTypeHolder> for CSSCounterStyleRule {
    fn Name(&self) -> DOMString {
        let guard = self.css_rule.shared_lock().read();
        self.rule
            .borrow()
            .read_with(&guard)
            .name()
            .to_css_string()
            .into()
    }

    fn SetName(&self, no_gc: &NoGC, value: DOMString) {
        let value = value.str();
        let Ok(name) = Parser::new(&value).parse_entirely(parse_counter_style_name_definition)
        else {
            return;
        };
        {
            let guard = self.css_rule.shared_lock().read();
            if self.rule.borrow().read_with(&guard).name() == &name {
                return;
            }
        }
        let sheet = self.css_rule.parent_stylesheet();
        sheet.will_modify(no_gc);
        {
            let mut guard = self.css_rule.shared_lock().write();
            self.rule.borrow().write_with(&mut guard).set_name(name);
        }
        sheet.notify_invalidations(no_gc);
    }

    descriptor!(System, SetSystem);
    descriptor!(Negative, SetNegative);
    descriptor!(Prefix, SetPrefix);
    descriptor!(Suffix, SetSuffix);
    descriptor!(Range, SetRange);
    descriptor!(Pad, SetPad);
    descriptor!(Fallback, SetFallback);
    descriptor!(Symbols, SetSymbols);
    descriptor!(AdditiveSymbols, SetAdditiveSymbols);
    descriptor!(SpeakAs, SetSpeakAs);
}
