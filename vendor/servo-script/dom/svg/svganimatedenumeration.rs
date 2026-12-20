/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use dom_struct::dom_struct;
use html5ever::{LocalName, ns};
use js::context::JSContext;
use script_bindings::reflector::{Reflector, reflect_dom_object};

use crate::dom::bindings::codegen::Bindings::ElementBinding::ElementMethods;
use crate::dom::bindings::codegen::Bindings::SVGAnimatedEnumerationBinding::SVGAnimatedEnumerationMethods;
use crate::dom::bindings::codegen::UnionTypes::TrustedHTMLOrTrustedScriptOrTrustedScriptURLOrString as TrustedTypeOrString;
use crate::dom::bindings::error::{Error, ErrorResult};
use crate::dom::bindings::root::{Dom, DomRoot};
use crate::dom::bindings::str::DOMString;
use crate::dom::element::Element;
use crate::dom::node::NodeTraits;

#[derive(Clone, Copy, JSTraceable, MallocSizeOf)]
pub(super) enum Enumeration {
    UserSpaceUnits,
    BoundingBoxUnits,
    SpreadMethod,
    ComponentTransfer,
    BlendMode,
    ColorMatrix,
    Composite,
    EdgeMode,
    Channel,
    Morphology,
    Turbulence,
    Stitch,
    LengthAdjust,
    PathMethod,
    PathSpacing,
}

impl Enumeration {
    /// Index zero is reserved for UNKNOWN. The remaining entries are ordered
    /// according to the unsigned short constants on their SVG interfaces.
    fn keywords(self) -> &'static [&'static str] {
        match self {
            Self::UserSpaceUnits | Self::BoundingBoxUnits => {
                &["userSpaceOnUse", "objectBoundingBox"]
            },
            Self::SpreadMethod => &["pad", "reflect", "repeat"],
            Self::ComponentTransfer => &["identity", "table", "discrete", "linear", "gamma"],
            Self::BlendMode => &[
                "normal",
                "multiply",
                "screen",
                "darken",
                "lighten",
                "overlay",
                "color-dodge",
                "color-burn",
                "hard-light",
                "soft-light",
                "difference",
                "exclusion",
                "hue",
                "saturation",
                "color",
                "luminosity",
            ],
            Self::ColorMatrix => &["matrix", "saturate", "hueRotate", "luminanceToAlpha"],
            Self::Composite => &["over", "in", "out", "atop", "xor", "arithmetic", "lighter"],
            Self::EdgeMode => &["duplicate", "wrap", "none"],
            Self::Channel => &["R", "G", "B", "A"],
            Self::Morphology => &["erode", "dilate"],
            Self::Turbulence => &["fractalNoise", "turbulence"],
            Self::Stitch => &["stitch", "noStitch"],
            Self::LengthAdjust => &["spacing", "spacingAndGlyphs"],
            Self::PathMethod => &["align", "stretch"],
            Self::PathSpacing => &["auto", "exact"],
        }
    }

    fn initial(self) -> u16 {
        match self {
            Self::UserSpaceUnits
            | Self::SpreadMethod
            | Self::ComponentTransfer
            | Self::BlendMode
            | Self::ColorMatrix
            | Self::Composite
            | Self::EdgeMode
            | Self::Morphology
            | Self::LengthAdjust
            | Self::PathMethod => 1,
            Self::BoundingBoxUnits | Self::Turbulence | Self::Stitch | Self::PathSpacing => 2,
            Self::Channel => 4,
        }
    }
}

/// <https://svgwg.org/svg2-draft/types.html#InterfaceSVGAnimatedEnumeration>
#[dom_struct]
pub(crate) struct SVGAnimatedEnumeration {
    reflector_: Reflector,
    owner: Dom<Element>,
    #[no_trace]
    name: LocalName,
    kind: Enumeration,
}

impl SVGAnimatedEnumeration {
    pub(super) fn new(
        cx: &mut JSContext,
        owner: &Element,
        name: &str,
        kind: Enumeration,
    ) -> DomRoot<Self> {
        reflect_dom_object(
            cx,
            Box::new(Self {
                reflector_: Reflector::new(),
                owner: Dom::from_ref(owner),
                name: LocalName::from(name),
                kind,
            }),
            &*owner.owner_window(),
        )
    }
}

impl SVGAnimatedEnumerationMethods<crate::DomTypeHolder> for SVGAnimatedEnumeration {
    fn BaseVal(&self) -> u16 {
        self.owner
            .with_attribute(&ns!(), &self.name, |attr| {
                let value = attr.value();
                self.kind.keywords().iter().position(|key| *key == &**value)
            })
            .flatten()
            .map_or_else(|| self.kind.initial(), |index| index as u16 + 1)
    }

    fn SetBaseVal(&self, cx: &mut JSContext, value: u16) -> ErrorResult {
        let Some(keyword) = value
            .checked_sub(1)
            .and_then(|index| self.kind.keywords().get(usize::from(index)))
        else {
            return Err(Error::Type(c"Invalid SVG enumeration value".to_owned()));
        };
        self.owner.SetAttributeNS(
            cx,
            None,
            DOMString::from(&*self.name),
            TrustedTypeOrString::String(DOMString::from_static(keyword)),
        )
    }

    fn AnimVal(&self) -> u16 {
        self.BaseVal()
    }
}
