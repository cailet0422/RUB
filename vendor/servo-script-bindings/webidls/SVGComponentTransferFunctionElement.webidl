/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// https://drafts.fxtf.org/filter-effects/#InterfaceSVGFilterElement

[Exposed=Window, Abstract]
interface SVGComponentTransferFunctionElement : SVGElement {
  [SameObject] readonly attribute SVGAnimatedNumber slope;
  [SameObject] readonly attribute SVGAnimatedNumber intercept;
  [SameObject] readonly attribute SVGAnimatedNumber amplitude;
  [SameObject] readonly attribute SVGAnimatedNumber exponent;
  [SameObject] readonly attribute SVGAnimatedNumber offset;
};

[Exposed=Window]
interface SVGFECompositeElement : SVGElement {
  [SameObject] readonly attribute SVGAnimatedNumber k1;
  [SameObject] readonly attribute SVGAnimatedNumber k2;
  [SameObject] readonly attribute SVGAnimatedNumber k3;
  [SameObject] readonly attribute SVGAnimatedNumber k4;
};

[Exposed=Window]
interface SVGFEConvolveMatrixElement : SVGElement {
  [SameObject] readonly attribute SVGAnimatedNumber divisor;
  [SameObject] readonly attribute SVGAnimatedNumber bias;
  [SameObject] readonly attribute SVGAnimatedNumber kernelUnitLengthX;
  [SameObject] readonly attribute SVGAnimatedNumber kernelUnitLengthY;
};

[Exposed=Window]
interface SVGFEDiffuseLightingElement : SVGElement {
  [SameObject] readonly attribute SVGAnimatedNumber surfaceScale;
  [SameObject] readonly attribute SVGAnimatedNumber diffuseConstant;
  [SameObject] readonly attribute SVGAnimatedNumber kernelUnitLengthX;
  [SameObject] readonly attribute SVGAnimatedNumber kernelUnitLengthY;
};

[Exposed=Window]
interface SVGFEDisplacementMapElement : SVGElement {
  [SameObject] readonly attribute SVGAnimatedNumber scale;
};

[Exposed=Window]
interface SVGFEDistantLightElement : SVGElement {
  [SameObject] readonly attribute SVGAnimatedNumber azimuth;
  [SameObject] readonly attribute SVGAnimatedNumber elevation;
};

[Exposed=Window]
interface SVGFEDropShadowElement : SVGElement {
  [SameObject] readonly attribute SVGAnimatedNumber dx;
  [SameObject] readonly attribute SVGAnimatedNumber dy;
  [SameObject] readonly attribute SVGAnimatedNumber stdDeviationX;
  [SameObject] readonly attribute SVGAnimatedNumber stdDeviationY;
  [Throws] undefined setStdDeviation(float stdDeviationX, float stdDeviationY);
};

[Exposed=Window]
interface SVGFEGaussianBlurElement : SVGElement {
  [SameObject] readonly attribute SVGAnimatedNumber stdDeviationX;
  [SameObject] readonly attribute SVGAnimatedNumber stdDeviationY;
  [Throws] undefined setStdDeviation(float stdDeviationX, float stdDeviationY);
};

[Exposed=Window]
interface SVGFEMorphologyElement : SVGElement {
  [SameObject] readonly attribute SVGAnimatedNumber radiusX;
  [SameObject] readonly attribute SVGAnimatedNumber radiusY;
};

[Exposed=Window]
interface SVGFEOffsetElement : SVGElement {
  [SameObject] readonly attribute SVGAnimatedNumber dx;
  [SameObject] readonly attribute SVGAnimatedNumber dy;
};

[Exposed=Window]
interface SVGFEPointLightElement : SVGElement {
  [SameObject] readonly attribute SVGAnimatedNumber x;
  [SameObject] readonly attribute SVGAnimatedNumber y;
  [SameObject] readonly attribute SVGAnimatedNumber z;
};

[Exposed=Window]
interface SVGFESpecularLightingElement : SVGElement {
  [SameObject] readonly attribute SVGAnimatedNumber surfaceScale;
  [SameObject] readonly attribute SVGAnimatedNumber specularConstant;
  [SameObject] readonly attribute SVGAnimatedNumber specularExponent;
  [SameObject] readonly attribute SVGAnimatedNumber kernelUnitLengthX;
  [SameObject] readonly attribute SVGAnimatedNumber kernelUnitLengthY;
};

[Exposed=Window]
interface SVGFESpotLightElement : SVGElement {
  [SameObject] readonly attribute SVGAnimatedNumber x;
  [SameObject] readonly attribute SVGAnimatedNumber y;
  [SameObject] readonly attribute SVGAnimatedNumber z;
  [SameObject] readonly attribute SVGAnimatedNumber pointsAtX;
  [SameObject] readonly attribute SVGAnimatedNumber pointsAtY;
  [SameObject] readonly attribute SVGAnimatedNumber pointsAtZ;
  [SameObject] readonly attribute SVGAnimatedNumber specularExponent;
  [SameObject] readonly attribute SVGAnimatedNumber limitingConeAngle;
};

[Exposed=Window]
interface SVGFETurbulenceElement : SVGElement {
  [SameObject] readonly attribute SVGAnimatedNumber baseFrequencyX;
  [SameObject] readonly attribute SVGAnimatedNumber baseFrequencyY;
  [SameObject] readonly attribute SVGAnimatedNumber seed;
};

[Exposed=Window]
interface SVGFEFuncAElement : SVGComponentTransferFunctionElement {
};

[Exposed=Window]
interface SVGFEFuncRElement : SVGComponentTransferFunctionElement {
};

[Exposed=Window]
interface SVGFEFuncGElement : SVGComponentTransferFunctionElement {
};

[Exposed=Window]
interface SVGFEFuncBElement : SVGComponentTransferFunctionElement {
};
