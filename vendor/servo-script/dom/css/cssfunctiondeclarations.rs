/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::cell::RefCell;

use cssparser::Parser;
use dom_struct::dom_struct;
use js::context::{JSContext, NoGC};
use script_bindings::reflector::reflect_dom_object;
use servo_arc::Arc;
use style::parser::ParserContext;
use style::shared_lock::{Locked, ToCssWithGuard};
use style::stylesheets::{CssRuleType, FunctionDeclarations, StylesheetInDocument};
use style_traits::ParsingMode;

use super::cssfunctiondescriptors::CSSFunctionDescriptors;
use super::cssgroupingrule::CSSGroupingRule;
use super::cssrule::{CSSRule, SpecificCSSRule};
use super::cssstylesheet::CSSStyleSheet;
use crate::dom::bindings::codegen::Bindings::CSSFunctionDeclarationsBinding::CSSFunctionDeclarationsMethods;
use crate::dom::bindings::reflector::DomGlobal;
use crate::dom::bindings::root::{DomRoot, MutNullableDom};
use crate::dom::bindings::str::DOMString;
use crate::dom::window::Window;

#[dom_struct]
pub(crate) struct CSSFunctionDeclarations {
    css_rule: CSSRule,
    #[ignore_malloc_size_of = "Stylo"]
    #[no_trace]
    block: RefCell<Arc<Locked<FunctionDeclarations>>>,
    style: MutNullableDom<CSSFunctionDescriptors>,
}

impl CSSFunctionDeclarations {
    pub(crate) fn new(
        cx: &mut JSContext,
        window: &Window,
        parent: Option<&CSSGroupingRule>,
        sheet: &CSSStyleSheet,
        block: Arc<Locked<FunctionDeclarations>>,
    ) -> DomRoot<Self> {
        reflect_dom_object(
            cx,
            Box::new(Self {
                css_rule: CSSRule::new_inherited(parent, sheet),
                block: RefCell::new(block),
                style: Default::default(),
            }),
            window,
        )
    }

    pub(crate) fn update_rule(&self, block: Arc<Locked<FunctionDeclarations>>) {
        *self.block.borrow_mut() = block;
    }

    pub(crate) fn read<R>(&self, f: impl FnOnce(&FunctionDeclarations) -> R) -> R {
        let guard = self.css_rule.shared_lock().read();
        f(self.block.borrow().read_with(&guard))
    }

    pub(crate) fn edit(
        &self,
        no_gc: &NoGC,
        change: impl FnOnce(&ParserContext, &mut FunctionDeclarations) -> bool,
    ) {
        let sheet = self.css_rule.parent_stylesheet();
        // Copy-on-write may replace the backing block, including for an
        // existing descriptors object retained by the script.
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
            Some(CssRuleType::Function),
            ParsingMode::DEFAULT,
            quirks,
            Default::default(),
            None,
            None,
            Default::default(),
        );
        let changed = {
            let mut guard = self.css_rule.shared_lock().write();
            change(&context, self.block.borrow().write_with(&mut guard))
        };
        if changed {
            sheet.notify_invalidations(no_gc);
        }
    }

    pub(crate) fn replace_text(&self, no_gc: &NoGC, css: &str) {
        self.edit(no_gc, |context, block| {
            block.values = FunctionDeclarations::parse(context, &mut Parser::new(css)).values;
            true
        });
    }
}

impl SpecificCSSRule for CSSFunctionDeclarations {
    fn ty(&self) -> CssRuleType {
        CssRuleType::FunctionDeclarations
    }

    fn get_css(&self) -> DOMString {
        let guard = self.css_rule.shared_lock().read();
        self.block
            .borrow()
            .read_with(&guard)
            .to_css_string(&guard)
            .into()
    }
}

impl CSSFunctionDeclarationsMethods<crate::DomTypeHolder> for CSSFunctionDeclarations {
    fn Style(&self, cx: &mut JSContext) -> DomRoot<CSSFunctionDescriptors> {
        self.style
            .or_init(|| CSSFunctionDescriptors::new(cx, &self.global(), self))
    }
}
