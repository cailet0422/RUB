/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// https://drafts.csswg.org/css-typed-om-1/#cssvariablereferencevalue
[Exposed=(Window,Worklet)]
interface CSSVariableReferenceValue {
    [Throws] constructor(DOMString variable, optional CSSUnparsedValue? fallback = null);
    [SetterThrows] attribute DOMString variable;
    readonly attribute CSSUnparsedValue? fallback;
};
