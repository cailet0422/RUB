/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use crate::dom::bindings::codegen::Bindings::DOMPointBinding::DOMPointInit;
use crate::dom::bindings::codegen::Bindings::DocumentBinding::DocumentMethods;
use crate::dom::bindings::codegen::Bindings::SVGTextContentElementBinding::SVGTextContentElementMethods;
use crate::dom::bindings::codegen::Bindings::SelectionBinding::SelectionMethods;
use crate::dom::bindings::error::{Error, ErrorResult, Fallible};
use crate::dom::bindings::num::Finite;
use crate::dom::bindings::reflector::DomGlobal;
use crate::dom::bindings::root::{DomRoot, MutNullableDom};
use crate::dom::dompoint::DOMPoint;
use crate::dom::domrect::DOMRect;
use crate::dom::element::Element;
use crate::dom::iterators::ShadowIncluding;
use crate::dom::node::{Node, NodeTraits};
use crate::dom::selection_range::RootedSelectionBoundary;
use crate::dom::svg::svganimatedenumeration::{Enumeration, SVGAnimatedEnumeration};
use crate::dom::svg::text_metrics::Metrics;
use crate::dom::text::Text;
use crate::dom::window::LayoutValue;
use dom_struct::dom_struct;
use html5ever::{LocalName, Prefix};
use js::context::JSContext;
use script_bindings::cell::DomRefCell;
use std::rc::Rc;
use stylo_dom::ElementState;

use crate::dom::bindings::inheritance::Castable;
use crate::dom::document::Document;
use crate::dom::node::virtualmethods::VirtualMethods;
use crate::dom::svg::svggraphicselement::SVGGraphicsElement;

#[derive(MallocSizeOf)]
struct CachedMetrics {
    version: LayoutValue<u64>,
    #[conditional_malloc_size_of]
    data: Rc<Metrics>,
}

#[dom_struct]
pub(crate) struct SVGTextContentElement {
    svggraphicselement: SVGGraphicsElement,
    length_adjust: MutNullableDom<SVGAnimatedEnumeration>,
    #[no_trace]
    metrics: DomRefCell<Option<Box<CachedMetrics>>>,
}

impl SVGTextContentElement {
    pub(crate) fn new_inherited(
        tag_name: LocalName,
        prefix: Option<Prefix>,
        document: &Document,
    ) -> SVGTextContentElement {
        SVGTextContentElement::new_inherited_with_state(
            ElementState::empty(),
            tag_name,
            prefix,
            document,
        )
    }

    pub(crate) fn new_inherited_with_state(
        state: ElementState,
        tag_name: LocalName,
        prefix: Option<Prefix>,
        document: &Document,
    ) -> SVGTextContentElement {
        SVGTextContentElement {
            metrics: Default::default(),
            length_adjust: Default::default(),
            svggraphicselement: SVGGraphicsElement::new_inherited_with_state(
                state, tag_name, prefix, document,
            ),
        }
    }
}

impl SVGTextContentElement {
    /// Map a hit in the replaced image back to a current DOM text boundary.
    /// Only compare opaque identities against nodes in the live tree. The
    /// metrics cache retains neither DOM references nor dereferenceable IDs.
    pub(crate) fn caret_in_text(
        &self,
        cx: &mut JSContext,
        x: f64,
        y: f64,
    ) -> Option<RootedSelectionBoundary> {
        let matrix = self
            .upcast::<SVGGraphicsElement>()
            .rendered_screen_transform(cx)?;
        let local = matrix.inverse() * kurbo::Point::new(x, y);
        let metrics = self.metrics_after_layout(cx.no_gc());
        let cell = metrics
            .cells
            .iter()
            .rev()
            .find(|cell| cell.bounds.contains(local))?;
        let boundary = if cell.start.distance_squared(local) <= cell.end.distance_squared(local) {
            cell.source_start
        } else {
            cell.source_end
        };
        let node = self
            .upcast::<Node>()
            .traverse_preorder(ShadowIncluding::No)
            .take(super::text_metrics::MAX_NODES + 1)
            .find(|candidate| candidate.is::<Text>() && candidate.to_opaque() == boundary.0)?;
        Some(RootedSelectionBoundary::new_with_utf16_offset(
            node, boundary.1,
        ))
    }

    fn text_metrics(&self, cx: &mut JSContext) -> Rc<Metrics> {
        let node = self.upcast::<Node>();
        if !node.is_connected() {
            return Rc::default();
        }
        node.owner_window()
            .layout_reflow(cx, layout_api::QueryMsg::StyleQuery);
        self.metrics_after_layout(cx.no_gc())
    }

