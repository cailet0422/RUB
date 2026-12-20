/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::cell::RefCell;

use dom_struct::dom_struct;
use js::context::JSContext;
use script_bindings::reflector::reflect_dom_object;
use servo_arc::Arc;
use style::shared_lock::{Locked, SharedRwLockReadGuard, ToCssWithGuard};
use style::stylesheets::{CssRuleType, CssRules, FunctionRule};

use crate::dom::bindings::codegen::Bindings::CSSFunctionRuleBinding::{
    CSSFunctionParameter, CSSFunctionRuleMethods,
};
use style_traits::ToCss;

use super::cssgroupingrule::CSSGroupingRule;
use super::cssrule::SpecificCSSRule;
use super::cssstylesheet::CSSStyleSheet;
use crate::dom::bindings::root::DomRoot;
use crate::dom::bindings::str::DOMString;
use crate::dom::window::Window;

#[dom_struct]
pub(crate) struct CSSFunctionRule {
    css_grouping_rule: CSSGroupingRule,
    #[ignore_malloc_size_of = "Stylo"]
    #[no_trace]
    function_rule: RefCell<Arc<FunctionRule>>,
}

impl CSSFunctionRule {
    pub(crate) fn new_inherited(
        parent_rule: Option<&CSSGroupingRule>,
        parent_stylesheet: &CSSStyleSheet,
        function_rule: Arc<FunctionRule>,
    ) -> CSSFunctionRule {
        CSSFunctionRule {
            css_grouping_rule: CSSGroupingRule::new_inherited(parent_rule, parent_stylesheet),
            function_rule: RefCell::new(function_rule),
        }
    }

    pub(crate) fn new(
        cx: &mut JSContext,
        window: &Window,
        parent_rule: Option<&CSSGroupingRule>,
        parent_stylesheet: &CSSStyleSheet,
        function_rule: Arc<FunctionRule>,
    ) -> DomRoot<CSSFunctionRule> {
        reflect_dom_object(
            cx,
            Box::new(CSSFunctionRule::new_inherited(
                parent_rule,
                parent_stylesheet,
                function_rule,
            )),
            window,
        )
    }

    pub(crate) fn clone_rules(&self) -> Arc<Locked<CssRules>> {
        self.function_rule.borrow().rules.clone()
    }

    pub(crate) fn update_rule(
        &self,
        function_rule: Arc<FunctionRule>,
        guard: &SharedRwLockReadGuard,
    ) {
        self.css_grouping_rule
            .update_rules(&function_rule.rules, guard);
        *self.function_rule.borrow_mut() = function_rule;
    }
}

impl SpecificCSSRule for CSSFunctionRule {
    fn ty(&self) -> CssRuleType {
        CssRuleType::Function
    }

    fn get_css(&self) -> DOMString {
        let guard = self.css_grouping_rule.shared_lock().read();
        self.function_rule.borrow().to_css_string(&guard).into()
    }
}

impl CSSFunctionRuleMethods<crate::DomTypeHolder> for CSSFunctionRule {
    fn Name(&self) -> DOMString {
        DOMString::from(&*self.function_rule.borrow().signature.name.0)
    }

    fn GetParameters(&self) -> Vec<CSSFunctionParameter> {
        self.function_rule
            .borrow()
            .signature
            .parameters
            .iter()
            .map(|p| CSSFunctionParameter {
                name: format!("--{}", p.name).into(),
                type_: p.syntax.to_css_string().into(),
                defaultValue: p.default_value.as_ref().map(|v| v.css_text().into()),
            })
            .collect()
    }

    fn ReturnType(&self) -> DOMString {
        self.function_rule
            .borrow()
            .signature
            .return_type
            .to_css_string()
            .into()
    }
}
