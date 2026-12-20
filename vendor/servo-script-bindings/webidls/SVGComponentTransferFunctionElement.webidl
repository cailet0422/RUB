/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// https://drafts.csswg.org/filter-effects-1/#InterfaceSVGFilterElement

[Exposed=Window, Abstract]
interface SVGComponentTransferFunctionElement : SVGElement {
  const unsigned short SVG_FECOMPONENTTRANSFER_TYPE_UNKNOWN = 0;
  const unsigned short SVG_FECOMPONENTTRANSFER_TYPE_IDENTITY = 1;
  const unsigned short SVG_FECOMPONENTTRANSFER_TYPE_TABLE = 2;
  const unsigned short SVG_FECOMPONENTTRANSFER_TYPE_DISCRETE = 3;
  const unsigned short SVG_FECOMPONENTTRANSFER_TYPE_LINEAR = 4;
  const unsigned short SVG_FECOMPONENTTRANSFER_TYPE_GAMMA = 5;

  [SameObject] readonly attribute SVGAnimatedEnumeration type;
  [SameObject] readonly attribute SVGAnimatedNumber slope;
  [SameObject] readonly attribute SVGAnimatedNumber intercept;
  [SameObject] readonly attribute SVGAnimatedNumber amplitude;
  [SameObject] readonly attribute SVGAnimatedNumber exponent;
  [SameObject] readonly attribute SVGAnimatedNumber offset;
};

[Exposed=Window]
interface SVGFEBlendElement : SVGElement {
  const unsigned short SVG_FEBLEND_MODE_UNKNOWN = 0;
  const unsigned short SVG_FEBLEND_MODE_NORMAL = 1;
  const unsigned short SVG_FEBLEND_MODE_MULTIPLY = 2;
  const unsigned short SVG_FEBLEND_MODE_SCREEN = 3;
  const unsigned short SVG_FEBLEND_MODE_DARKEN = 4;
  const unsigned short SVG_FEBLEND_MODE_LIGHTEN = 5;
  const unsigned short SVG_FEBLEND_MODE_OVERLAY = 6;
  const unsigned short SVG_FEBLEND_MODE_COLOR_DODGE = 7;
  const unsigned short SVG_FEBLEND_MODE_COLOR_BURN = 8;
  const unsigned short SVG_FEBLEND_MODE_HARD_LIGHT = 9;
  const unsigned short SVG_FEBLEND_MODE_SOFT_LIGHT = 10;
  const unsigned short SVG_FEBLEND_MODE_DIFFERENCE = 11;
  const unsigned short SVG_FEBLEND_MODE_EXCLUSION = 12;
  const unsigned short SVG_FEBLEND_MODE_HUE = 13;
  const unsigned short SVG_FEBLEND_MODE_SATURATION = 14;
  const unsigned short SVG_FEBLEND_MODE_COLOR = 15;
  const unsigned short SVG_FEBLEND_MODE_LUMINOSITY = 16;

  [SameObject] readonly attribute SVGAnimatedEnumeration mode;
};

[Exposed=Window]
interface SVGFEColorMatrixElement : SVGElement {
  const unsigned short SVG_FECOLORMATRIX_TYPE_UNKNOWN = 0;
  const unsigned short SVG_FECOLORMATRIX_TYPE_MATRIX = 1;
  const unsigned short SVG_FECOLORMATRIX_TYPE_SATURATE = 2;
  const unsigned short SVG_FECOLORMATRIX_TYPE_HUEROTATE = 3;
  const unsigned short SVG_FECOLORMATRIX_TYPE_LUMINANCETOALPHA = 4;

  [SameObject] readonly attribute SVGAnimatedEnumeration type;
};

[Exposed=Window]
interface SVGFECompositeElement : SVGElement {
  const unsigned short SVG_FECOMPOSITE_OPERATOR_UNKNOWN = 0;
  const unsigned short SVG_FECOMPOSITE_OPERATOR_OVER = 1;
  const unsigned short SVG_FECOMPOSITE_OPERATOR_IN = 2;
  const unsigned short SVG_FECOMPOSITE_OPERATOR_OUT = 3;
  const unsigned short SVG_FECOMPOSITE_OPERATOR_ATOP = 4;
  const unsigned short SVG_FECOMPOSITE_OPERATOR_XOR = 5;
  const unsigned short SVG_FECOMPOSITE_OPERATOR_ARITHMETIC = 6;
  // Filter Effects §9.8 also permits lighter. Keep the existing arithmetic value.
  const unsigned short SVG_FECOMPOSITE_OPERATOR_LIGHTER = 7;