    pub(super) fn metrics_after_layout(&self, no_gc: &js::context::NoGC) -> Rc<Metrics> {
        let node = self.upcast::<Node>();
        let version = node.inclusive_descendants_version();
        if let Some(cache) = self.metrics.borrow().as_ref()
            && cache.version.get() == Ok(version)
        {
            return cache.data.clone();
        }
        let metrics = Rc::new(Metrics::new(self.upcast::<Element>(), no_gc));
        // Keep tiny labels hot without retaining large path or paragraph data.
        let cached = (metrics.count <= 512).then(|| {
            Box::new(CachedMetrics {
                version: node.owner_window().cache_layout_value(version),
                data: metrics.clone(),
            })
        });
        *self.metrics.borrow_mut() = cached;
        metrics
    }
}

impl SVGTextContentElementMethods<crate::DomTypeHolder> for SVGTextContentElement {
    fn SelectSubString(&self, cx: &mut JSContext, start: u32, count: u32) -> ErrorResult {
        let metrics = self.text_metrics(cx);
        let first = metrics.cell(start)?.source_start;
        let last = if count == 0 {
            first
        } else {
            let end = start.saturating_add(count).min(metrics.count as u32);
            metrics.cell(end - 1)?.source_end
        };
        let node = self.upcast::<Node>();
        let resolve = |id| {
            node.traverse_preorder(ShadowIncluding::No)
                .take(super::text_metrics::MAX_NODES + 1)
                .find(|candidate| candidate.is::<Text>() && candidate.to_opaque() == id)
                .ok_or(Error::InvalidState(None))
        };
        let from = resolve(first.0)?;
        let to = resolve(last.0)?;
        if let Some(selection) = node.owner_doc().GetSelection(cx) {
            selection.SetBaseAndExtent(cx, &from, first.1, &to, last.1)?;
        }
        Ok(())
    }

    fn LengthAdjust(&self, cx: &mut JSContext) -> DomRoot<SVGAnimatedEnumeration> {
        self.length_adjust.or_init(|| {
            SVGAnimatedEnumeration::new(
                cx,
                self.upcast(),
                "lengthAdjust",
                Enumeration::LengthAdjust,
            )
        })
    }

    fn GetNumberOfChars(&self, cx: &mut JSContext) -> i32 {
        self.text_metrics(cx).count as i32
    }

    fn GetComputedTextLength(&self, cx: &mut JSContext) -> Finite<f32> {
        let metrics = self.text_metrics(cx);
        metrics.length(0..metrics.count)
    }

    fn GetSubStringLength(
        &self,
        cx: &mut JSContext,
        start: u32,
        count: u32,
    ) -> Fallible<Finite<f32>> {
        let metrics = self.text_metrics(cx);
        let start = start as usize;
        if start >= metrics.count {
            return Err(Error::IndexSize(None));
        }
        Ok(metrics.length(start..start.saturating_add(count as usize)))
    }
    fn GetStartPositionOfChar(
        &self,
        cx: &mut JSContext,
        index: u32,
    ) -> Fallible<DomRoot<DOMPoint>> {
        let p = self.text_metrics(cx).cell(index)?.start;
        Ok(DOMPoint::new(cx, &self.global(), p.x, p.y, 0., 1.))
    }
    fn GetEndPositionOfChar(&self, cx: &mut JSContext, index: u32) -> Fallible<DomRoot<DOMPoint>> {
        let p = self.text_metrics(cx).cell(index)?.end;
        Ok(DOMPoint::new(cx, &self.global(), p.x, p.y, 0., 1.))
    }
    fn GetExtentOfChar(&self, cx: &mut JSContext, index: u32) -> Fallible<DomRoot<DOMRect>> {
        let r = self.text_metrics(cx).cell(index)?.bounds;
        Ok(DOMRect::new(
            cx,
            &self.global(),
            r.x0,
            r.y0,
            r.width(),
            r.height(),
        ))
    }
    fn GetRotationOfChar(&self, cx: &mut JSContext, index: u32) -> Fallible<Finite<f32>> {
        let angle = self.text_metrics(cx).cell(index)?.angle;
        Ok(Finite::new(angle as f32).unwrap_or_default())
    }
    fn GetCharNumAtPosition(&self, cx: &mut JSContext, point: &DOMPointInit) -> i32 {
        let p = kurbo::Point::new(point.x, point.y);
        self.text_metrics(cx)
            .cells
            .iter()
            .rev()
            .find(|cell| cell.bounds.contains(p))
            .map_or(-1, |cell| cell.units.start as i32)
    }
}

impl VirtualMethods for SVGTextContentElement {
    fn super_type(&self) -> Option<&dyn VirtualMethods> {
        Some(self.upcast::<SVGGraphicsElement>() as &dyn VirtualMethods)
    }
}
