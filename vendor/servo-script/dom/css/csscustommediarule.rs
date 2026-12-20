/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::cell::RefCell;

use dom_struct::dom_struct;
use js::context::JSContext;
use script_bindings::reflector::reflect_dom_object;
use servo_arc::Arc;
use style::shared_lock::ToCssWithGuard;
use style::stylesheets::{CssRuleType, CustomMediaCondition, CustomMediaRule};

use super::cssgroupingrule::CSSGroupingRule;
use super::cssrule::{CSSRule, SpecificCSSRule};
use super::cssstylesheet::CSSStyleSheet;
use crate::dom::bindings::codegen::Bindings::CSSCustomMediaRuleBinding::CSSCustomMediaRuleMethods;
use crate::dom::bindings::codegen::UnionTypes::BooleanOrMediaList;
use crate::dom::bindings::reflector::DomGlobal;
use crate::dom::bindings::root::{DomRoot, MutNullableDom};
use crate::dom::bindings::str::DOMString;
use crate::dom::medialist::MediaList;
use crate::dom::window::Window;

/// <https://drafts.csswg.org/mediaqueries-5/#custom-mq-cssom>
#[dom_struct]
pub(crate) struct CSSCustomMediaRule {
    rule: CSSRule,
    #[ignore_malloc_size_of = "Stylo"]
    #[no_trace]
    inner: RefCell<Arc<CustomMediaRule>>,
    media_list: MutNullableDom<MediaList>,
}

impl CSSCustomMediaRule {
    pub(crate) fn new(
        cx: &mut JSContext,
        window: &Window,
        parent_rule: Option<&CSSGroupingRule>,
        parent_stylesheet: &CSSStyleSheet,
        inner: Arc<CustomMediaRule>,
    ) -> DomRoot<Self> {
        reflect_dom_object(
            cx,
            Box::new(Self {
                rule: CSSRule::new_inherited(parent_rule, parent_stylesheet),
                inner: RefCell::new(inner),
                media_list: MutNullableDom::new(None),
            }),
            window,
        )
    }

    /// Retarget the existing list when a shared sheet becomes writable.
    pub(crate) fn update_rule(&self, rule: Arc<CustomMediaRule>) {
        if let CustomMediaCondition::MediaList(queries) = &rule.condition
            && let Some(list) = self.media_list.get()
        {
            list.update_media_list(queries.clone());
        }
        *self.inner.borrow_mut() = rule;
    }
}

impl SpecificCSSRule for CSSCustomMediaRule {
    fn ty(&self) -> CssRuleType {
        CssRuleType::CustomMedia
    }

    fn get_css(&self) -> DOMString {
        let guard = self.rule.shared_lock().read();
        self.inner.borrow().to_css_string(&guard).into()
    }
}

impl CSSCustomMediaRuleMethods<crate::DomTypeHolder> for CSSCustomMediaRule {
    fn Name(&self) -> DOMString {
        self.inner.borrow().name.0.to_string().into()
    }

    fn Query(&self, cx: &mut JSContext) -> BooleanOrMediaList {
        let queries = match &self.inner.borrow().condition {
            CustomMediaCondition::True => return BooleanOrMediaList::Boolean(true),
            CustomMediaCondition::False => return BooleanOrMediaList::Boolean(false),
            CustomMediaCondition::MediaList(list) => list.clone(),
        };
        BooleanOrMediaList::MediaList(self.media_list.or_init(|| {
            MediaList::new(
                cx,
                self.global().as_window(),
                self.rule.parent_stylesheet(),
                queries,
            )
        }))
    }
}
