/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! CSS Anchor Positioning for a shared absolute or fixed containing block.
//! Keep the ordinary layout path independent of any anchor registry. In a
//! block with anchor references, use already-laid-out border boxes in the
//! coordinate system of the parent content box. No global node addresses or
//! inter-frame geometry are retained.

use script::layout_dom::ServoDangerousStyleElement;
use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use style::dom::{OpaqueNode, TElement, TNode, TShadowRoot};

use app_units::Au;
use servo_arc::Arc;
use style::logical_geometry::LogicalAxis;
use style::logical_geometry::{PhysicalSide as Side, WritingMode};
use style::properties::ComputedValues;
use style::values::DashedIdent;
use style::values::computed::calc::ComputedLeaf;
use style::values::computed::length_percentage::CalcNode;
use style::values::computed::position::AnchorSide;
use style::values::computed::{Inset, LengthPercentage, Margin, MaxSize, Size};
use style::values::generics::NonNegative;
use style::values::generics::length::AnchorSizeKeyword as Dimension;
use style::values::generics::position::{AnchorSideKeyword as Edge, GenericAnchorSide};
use style::values::specified::align::AlignFlags;
use style::values::specified::position::{PositionAnchorKeyword, PositionAreaTrack};

use crate::fragment_tree::Fragment;
use crate::geom::{PhysicalRect, PhysicalSides};
use style::values::specified::position::{PositionTryOrder, PositionVisibility};

/// Only a document that actually uses anchor positioning pays for an index.
/// References are valid only for this layout. In particular, an old opaque
/// address is never used to construct a DOM reference.
pub(crate) struct AnchorIndex<'dom> {
    root: ServoDangerousStyleElement<'dom>,
    elements: OnceLock<HashMap<OpaqueNode, ServoDangerousStyleElement<'dom>>>,
}

impl<'dom> AnchorIndex<'dom> {
    pub fn new(root: ServoDangerousStyleElement<'dom>) -> Self {
        Self {
            root,
            elements: OnceLock::new(),
        }
    }
}

// Borrow the index for exactly as long as the lookup. Keeping the full
// lifetime of the cached nodes private preserves LayoutContext covariance.
pub(crate) trait Lookup: Sync {
    fn get(&self, key: OpaqueNode) -> Option<ServoDangerousStyleElement<'_>>;
}

impl Lookup for AnchorIndex<'_> {
    fn get(&self, key: OpaqueNode) -> Option<ServoDangerousStyleElement<'_>> {
        let elements = self.elements.get_or_init(|| {
            let mut elements = HashMap::new();
            let mut stack = vec![self.root];
            while let Some(element) = stack.pop() {
                let Some(data) = element.borrow_data() else {
                    continue;
                };
                let Some(style) = data.styles.primary.as_ref() else {
                    continue;
                };
                if style.get_box().get_display().is_none() {
                    continue;
                }
                if defines_anchor(style) || style.get_box().position.is_absolutely_positioned() {
                    elements.insert(element.as_node().opaque(), element);
                }
                stack.extend(
                    element
                        .traversal_children()
                        .filter_map(|child| child.as_element()),
                );
            }
            elements
        });
        elements.get(&key).copied()
    }
}

pub(crate) struct AnchorTree<'dom> {
    lookup: &'dom dyn Lookup,
    remaining_tries: AtomicUsize,
}

impl<'dom> AnchorTree<'dom> {
    pub fn new(lookup: &'dom dyn Lookup) -> Self {
        Self {
            lookup,
            remaining_tries: AtomicUsize::new(256),
        }
    }

    pub fn element(&self, key: Option<OpaqueNode>) -> Option<ServoDangerousStyleElement<'_>> {
        self.lookup.get(key?)
    }

    fn scope(&self, key: Option<OpaqueNode>, name: &DashedIdent) -> Option<OpaqueNode> {
        let element = self.element(key)?;
        let shadow = element
            .containing_shadow()
            .map(|shadow| shadow.as_node().opaque());
        let mut next = Some(element);
        while let Some(ancestor) = next {
            if ancestor.containing_shadow().map(|s| s.as_node().opaque()) != shadow {
                break;
            }
            if let Some(data) = ancestor.borrow_data()
                && let Some(style) = data.styles.primary.as_ref()
                && style.get_box().get_anchor_scope().value.includes(name)
            {
                return Some(ancestor.as_node().opaque());
            }
            next = ancestor.traversal_parent();
        }
        shadow
    }

    /// Bound all retries across the whole layout so that nested fallback
    /// lists cannot multiply without limit.
    pub fn reserve_try(&self) -> bool {
        self.remaining_tries
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
            .is_ok()
    }
}

