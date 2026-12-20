/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// https://drafts.csswg.org/css-counter-styles/#the-csscounterstylerule-interface
[Exposed=Window]
interface CSSCounterStyleRule : CSSRule {
    attribute DOMString name;
    attribute DOMString system;
    attribute DOMString negative;
    attribute DOMString prefix;
    attribute DOMString suffix;
    attribute DOMString range;
    attribute DOMString pad;
    attribute DOMString fallback;
    attribute DOMString symbols;
    attribute DOMString additiveSymbols;
    attribute DOMString speakAs;
};
