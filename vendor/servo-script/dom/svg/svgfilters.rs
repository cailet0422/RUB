/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Numeric filter primitives have the same node lifecycle as SVGElement.
// A property wrapper is allocated on first access, and reads the live
// content attribute on every subsequent access.
use std::rc::Rc;

use dom_struct::dom_struct;
use html5ever::{LocalName, Prefix};
use js::context::JSContext;
use js::rust::HandleObject;
use stylo_dom::ElementState;

use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::root::{DomRoot, MutNullableDom};
use crate::dom::document::Document;
use crate::dom::node::Node;
use crate::dom::svg::svganimatednumber::{NumberPart, SVGAnimatedNumber};
use crate::dom::svg::svgelement::SVGElement;

macro_rules! constructor {
    (abstract, $element:ident) => {};
    (concrete, $element:ident) => {
        pub(crate) fn new(
            cx: &mut JSContext,
            local_name: LocalName,
            prefix: Option<Prefix>,
            document: &Document,
            proto: Option<HandleObject>,
        ) -> DomRoot<Self> {
            Node::reflect_weak_referenceable_node_with_proto(
                cx,
                Rc::new(Self::new_inherited(local_name, prefix, document)),
                document,
                proto,
            )
        }
    };
}

macro_rules! filter_element {
    ($kind:ident, $module:ident, $element:ident, $methods:ident,
     $($getter:ident => $slot:ident: $name:literal, $part:ident, $initial:literal;)*
     $(@$setter:ident)?) => {
        pub(crate) mod $module {
            use super::*;

            #[dom_struct]
            pub(crate) struct $element {
                svgelement: SVGElement,
                $($slot: MutNullableDom<SVGAnimatedNumber>,)*
            }

            impl $element {
                pub(super) fn new_inherited(
                    local_name: LocalName,
                    prefix: Option<Prefix>,
                    document: &Document,
                ) -> Self {
                    Self {
                        svgelement: SVGElement::new_inherited_with_state(
                            ElementState::empty(), local_name, prefix, document,
                        ),
                        $($slot: Default::default(),)*
                    }
                }

                constructor!($kind, $element);
            }

            impl crate::dom::bindings::codegen::Bindings::SVGComponentTransferFunctionElementBinding::$methods<crate::DomTypeHolder>
                for $element
            {
                $(
                    fn $getter(&self, cx: &mut JSContext) -> DomRoot<SVGAnimatedNumber> {
                        self.$slot.or_init(|| {
                            SVGAnimatedNumber::new(
                                cx, self.upcast(), LocalName::from($name), NumberPart::$part, $initial,
                            )
                        })
                    }
                )*
                $(
                    fn $setter(
                        &self,
                        cx: &mut JSContext,
                        x: crate::dom::bindings::num::Finite<f32>,
                        y: crate::dom::bindings::num::Finite<f32>,
                    ) -> crate::dom::bindings::error::ErrorResult {
                        SVGAnimatedNumber::set_std_deviation(cx, self.upcast(), x, y)
                    }
                )?
            }
        }
    };
}

// feFuncA, feFuncR, feFuncG and feFuncB share their animated properties
// through the SVGComponentTransferFunctionElement WebIDL prototype.
macro_rules! transfer_function {
    ($module:ident, $element:ident) => {
        pub(crate) mod $module {
            use super::svgcomponenttransferfunctionelement::SVGComponentTransferFunctionElement;
            use super::*;

            #[dom_struct]
            pub(crate) struct $element {
                function: SVGComponentTransferFunctionElement,
            }

            impl $element {
                fn new_inherited(
                    local_name: LocalName,
                    prefix: Option<Prefix>,
                    document: &Document,
                ) -> Self {
                    Self {
                        function: SVGComponentTransferFunctionElement::new_inherited(
                            local_name, prefix, document,
                        ),
                    }
                }
                constructor!(concrete, $element);
            }
        }
    };
}

filter_element!(abstract, svgcomponenttransferfunctionelement, SVGComponentTransferFunctionElement, SVGComponentTransferFunctionElementMethods,
    Slope => slope: "slope", Single, 1.0;
    Intercept => intercept: "intercept", Single, 0.0;
    Amplitude => amplitude: "amplitude", Single, 1.0;
    Exponent => exponent: "exponent", Single, 1.0;
    Offset => offset: "offset", Single, 0.0;
);

filter_element!(concrete, svgfecompositeelement, SVGFECompositeElement, SVGFECompositeElementMethods,
    K1 => k1: "k1", Single, 0.0;
    K2 => k2: "k2", Single, 0.0;
    K3 => k3: "k3", Single, 0.0;
    K4 => k4: "k4", Single, 0.0;
);

