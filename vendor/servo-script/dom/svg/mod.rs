/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

mod bounds;
mod coordinates;
mod font_demand;
mod geometry;
mod hit_test;
pub(crate) mod paint_style;
mod targets;
mod text_metrics;
mod text_path;
mod text_ranges;
pub(crate) use self::targets::SVGHitCache;
pub(crate) mod svglength;
pub(crate) mod svganimatedlength {
    pub(crate) use super::svglength::SVGAnimatedLength;
}
pub(crate) use self::svglength::{SVGAnimatedLength, SVGLength};
pub(crate) mod svgaelement;
pub(crate) mod svganimatedenumeration;
pub(crate) mod svganimatednumber;
pub(crate) mod svganimatedstring;
mod svgfilters;
pub(crate) use self::svgfilters::*;
pub(crate) mod svgcircleelement;
pub(crate) mod svgclippathelement;
pub(crate) mod svgdefselement;
pub(crate) mod svgelement;
pub(crate) mod svgellipseelement;
pub(crate) mod svgfilterelement;
pub(crate) mod svggelement;
pub(crate) mod svggeometryelement;
pub(crate) mod svggradientelement;
pub(crate) mod svggraphicselement;
pub(crate) mod svgimageelement;
pub(crate) mod svglineargradientelement;
pub(crate) mod svglineelement;
pub(crate) mod svgmaskelement;
pub(crate) mod svgpathelement;
pub(crate) mod svgpatternelement;
pub(crate) mod svgpolygonelement;
pub(crate) mod svgpolylineelement;
pub(crate) mod svgradialgradientelement;
pub(crate) mod svgrectelement;
pub(crate) mod svgstopelement;
pub(crate) mod svgstyleelement;
pub(crate) mod svgsvgelement;
pub(crate) mod svgsymbolelement;
pub(crate) mod svgtextcontentelement;
pub(crate) mod svgtextelement;
pub(crate) mod svgtextpathelement;
pub(crate) mod svgtextpositioningelement;
pub(crate) mod svgtspanelement;
pub(crate) mod svgunittypes;
pub(crate) mod svguseelement;
