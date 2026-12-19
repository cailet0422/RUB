/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use super::cssstylevalue::CSSStyleValue;
use crate::dom::bindings::root::DomRoot;
use crate::dom::globalscope::GlobalScope;
use dom_struct::dom_struct;
use js::context::JSContext;
use script_bindings::reflector::reflect_dom_object;
use style::typed_om::ImageValue;
use style_traits::ToCss;

#[dom_struct]
pub(crate) struct CSSImageValue {
    base: CSSStyleValue,
}

impl CSSImageValue {
    pub(super) fn from_typed(
        cx: &mut JSContext,
        global: &GlobalScope,
        image: &ImageValue,
    ) -> DomRoot<Self> {
        let css = match image {
            ImageValue::Computed(url) => url.to_css_string(),
            ImageValue::Specified(url) => url.to_css_string(),
        };
        reflect_dom_object(
            cx,
            Box::new(Self {
                base: CSSStyleValue::new_inherited(css),
            }),
            global,
        )
    }
}