filter_element!(concrete, svgfeconvolvematrixelement, SVGFEConvolveMatrixElement, SVGFEConvolveMatrixElementMethods,
    Divisor => divisor: "divisor", Single, 1.0;
    Bias => bias: "bias", Single, 0.0;
    KernelUnitLengthX => kernel_unit_length_x: "kernelUnitLength", First, 0.0;
    KernelUnitLengthY => kernel_unit_length_y: "kernelUnitLength", Second, 0.0;
);

filter_element!(concrete, svgfediffuselightingelement, SVGFEDiffuseLightingElement, SVGFEDiffuseLightingElementMethods,
    SurfaceScale => surface_scale: "surfaceScale", Single, 1.0;
    DiffuseConstant => diffuse_constant: "diffuseConstant", Single, 1.0;
    KernelUnitLengthX => kernel_unit_length_x: "kernelUnitLength", First, 0.0;
    KernelUnitLengthY => kernel_unit_length_y: "kernelUnitLength", Second, 0.0;
);

filter_element!(concrete, svgfedisplacementmapelement, SVGFEDisplacementMapElement, SVGFEDisplacementMapElementMethods,
    Scale => scale: "scale", Single, 0.0;
);

filter_element!(concrete, svgfedistantlightelement, SVGFEDistantLightElement, SVGFEDistantLightElementMethods,
    Azimuth => azimuth: "azimuth", Single, 0.0;
    Elevation => elevation: "elevation", Single, 0.0;
);

filter_element!(concrete, svgfedropshadowelement, SVGFEDropShadowElement, SVGFEDropShadowElementMethods,
    Dx => dx: "dx", Single, 2.0;
    Dy => dy: "dy", Single, 2.0;
    StdDeviationX => std_deviation_x: "stdDeviation", First, 2.0;
    StdDeviationY => std_deviation_y: "stdDeviation", Second, 2.0;
    @SetStdDeviation
);

filter_element!(concrete, svgfegaussianblurelement, SVGFEGaussianBlurElement, SVGFEGaussianBlurElementMethods,
    StdDeviationX => std_deviation_x: "stdDeviation", First, 0.0;
    StdDeviationY => std_deviation_y: "stdDeviation", Second, 0.0;
    @SetStdDeviation
);

filter_element!(concrete, svgfemorphologyelement, SVGFEMorphologyElement, SVGFEMorphologyElementMethods,
    RadiusX => radius_x: "radius", First, 0.0;
    RadiusY => radius_y: "radius", Second, 0.0;
);

filter_element!(concrete, svgfeoffsetelement, SVGFEOffsetElement, SVGFEOffsetElementMethods,
    Dx => dx: "dx", Single, 0.0;
    Dy => dy: "dy", Single, 0.0;
);

filter_element!(concrete, svgfepointlightelement, SVGFEPointLightElement, SVGFEPointLightElementMethods,
    X => x: "x", Single, 0.0;
    Y => y: "y", Single, 0.0;
    Z => z: "z", Single, 0.0;
);

filter_element!(concrete, svgfespecularlightingelement, SVGFESpecularLightingElement, SVGFESpecularLightingElementMethods,
    SurfaceScale => surface_scale: "surfaceScale", Single, 1.0;
    SpecularConstant => specular_constant: "specularConstant", Single, 1.0;
    SpecularExponent => specular_exponent: "specularExponent", Single, 1.0;
    KernelUnitLengthX => kernel_unit_length_x: "kernelUnitLength", First, 0.0;
    KernelUnitLengthY => kernel_unit_length_y: "kernelUnitLength", Second, 0.0;
);

filter_element!(concrete, svgfespotlightelement, SVGFESpotLightElement, SVGFESpotLightElementMethods,
    X => x: "x", Single, 0.0;
    Y => y: "y", Single, 0.0;
    Z => z: "z", Single, 0.0;
    PointsAtX => points_at_x: "pointsAtX", Single, 0.0;
    PointsAtY => points_at_y: "pointsAtY", Single, 0.0;
    PointsAtZ => points_at_z: "pointsAtZ", Single, 0.0;
    SpecularExponent => specular_exponent: "specularExponent", Single, 1.0;
    LimitingConeAngle => limiting_cone_angle: "limitingConeAngle", Single, 0.0;
);

filter_element!(concrete, svgfeturbulenceelement, SVGFETurbulenceElement, SVGFETurbulenceElementMethods,
    BaseFrequencyX => base_frequency_x: "baseFrequency", First, 0.0;
    BaseFrequencyY => base_frequency_y: "baseFrequency", Second, 0.0;
    Seed => seed: "seed", Single, 0.0;
);
transfer_function!(svgfefuncaelement, SVGFEFuncAElement);
transfer_function!(svgfefuncrelement, SVGFEFuncRElement);
transfer_function!(svgfefuncgelement, SVGFEFuncGElement);
transfer_function!(svgfefuncbelement, SVGFEFuncBElement);
