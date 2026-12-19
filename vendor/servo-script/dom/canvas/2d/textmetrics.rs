/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

#![cfg_attr(crown, allow(crown::jscontext_first_arg))]

use dom_struct::dom_struct;
use js::context::JSContext;
use script_bindings::reflector::{Reflector, reflect_dom_object};

use crate::dom::bindings::codegen::Bindings::TextMetricsBinding::TextMetricsMethods;
use crate::dom::bindings::num::Finite;
use crate::dom::bindings::root::DomRoot;
use crate::dom::globalscope::GlobalScope;

#[dom_struct]
#[expect(non_snake_case)]
pub(crate) struct TextMetrics {
    reflector_: Reflector,
    width: Finite<f64>,
    actualBoundingBoxLeft: Finite<f64>,
    actualBoundingBoxRight: Finite<f64>,
    fontBoundingBoxAscent: Finite<f64>,
    fontBoundingBoxDescent: Finite<f64>,
    actualBoundingBoxAscent: Finite<f64>,
    actualBoundingBoxDescent: Finite<f64>,
    emHeightAscent: Finite<f64>,
    emHeightDescent: Finite<f64>,
    hangingBaseline: Finite<f64>,
    alphabeticBaseline: Finite<f64>,
    ideographicBaseline: Finite<f64>,
}

/// Named fields keep glyph ink, font extents and em-box dimensions distinct.
#[derive(Default)]
pub(crate) struct TextMetricsValues {
    pub(crate) width: f64,
    pub(crate) actual_bounding_box_left: f64,
    pub(crate) actual_bounding_box_right: f64,
    pub(crate) font_bounding_box_ascent: f64,
    pub(crate) font_bounding_box_descent: f64,
    pub(crate) actual_bounding_box_ascent: f64,
    pub(crate) actual_bounding_box_descent: f64,
    pub(crate) em_height_ascent: f64,
    pub(crate) em_height_descent: f64,
    pub(crate) hanging_baseline: f64,
    pub(crate) alphabetic_baseline: f64,
    pub(crate) ideographic_baseline: f64,
}

impl TextMetrics {
    pub(crate) fn new(
        global: &GlobalScope,
        cx: &mut JSContext,
        values: TextMetricsValues,
    ) -> DomRoot<TextMetrics> {
        reflect_dom_object(
            cx,
            Box::new(TextMetrics {
                reflector_: Reflector::new(),
                width: Finite::wrap(values.width),
                actualBoundingBoxLeft: Finite::wrap(values.actual_bounding_box_left),
                actualBoundingBoxRight: Finite::wrap(values.actual_bounding_box_right),
                fontBoundingBoxAscent: Finite::wrap(values.font_bounding_box_ascent),
                fontBoundingBoxDescent: Finite::wrap(values.font_bounding_box_descent),
                actualBoundingBoxAscent: Finite::wrap(values.actual_bounding_box_ascent),
                actualBoundingBoxDescent: Finite::wrap(values.actual_bounding_box_descent),
                emHeightAscent: Finite::wrap(values.em_height_ascent),
                emHeightDescent: Finite::wrap(values.em_height_descent),
                hangingBaseline: Finite::wrap(values.hanging_baseline),
                alphabeticBaseline: Finite::wrap(values.alphabetic_baseline),
                ideographicBaseline: Finite::wrap(values.ideographic_baseline),
            }),
            global,
        )
    }
}

impl TextMetricsMethods<crate::DomTypeHolder> for TextMetrics {
    /// <https://html.spec.whatwg.org/multipage/#dom-textmetrics-width>
    fn Width(&self) -> Finite<f64> {
        self.width
    }

    /// <https://html.spec.whatwg.org/multipage/#dom-textmetrics-actualboundingboxleft>
    fn ActualBoundingBoxLeft(&self) -> Finite<f64> {
        self.actualBoundingBoxLeft
    }

    /// <https://html.spec.whatwg.org/multipage/#dom-textmetrics-actualboundingboxright>
    fn ActualBoundingBoxRight(&self) -> Finite<f64> {
        self.actualBoundingBoxRight
    }

    /// <https://html.spec.whatwg.org/multipage/#dom-textmetrics-fontboundingboxascent>
    fn FontBoundingBoxAscent(&self) -> Finite<f64> {
        self.fontBoundingBoxAscent
    }

    /// <https://html.spec.whatwg.org/multipage/#dom-textmetrics-fontboundingboxdescent>
    fn FontBoundingBoxDescent(&self) -> Finite<f64> {
        self.fontBoundingBoxDescent
    }

    /// <https://html.spec.whatwg.org/multipage/#dom-textmetrics-actualboundingboxascent>
    fn ActualBoundingBoxAscent(&self) -> Finite<f64> {
        self.actualBoundingBoxAscent
    }

    /// <https://html.spec.whatwg.org/multipage/#dom-textmetrics-actualboundingboxdescent>
    fn ActualBoundingBoxDescent(&self) -> Finite<f64> {
        self.actualBoundingBoxDescent
    }

    /// <https://html.spec.whatwg.org/multipage/#dom-textmetrics-emheightascent>
    fn EmHeightAscent(&self) -> Finite<f64> {
        self.emHeightAscent
    }

    /// <https://html.spec.whatwg.org/multipage/#dom-textmetrics-emheightdescent>
    fn EmHeightDescent(&self) -> Finite<f64> {
        self.emHeightDescent
    }

    /// <https://html.spec.whatwg.org/multipage/#dom-textmetrics-hangingbaseline>
    fn HangingBaseline(&self) -> Finite<f64> {
        self.hangingBaseline
    }

    /// <https://html.spec.whatwg.org/multipage/#dom-textmetrics-alphabeticbaseline>
    fn AlphabeticBaseline(&self) -> Finite<f64> {
        self.alphabeticBaseline
    }

    /// <https://html.spec.whatwg.org/multipage/#dom-textmetrics-ideographicbaseline>
    fn IdeographicBaseline(&self) -> Finite<f64> {
        self.ideographicBaseline
    }
}
