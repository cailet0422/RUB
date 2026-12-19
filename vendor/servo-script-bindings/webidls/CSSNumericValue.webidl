/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// https://drafts.css-houdini.org/css-typed-om-1/#cssnumericvalue
enum CSSNumericBaseType { "length", "angle", "time", "frequency", "resolution", "flex", "percent" };
dictionary CSSNumericType {
    long length;
    long angle;
    long time;
    long frequency;
    long resolution;
    long flex;
    long percent;
    CSSNumericBaseType percentHint;
};

typedef (double or CSSNumericValue) CSSNumberish;

[Exposed=(Window,Worklet)]
interface CSSNumericValue : CSSStyleValue {
    [Throws] static CSSNumericValue parse(DOMString cssText);
    [Throws] CSSUnitValue to(DOMString unit);
    [Throws] CSSMathSum toSum(DOMString... units);
    [Throws] CSSNumericValue add(CSSNumberish... values);
    [Throws] CSSNumericValue sub(CSSNumberish... values);
    [Throws] CSSNumericValue mul(CSSNumberish... values);
    [Throws] CSSNumericValue div(CSSNumberish... values);
    [Throws] CSSNumericValue min(CSSNumberish... values);
    [Throws] CSSNumericValue max(CSSNumberish... values);
    boolean equals(CSSNumberish... values);
    CSSNumericType type();
};