/// The inset-modified containing block determines both how much room a
/// fallback offers and whether its margin rectangle fits. Use physical
/// dimensions after resolving anchor() and position-area, before any
/// default overflow alignment shifts a box inside the original boundary.
pub(crate) fn available(style: &ComputedValues, rect: PhysicalRect<Au>) -> PhysicalRect<Au> {
    let px = |value: &Inset, basis: Au| match value {
        Inset::LengthPercentage(lp) => lp.to_used_value(basis),
        _ => Au(0),
    };
    let p = style.get_position();
    let insets = PhysicalSides::<Au>::new(
        px(&p.top, rect.size.height),
        px(&p.right, rect.size.width),
        px(&p.bottom, rect.size.height),
        px(&p.left, rect.size.width),
    );
    // Author insets may invert either interval (a common way to force
    // a fallback). Clamp before constructing a geometric inner rectangle.
    let mut available = rect;
    available.origin.x += insets.left;
    available.origin.y += insets.top;
    available.size.width = (rect.size.width - insets.left - insets.right).max(Au(0));
    available.size.height = (rect.size.height - insets.top - insets.bottom).max(Au(0));
    available
}

pub(crate) fn order_by_width(order: PositionTryOrder, mode: WritingMode) -> Option<bool> {
    match order {
        PositionTryOrder::Normal => None,
        PositionTryOrder::MostWidth => Some(true),
        PositionTryOrder::MostHeight => Some(false),
        PositionTryOrder::MostBlockSize => Some(mode.is_vertical()),
        PositionTryOrder::MostInlineSize => Some(mode.is_horizontal()),
    }
}

/// One table per containing block, populated lazily before the first reference.
pub(crate) struct Anchors<'a, 'dom> {
    tree: &'a AnchorTree<'dom>,
    names: HashMap<(DashedIdent, Option<OpaqueNode>), PhysicalRect<Au>>,
}

pub(crate) fn needs_anchor(style: &ComputedValues) -> bool {
    let p = style.get_position();
    let m = style.get_margin();
    style
        .get_position_visibility()
        .intersects(PositionVisibility::NO_OVERFLOW | PositionVisibility::ANCHOR_VALID)
        || !style.get_position_try_fallbacks().value.is_none()
        || !p.get_position_area().is_none()
        || matches!(
            p.get_position_anchor().value,
            PositionAnchorKeyword::Ident(_)
        )
        || [&p.left, &p.right, &p.top, &p.bottom]
            .into_iter()
            .any(|v| !matches!(v, Inset::LengthPercentage(_) | Inset::Auto))
        || [&p.width, &p.height, &p.min_width, &p.min_height]
            .into_iter()
            .any(|v| {
                matches!(
                    v,
                    Size::AnchorSizeFunction(_) | Size::AnchorContainingCalcFunction(_)
                )
            })
        || [&p.max_width, &p.max_height].into_iter().any(|v| {
            matches!(
                v,
                MaxSize::AnchorSizeFunction(_) | MaxSize::AnchorContainingCalcFunction(_)
            )
        })
        || [
            &m.margin_left,
            &m.margin_right,
            &m.margin_top,
            &m.margin_bottom,
        ]
        .into_iter()
        .any(|v| {
            matches!(
                v,
                Margin::AnchorSizeFunction(_) | Margin::AnchorContainingCalcFunction(_)
            )
        })
}

pub(crate) fn defines_anchor(style: &ComputedValues) -> bool {
    !style.get_box().get_anchor_name().value.0.is_empty()
}

impl<'a, 'dom> Anchors<'a, 'dom> {
    pub(crate) fn new(tree: &'a AnchorTree<'dom>) -> Self {
        Self {
            tree,
            names: HashMap::new(),
        }
    }

    fn named(&self, name: &DashedIdent, target: Option<OpaqueNode>) -> Option<PhysicalRect<Au>> {
        self.names
            .get(&(name.clone(), self.tree.scope(target, name)))
            .copied()
    }

    pub(crate) fn collect(&mut self, fragment: &Fragment) {
        // A layout root's inner fragment is itself visited by find(). Do not
        // chase hoisted placeholders, which can also point to a pending box.
        fragment.find::<()>(&PhysicalRect::zero(), 0, &mut |fragment, _, parent| {
            if let Fragment::Box(b) | Fragment::Float(b) = fragment {
                let style = b.style();
                for name in style.get_box().get_anchor_name().value.0.iter() {
                    if self.names.len() >= 65536 {
                        break;
                    }
                    let rect = b.border_rect().translate(parent.origin.to_vector());
                    let scope = self.tree.scope(b.base.tag.map(|tag| tag.node), name);
                    self.names.insert((name.clone(), scope), rect);
                }
            }
            None
        });
    }