  [SameObject] readonly attribute SVGAnimatedEnumeration operator;
  [SameObject] readonly attribute SVGAnimatedNumber k1;
  [SameObject] readonly attribute SVGAnimatedNumber k2;
  [SameObject] readonly attribute SVGAnimatedNumber k3;
  [SameObject] readonly attribute SVGAnimatedNumber k4;
};

[Exposed=Window]
interface SVGFEConvolveMatrixElement : SVGElement {
  const unsigned short SVG_EDGEMODE_UNKNOWN = 0;
  const unsigned short SVG_EDGEMODE_DUPLICATE = 1;
  const unsigned short SVG_EDGEMODE_WRAP = 2;
  const unsigned short SVG_EDGEMODE_NONE = 3;

  [SameObject] readonly attribute SVGAnimatedEnumeration edgeMode;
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
  const unsigned short SVG_CHANNEL_UNKNOWN = 0;
  const unsigned short SVG_CHANNEL_R = 1;
  const unsigned short SVG_CHANNEL_G = 2;
  const unsigned short SVG_CHANNEL_B = 3;
  const unsigned short SVG_CHANNEL_A = 4;

  [SameObject] readonly attribute SVGAnimatedEnumeration xChannelSelector;
  [SameObject] readonly attribute SVGAnimatedEnumeration yChannelSelector;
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
  const unsigned short SVG_MORPHOLOGY_OPERATOR_UNKNOWN = 0;
  const unsigned short SVG_MORPHOLOGY_OPERATOR_ERODE = 1;
  const unsigned short SVG_MORPHOLOGY_OPERATOR_DILATE = 2;

  [SameObject] readonly attribute SVGAnimatedEnumeration operator;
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
  const unsigned short SVG_TURBULENCE_TYPE_UNKNOWN = 0;
  const unsigned short SVG_TURBULENCE_TYPE_FRACTALNOISE = 1;
  const unsigned short SVG_TURBULENCE_TYPE_TURBULENCE = 2;
  const unsigned short SVG_STITCHTYPE_UNKNOWN = 0;
  const unsigned short SVG_STITCHTYPE_STITCH = 1;
  const unsigned short SVG_STITCHTYPE_NOSTITCH = 2;

  [SameObject] readonly attribute SVGAnimatedEnumeration type;
  [SameObject] readonly attribute SVGAnimatedEnumeration stitchTiles;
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


// https://drafts.csswg.org/filter-effects-1/#InterfaceSVGFilterPrimitiveStandardAttributes
interface mixin SVGFilterPrimitiveStandardAttributes {
  [SameObject] readonly attribute SVGAnimatedLength x;
  [SameObject] readonly attribute SVGAnimatedLength y;
  [SameObject] readonly attribute SVGAnimatedLength width;
  [SameObject] readonly attribute SVGAnimatedLength height;
};

SVGFEBlendElement includes SVGFilterPrimitiveStandardAttributes;
SVGFEColorMatrixElement includes SVGFilterPrimitiveStandardAttributes;
SVGFECompositeElement includes SVGFilterPrimitiveStandardAttributes;
SVGFEConvolveMatrixElement includes SVGFilterPrimitiveStandardAttributes;
SVGFEDiffuseLightingElement includes SVGFilterPrimitiveStandardAttributes;
SVGFEDisplacementMapElement includes SVGFilterPrimitiveStandardAttributes;
SVGFEDropShadowElement includes SVGFilterPrimitiveStandardAttributes;
SVGFEGaussianBlurElement includes SVGFilterPrimitiveStandardAttributes;
SVGFEMorphologyElement includes SVGFilterPrimitiveStandardAttributes;
SVGFEOffsetElement includes SVGFilterPrimitiveStandardAttributes;
SVGFESpecularLightingElement includes SVGFilterPrimitiveStandardAttributes;
SVGFETurbulenceElement includes SVGFilterPrimitiveStandardAttributes;
