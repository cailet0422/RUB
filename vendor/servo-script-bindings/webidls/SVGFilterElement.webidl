/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// https://drafts.csswg.org/filter-effects-1/#InterfaceSVGFilterElement
[Exposed=Window]
interface SVGFilterElement : SVGElement {
  [SameObject] readonly attribute SVGAnimatedEnumeration filterUnits;
  [SameObject] readonly attribute SVGAnimatedEnumeration primitiveUnits;
  [SameObject] readonly attribute SVGAnimatedLength x;
  [SameObject] readonly attribute SVGAnimatedLength y;
  [SameObject] readonly attribute SVGAnimatedLength width;
  [SameObject] readonly attribute SVGAnimatedLength height;
};

SVGFilterElement includes SVGURIReference;