    pub(crate) fn default_box(
        &self,
        style: &ComputedValues,
        target: Option<OpaqueNode>,
    ) -> Option<PhysicalRect<Au>> {
        match &style.get_position().get_position_anchor().value {
            PositionAnchorKeyword::Ident(id) => self.named(id, target),
            _ => None,
        }
    }

    /// Modify the available rectangle for position-area before solving sizes.
    pub(crate) fn area(
        &self,
        style: &ComputedValues,
        target: Option<OpaqueNode>,
        cb_mode: WritingMode,
        rect: PhysicalRect<Au>,
    ) -> PhysicalRect<Au> {
        let area = *style.get_position().get_position_area();
        if area.is_none() {
            return rect;
        }
        let Some(anchor) = self.default_box(style, target) else {
            return rect;
        };
        let area = area.to_physical(cb_mode, style.writing_mode);
        let axis = |track: Option<PositionAreaTrack>, start: Au, end: Au, a: Au, b: Au| {
            use PositionAreaTrack::*;
            let (low, high) = match track {
                Some(Start) => (start, a),
                Some(End) => (b, end),
                Some(Center) => (a, b),
                Some(SpanStart) => (start, b),
                Some(SpanEnd) => (a, end),
                _ => (start, end),
            };
            (low, (high - low).max(Au(0)))
        };
        let mut result = rect;
        (result.origin.x, result.size.width) = axis(
            area.first.track(),
            rect.min_x(),
            rect.max_x(),
            anchor.min_x(),
            anchor.max_x(),
        );
        (result.origin.y, result.size.height) = axis(
            area.second.track(),
            rect.min_y(),
            rect.max_y(),
            anchor.min_y(),
            anchor.max_y(),
        );
        result
    }

    /// Resolve a private copy of position and margin. The shared computed
    /// style still contains the specified functions for CSSOM and restyles.
    pub(crate) fn resolve(
        &self,
        original: &ComputedValues,
        target: Option<OpaqueNode>,
        cb_mode: WritingMode,
        rect: PhysicalRect<Au>,
    ) -> Arc<ComputedValues> {
        let context = Context {
            anchors: self,
            target,
            default: self.default_box(original, target),
            rect,
            own_mode: original.writing_mode,
            cb_mode,
        };
        let mut style = original.clone();
        let p = style.mutate_position();
        for (inset, side) in [
            (&mut p.left, Side::Left),
            (&mut p.right, Side::Right),
            (&mut p.top, Side::Top),
            (&mut p.bottom, Side::Bottom),
        ] {
            *inset = context.inset(inset, side, 0).unwrap_or(Inset::Auto);
        }
        for (size, horizontal) in [
            (&mut p.width, true),
            (&mut p.height, false),
            (&mut p.min_width, true),
            (&mut p.min_height, false),
        ] {
            *size = context.size(size, horizontal, 0).unwrap_or(Size::Auto);
        }
        for (size, horizontal) in [(&mut p.max_width, true), (&mut p.max_height, false)] {
            *size = context
                .max_size(size, horizontal, 0)
                .unwrap_or(MaxSize::None);
        }
        let area = *p.get_position_area();
        if let Some(anchor) = context.default {
            let active = !area.is_none();
            let area = active.then(|| area.to_physical(cb_mode, original.writing_mode));
            // A position area changes the alignment defaults. Its auto
            // insets resolve to zero. For anchor-center, offset the two
            // edges equally in opposite directions to retain the available
            // size while moving the alignment center to the anchor.
            let align =
                |axis: LogicalAxis, current: AlignFlags, start: &mut Inset, end: &mut Inset| {
                    let x = (axis == LogicalAxis::Inline) == cb_mode.is_horizontal();
                    let mut used = current;
                    if let Some(area) = &area {
                        let track = if x { area.first } else { area.second };
                        if matches!(current.value(), AlignFlags::NORMAL | AlignFlags::AUTO) {
                            used = track
                                .to_self_alignment(axis, &cb_mode)
                                .unwrap_or(AlignFlags::NORMAL);
                        }
                    }
                    let auto = matches!(start, Inset::Auto) && matches!(end, Inset::Auto);
                    let center = used.value() == AlignFlags::ANCHOR_CENTER;
                    if active || center {
                        let delta = if center && auto {
                            if x {
                                anchor.origin.x - rect.origin.x
                                    + (anchor.size.width - rect.size.width) / 2
                            } else {
                                anchor.origin.y - rect.origin.y
                                    + (anchor.size.height - rect.size.height) / 2
                            }
                        } else {
                            Au(0)
                        };
                        if matches!(start, Inset::Auto) {
                            *start =
                                Inset::LengthPercentage(LengthPercentage::new_length(delta.into()));
                        }
                        if matches!(end, Inset::Auto) {
                            *end = Inset::LengthPercentage(LengthPercentage::new_length(
                                (-delta).into(),
                            ));
                        }
                    }
                    if center { AlignFlags::CENTER } else { used }
                };
            if cb_mode.is_horizontal() {
                p.justify_self.0 = align(
                    LogicalAxis::Inline,
                    p.justify_self.0,
                    &mut p.left,
                    &mut p.right,
                );
                p.align_self.0 = align(
                    LogicalAxis::Block,
                    p.align_self.0,
                    &mut p.top,
                    &mut p.bottom,
                );
            } else {
                p.align_self.0 = align(
                    LogicalAxis::Block,
                    p.align_self.0,
                    &mut p.left,
                    &mut p.right,
                );
                p.justify_self.0 = align(
                    LogicalAxis::Inline,
                    p.justify_self.0,
                    &mut p.top,
                    &mut p.bottom,
                );
            }
        }
        let m = style.mutate_margin();
        for (edge, horizontal) in [
            (&mut m.margin_top, false),
            (&mut m.margin_bottom, false),
            (&mut m.margin_left, true),
            (&mut m.margin_right, true),
        ] {
            *edge = context.margin(edge, horizontal, 0).unwrap_or_else(|| {
                Margin::LengthPercentage(LengthPercentage::new_length(Au(0).into()))
            });
        }
        Arc::new(style)
    }
}

