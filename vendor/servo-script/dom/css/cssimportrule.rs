/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::cell::RefCell;

use dom_struct::dom_struct;
use js::context::JSContext;
use script_bindings::reflector::reflect_dom_object;
use servo_arc::Arc;
use style::shared_lock::{Locked, SharedRwLockReadGuard, ToCssWithGuard};
use style::stylesheets::import_rule::ImportLayer;
use style::stylesheets::{CssRuleType, ImportRule};
use style_traits::ToCss;

use super::cssrule::{CSSRule, SpecificCSSRule};
use super::cssstylesheet::CSSStyleSheet;
use crate::dom::bindings::codegen::Bindings::CSSImportRuleBinding::CSSImportRuleMethods;
use crate::dom::bindings::codegen::Bindings::CSSRuleBinding::CSSRuleMethods;
use crate::dom::bindings::reflector::DomGlobal;
use crate::dom::bindings::root::{DomRoot, MutNullableDom};
use crate::dom::bindings::str::DOMString;
use crate::dom::cssgroupingrule::CSSGroupingRule;
use crate::dom::medialist::MediaList;
use crate::dom::window::Window;

#[dom_struct]
pub(crate) struct CSSImportRule {
    css_rule: CSSRule,
    media: MutNullableDom<MediaList>,
    sheet: MutNullableDom<CSSStyleSheet>,
    #[ignore_malloc_size_of = "Stylo"]
    #[no_trace]
    import_rule: RefCell<Arc<Locked<ImportRule>>>,
}

impl CSSImportRule {
    fn new_inherited(
        parent_rule: Option<&CSSGroupingRule>,
        parent_stylesheet: &CSSStyleSheet,
        import_rule: Arc<Locked<ImportRule>>,
    ) -> Self {
        CSSImportRule {
            css_rule: CSSRule::new_inherited(parent_rule, parent_stylesheet),
            import_rule: RefCell::new(import_rule),
            media: Default::default(),
            sheet: Default::default(),
        }
    }

    pub(crate) fn new(
        cx: &mut JSContext,
        window: &Window,
        parent_rule: Option<&CSSGroupingRule>,
        parent_stylesheet: &CSSStyleSheet,
        import_rule: Arc<Locked<ImportRule>>,
    ) -> DomRoot<Self> {
        reflect_dom_object(
            cx,
            Box::new(Self::new_inherited(
                parent_rule,
                parent_stylesheet,
                import_rule,
            )),
            window,
        )
    }

    pub(crate) fn update_rule(
        &self,
        import_rule: Arc<Locked<ImportRule>>,
        guard: &SharedRwLockReadGuard,
    ) {
        let new_rule = import_rule.read_with(guard);
        if let Some(media) = self.media.get() {
            media.update_media_list(new_rule.media.clone());
        }
        if let Some(sheet) = self.sheet.get()
            && let Some(style_sheet) = new_rule.stylesheet.as_sheet()
        {
            sheet.update_style_stylesheet(style_sheet, guard);
        }
        *self.import_rule.borrow_mut() = import_rule;
    }

    pub(super) fn origin_clean(&self) -> bool {
        let guard = self.css_rule.shared_lock().read();
        self.import_rule.borrow().read_with(&guard).origin_clean
    }

    pub(super) fn parent_sheet(&self) -> Option<DomRoot<CSSStyleSheet>> {
        self.css_rule.GetParentStyleSheet()
    }

    pub(super) fn media_list(&self, cx: &mut JSContext) -> DomRoot<MediaList> {
        self.media.or_init(|| {
            let media = {
                let guard = self.css_rule.shared_lock().read();
                self.import_rule.borrow().read_with(&guard).media.clone()
            };
            MediaList::new(
                cx,
                self.global().as_window(),
                self.css_rule.parent_stylesheet(),
                media,
            )
        })
    }
}

impl SpecificCSSRule for CSSImportRule {
    fn ty(&self) -> CssRuleType {
        CssRuleType::Import
    }

    fn get_css(&self) -> DOMString {
        let guard = self.css_rule.shared_lock().read();
        self.import_rule
            .borrow()
            .read_with(&guard)
            .to_css_string(&guard)
            .into()
    }
}

impl CSSImportRuleMethods<crate::DomTypeHolder> for CSSImportRule {
    /// <https://drafts.csswg.org/cssom/#dom-cssimportrule-href>
    fn Href(&self) -> DOMString {
        let guard = self.css_rule.shared_lock().read();
        self.import_rule
            .borrow()
            .read_with(&guard)
            .url
            .specified_url()
            .into()
    }

    /// <https://drafts.csswg.org/cssom/#dom-cssimportrule-supportstext>
    fn GetSupportsText(&self) -> Option<DOMString> {
        let guard = self.css_rule.shared_lock().read();
        self.import_rule
            .borrow()
            .read_with(&guard)
            .supports
            .as_ref()
            .map(|supports| supports.condition.to_css_string().into())
    }

    /// <https://drafts.csswg.org/cssom/#dom-cssimportrule-media>
    fn Media(&self, cx: &mut JSContext) -> DomRoot<MediaList> {
        self.media_list(cx)
    }

    /// <https://drafts.csswg.org/cssom/#dom-cssimportrule-stylesheet>
    fn GetStyleSheet(&self, cx: &mut JSContext) -> Option<DomRoot<CSSStyleSheet>> {
        if let Some(sheet) = self.sheet.get() {
            return Some(sheet);
        }
        // Release the style lock before allocating a JS wrapper. The
        // sheet's href is the resolved request, never a redirection target.
        let (sheet, href) = {
            let guard = self.css_rule.shared_lock().read();
            let import_rule = self.import_rule.borrow();
            let rule = import_rule.read_with(&guard);
            (
                rule.stylesheet.as_sheet()?.clone(),
                rule.url.as_str().into(),
            )
        };
        let wrapper = CSSStyleSheet::new(
            cx,
            self.global().as_window(),
            None,
            DOMString::from_static("text/css"),
            Some(href),
            sheet,
            None,
        );
        wrapper.set_import_owner(self);
        self.sheet.set(Some(&wrapper));
        Some(wrapper)
    }

    /// <https://drafts.csswg.org/cssom-1/#dom-cssimportrule-layername>
    fn GetLayerName(&self) -> Option<DOMString> {
        let guard = self.css_rule.shared_lock().read();
        match &self.import_rule.borrow().read_with(&guard).layer {
            ImportLayer::None => None,
            ImportLayer::Anonymous => Some(DOMString::new()),
            ImportLayer::Named(name) => Some(name.to_css_string().into()),
        }
    }
}