struct Context<'a, 'dom> {
    anchors: &'a Anchors<'a, 'dom>,
    target: Option<OpaqueNode>,
    default: Option<PhysicalRect<Au>>,
    rect: PhysicalRect<Au>,
    cb_mode: WritingMode,
    own_mode: WritingMode,
}

fn horizontal(side: Side) -> bool {
    matches!(side, Side::Left | Side::Right)
}

fn reversed(mode: WritingMode, x: bool) -> bool {
    let start = if mode.is_horizontal() == x {
        mode.inline_start_physical_side()
    } else {
        mode.block_start_physical_side()
    };
    matches!(start, Side::Right | Side::Bottom)
}

// Fallbacks can themselves be anchor functions in nested calculations.
// Bound resolution independently of the stylesheet parser's recursion limit.
const DEPTH_LIMIT: usize = 32;

macro_rules! size_resolver {
    ($method:ident, $kind:ident, $wrap:expr, $unwrap:expr) => {
        fn $method(&self, value: &$kind, x: bool, depth: usize) -> Option<$kind> {
            if depth > DEPTH_LIMIT {
                return None;
            }
            let resolved = match value {
                $kind::AnchorSizeFunction(f) => {
                    if let Some(px) = self.dimension(&f.target_element.value, f.size, x) {
                        LengthPercentage::new_length(px.into())
                    } else {
                        return self.$method(f.fallback.as_ref()?, x, depth + 1);
                    }
                }
                $kind::AnchorContainingCalcFunction(lp) => {
                    self.math(($unwrap)(lp), None, x, depth + 1)?
                }
                other => return Some(other.clone()),
            };
            Some($kind::LengthPercentage(($wrap)(resolved)))
        }
    };
}

fn nonnegative_inner(v: &NonNegative<LengthPercentage>) -> &LengthPercentage {
    &v.0
}

impl Context<'_, '_> {
    fn lookup(&self, name: &DashedIdent) -> Option<PhysicalRect<Au>> {
        if name.is_empty() {
            self.default
        } else {
            self.anchors.named(name, self.target)
        }
    }

    fn dimension(&self, name: &DashedIdent, key: Dimension, x: bool) -> Option<Au> {
        let rect = self.lookup(name)?;
        let x = match key {
            Dimension::None => x,
            Dimension::Width => true,
            Dimension::Height => false,
            Dimension::Inline => self.cb_mode.is_horizontal(),
            Dimension::Block => self.cb_mode.is_vertical(),
            Dimension::SelfInline => self.own_mode.is_horizontal(),
            Dimension::SelfBlock => self.own_mode.is_vertical(),
        };
        Some(if x { rect.size.width } else { rect.size.height })
    }

    fn offset(&self, name: &DashedIdent, edge: &AnchorSide, side: Side) -> Option<Au> {
        if !edge.valid_for(side) {
            return None;
        }
        let rect = self.lookup(name)?;
        let x = horizontal(side);
        let end = matches!(side, Side::Right | Side::Bottom);
        let (start, extent, limit) = if x {
            (
                rect.origin.x - self.rect.origin.x,
                rect.size.width,
                self.rect.size.width,
            )
        } else {
            (
                rect.origin.y - self.rect.origin.y,
                rect.size.height,
                self.rect.size.height,
            )
        };
        let factor = match edge {
            AnchorSide::Keyword(keyword) => match keyword {
                Edge::Center => 0.5,
                Edge::Left | Edge::Top => 0.,
                Edge::Bottom | Edge::Right => 1.,
                Edge::Inside => u8::from(end) as f32,
                Edge::Outside => u8::from(!end) as f32,
                Edge::Start => u8::from(reversed(self.cb_mode, x)) as f32,
                Edge::End => u8::from(!reversed(self.cb_mode, x)) as f32,
                Edge::SelfStart => u8::from(reversed(self.own_mode, x)) as f32,
                Edge::SelfEnd => u8::from(!reversed(self.own_mode, x)) as f32,
            },
            AnchorSide::Percentage(p) => {
                if reversed(self.cb_mode, x) {
                    1. - p.0
                } else {
                    p.0
                }
            }
        };
        let from_start = start + extent.scale_by(factor);
        Some(if end { limit - from_start } else { from_start })
    }

    fn math(
        &self,
        lp: &LengthPercentage,
        side: Option<Side>,
        x: bool,
        depth: usize,
    ) -> Option<LengthPercentage> {
        lp.resolve_servo_anchors(|node| self.node(node, side, x, depth))
            .ok()
    }

    fn node(
        &self,
        node: &CalcNode,
        side: Option<Side>,
        x: bool,
        depth: usize,
    ) -> Result<Option<CalcNode>, ()> {
        if depth > DEPTH_LIMIT {
            return Err(());
        }
        let (result, fallback) = match node {
            CalcNode::AnchorSize(f) => (
                self.dimension(&f.target_element.value, f.size, x),
                f.fallback.as_ref(),
            ),
            CalcNode::Anchor(f) => {
                let edge = match &f.side {
                    GenericAnchorSide::Keyword(k) => AnchorSide::Keyword(*k),
                    GenericAnchorSide::Percentage(p) => match &**p {
                        CalcNode::Leaf(ComputedLeaf::Percentage(value)) => {
                            AnchorSide::Percentage(style::values::computed::Percentage(value.get()))
                        }
                        _ => return Err(()),
                    },
                };
                (
                    self.offset(&f.target_element.value, &edge, side.ok_or(())?),
                    f.fallback.as_ref(),
                )
            }
            _ => return Ok(None),
        };
        if let Some(px) = result {
            return Ok(Some(CalcNode::Leaf(ComputedLeaf::Length(px.into()))));
        }
        let mut fallback = fallback.ok_or(())?.node.clone();
        fallback.map_node(|n| self.node(n, side, x, depth + 1))?;
        Ok(Some(fallback))
    }

    fn inset(&self, value: &Inset, side: Side, depth: usize) -> Option<Inset> {
        if depth > DEPTH_LIMIT {
            return None;
        }
        let px = match value {
            Inset::AnchorFunction(f) => {
                if let Some(px) = self.offset(&f.target_element.value, &f.side, side) {
                    px
                } else {
                    return self.inset(f.fallback.as_ref()?, side, depth + 1);
                }
            }
            Inset::AnchorSizeFunction(f) => {
                if let Some(px) = self.dimension(&f.target_element.value, f.size, horizontal(side))
                {
                    px
                } else {
                    return self.inset(f.fallback.as_ref()?, side, depth + 1);
                }
            }
            Inset::AnchorContainingCalcFunction(lp) => {
                return self
                    .math(lp, Some(side), horizontal(side), depth + 1)
                    .map(Inset::LengthPercentage);
            }
            other => return Some(other.clone()),
        };
        Some(Inset::LengthPercentage(LengthPercentage::new_length(
            px.into(),
        )))
    }

    size_resolver!(size, Size, NonNegative, nonnegative_inner);
    size_resolver!(max_size, MaxSize, NonNegative, nonnegative_inner);
    size_resolver!(
        margin,
        Margin,
        std::convert::identity,
        std::convert::identity
    );
}
