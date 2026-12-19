/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! <https://drafts.csswg.org/css-scroll-anchoring/>
//!
//! The old fragment tree can be reused and mutated by incremental layout.
//! Snapshot the visible anchor before restyle, then follow its path through
//! the new fragments. No DOM pointers are dereferenced here.

use std::sync::{Arc, Weak};

use app_units::Au;
use malloc_size_of_derive::MallocSizeOf;
use paint_api::display_list::{ScrollTree, ScrollType, SpatialTreeNodeInfo};
use paint_api::scroll_snap::scroll_padding;
use rustc_hash::{FxHashMap, FxHashSet};
use servo_arc::Arc as ServoArc;
use servo_base::id::ScrollTreeNodeId;
use servo_base::text::Utf32CodeUnits;
use style::computed_values::overflow_x::T as Overflow;
use style::computed_values::position::T as Position;
use style::properties::ComputedValues;
use style::values::computed::OverflowAnchor;
use webrender_api::ExternalScrollId;
use webrender_api::units::{LayoutPoint, LayoutRect, LayoutVector2D};

use crate::display_list::ToWebRender;
use crate::fragment_tree::{BoxFragment, CumulativeContentRectCalculation, Fragment, Tag};
use crate::geom::PhysicalRect;
use crate::style_ext::ComputedValuesExt;

// A pathological page must not turn a style change into an unlimited
// search. The visit budget is shared across all active scrollers.
const MAX_VISITS: usize = 65536;
const MAX_DEPTH: usize = 96;

#[derive(Default, MallocSizeOf)]
pub(crate) struct ScrollAnchors {
    frames: Vec<Frame>,
    pending: FxHashMap<ExternalScrollId, Anchor>,
    out_of_flow: FxHashMap<ExternalScrollId, FxHashSet<u64>>,
    position_visits: usize,
}

#[derive(MallocSizeOf)]
struct Frame {
    node: ScrollTreeNodeId,
    #[ignore_malloc_size_of = "Weak link into the fragment tree"]
    fragment: Weak<BoxFragment>,
}

#[derive(MallocSizeOf)]
struct Anchor {
    offset: LayoutVector2D,
    clip: LayoutRect,
    #[ignore_malloc_size_of = "Shared with fragment styles"]
    style: ServoArc<ComputedValues>,
    target: Target,
}

#[derive(MallocSizeOf)]
struct Target {
    bounds: LayoutRect,
    text_start: Option<Utf32CodeUnits>,
    // Inside out, so only the chosen path needs storage.
    path: Vec<Step>,
}

#[derive(MallocSizeOf)]
struct Step {
    index: usize,
    tag: Option<Tag>,
    #[ignore_malloc_size_of = "Shared with fragment styles"]
    style: Option<ServoArc<ComputedValues>>,
}

fn rect(rect: PhysicalRect<Au>, origin: LayoutPoint) -> LayoutRect {
    rect.to_webrender().translate(origin.to_vector())
}

// Work relative to this scrollport. A change in the position of a nested
// scroller itself must not move its contents.
fn content_origin(scroller: &BoxFragment) -> LayoutPoint {
    let origin = scroller.content_rect().origin;
    let origin = if scroller.is_root_element() {
        origin
    } else {
        origin - scroller.padding_rect().origin.to_vector()
    };
    origin.map(Au::to_f32_px).cast_unit()
}

fn excluded(style: &ComputedValues) -> bool {
    let box_style = style.get_box();
    box_style.overflow_anchor == OverflowAnchor::None
        || matches!(box_style.position, Position::Fixed | Position::Sticky)
}

// Compare computed properties, not the resulting used size. A content
// change can alter the latter without suppressing anchoring.
fn suppresses(old: &ComputedValues, new: &ComputedValues) -> bool {
    if std::ptr::eq(old, new) {
        return false;
    }
    let (a, b) = (old.get_box(), new.get_box());
    if a.position != b.position
        || a.transform != b.transform
        || a.translate != b.translate
        || a.rotate != b.rotate
        || a.scale != b.scale
    {
        return true;
    }
    let (a, b) = (old.get_position(), new.get_position());
    if a.width != b.width
        || a.height != b.height
        || a.min_width != b.min_width
        || a.min_height != b.min_height
        || a.max_width != b.max_width
        || a.max_height != b.max_height
        || a.top != b.top
        || a.bottom != b.bottom
        || a.left != b.left
        || a.right != b.right
    {
        return true;
    }
    let (a, b) = (old.get_padding(), new.get_padding());
    if a.padding_top != b.padding_top
        || a.padding_right != b.padding_right
        || a.padding_bottom != b.padding_bottom
        || a.padding_left != b.padding_left
    {
        return true;
    }
    let (a, b) = (old.get_margin(), new.get_margin());
    a.margin_top != b.margin_top
        || a.margin_right != b.margin_right
        || a.margin_bottom != b.margin_bottom
        || a.margin_left != b.margin_left
}

#[derive(Clone, Copy)]
struct Context {
    frame: ScrollTreeNodeId,
    origin: LayoutPoint,
}

impl Context {
    fn new(frame: ScrollTreeNodeId, scroller: &BoxFragment) -> Self {
        let origin = if scroller.is_root_element() {
            LayoutPoint::zero()
        } else {
            scroller
                .cumulative_padding_box_rect(
                    CumulativeContentRectCalculation::AlreadyDoneWithStackingContextTree,
                )
                .origin
                .to_webrender()
        };
        Self { frame, origin }
    }

    // A positioned descendant is encountered at its placeholder in tree
    // order. It participates only if it moves with this scroll frame.
    fn positioned(self, child: &Fragment) -> Option<(Fragment, LayoutPoint)> {
        let Fragment::AbsoluteOrFixedPositionedPlaceholder(placeholder) = child else {
            return None;
        };
        let shared = placeholder.borrow();
        let Fragment::Box(fragment) = shared.fragment.as_ref()? else {
            return None;
        };
        if fragment.spatial_tree_node() != Some(self.frame)
            || fragment.style().get_box().position != Position::Absolute
        {
            return None;
        }
        let origin = fragment
            .cumulative_parent_content_rect
            .origin()
            .to_webrender();
        Some((
            Fragment::Box(fragment.clone()),
            origin - self.origin.to_vector(),
        ))
    }
}

impl Target {
    fn select(
        tree: &ScrollTree,
        context: Context,
        children: &[Fragment],
        origin: LayoutPoint,
        view: LayoutRect,
        depth: usize,
        visits: &mut usize,
    ) -> Option<Self> {
        if depth == MAX_DEPTH || view.is_empty() {
            return None;
        }
        for (index, child) in children.iter().enumerate() {
            *visits = visits.checked_sub(1)?;
            let positioned = context.positioned(child);
            let (child, origin) = positioned
                .as_ref()
                .map_or((child, origin), |(node, point)| (node, *point));
            let (mut target, style) = if let Some(fragment) = child.retrieve_box_fragment() {
                let bounds = rect(fragment.border_rect(), origin);
                let visible = view.intersects(&bounds) && !bounds.is_empty();
                if fragment.position_hidden || (!visible && fragment.children.is_empty()) {
                    continue;
                }
                let style = fragment.style();
                if excluded(&style) {
                    continue;
                }
                let overflow = style.effective_overflow(fragment.base.flags);
                let clips = overflow.x != Overflow::Visible || overflow.y != Overflow::Visible;
                // A clipped but unscrollable wrapper is transparent to
                // selection. A nested scroller can anchor its own contents.
                let nested = clips
                    && tree
                        .container_scroll_info(fragment.generated_scroll_tree_node_id(), false)
                        .is_some_and(|inner| {
                            let (min, max) = inner.scroll_range();
                            min != max
                        });
                let descend = !fragment.children.is_empty() && !nested;
                let extent = if descend && !clips {
                    bounds.union(&rect(fragment.with_style().scrollable_overflow(), origin))
                } else {
                    bounds
                };
                if !view.intersects(&extent) {
                    continue;
                }
                let viable = visible && fragment.base.tag.is_some();
                let mut target = None;
                if descend && !(viable && view.contains_box(&extent)) {
                    let child_view = if clips {
                        view.intersection(&bounds)
                    } else {
                        Some(view)
                    };
                    if let Some(view) = child_view {
                        let origin = rect(fragment.content_rect(), origin).min;
                        target = Self::select(
                            tree,
                            context,
                            &fragment.children,
                            origin,
                            view,
                            depth + 1,
                            visits,
                        );
                    }
                }
                let target = match target {
                    Some(target) => target,
                    None if viable => Self {
                        bounds,
                        text_start: None,
                        path: Vec::new(),
                    },
                    None => continue,
                };
                (target, Some((*style).clone()))
            } else if let Fragment::Positioning(fragment) = child {
                let origin = rect(fragment.base.rect(), origin).min;
                let Some(target) = Self::select(
                    tree,
                    context,
                    &fragment.children,
                    origin,
                    view,
                    depth + 1,
                    visits,
                ) else {
                    continue;
                };
                (target, None)
            } else if let Fragment::Text(fragment) = child {
                let bounds = rect(fragment.base.rect(), origin);
                if fragment.base.tag.is_none() || bounds.is_empty() || !view.intersects(&bounds) {
                    continue;
                }
                (
                    Self {
                        bounds,
                        text_start: Some(fragment.character_range_in_dom_node.start),
                        path: Vec::new(),
                    },
                    None,
                )
            } else {
                continue;
            };
            target.path.push(Step {
                index,
                tag: child.tag(),
                style,
            });
            return Some(target);
        }
        None
    }

    fn locate(
        &self,
        context: Context,
        path: &[Step],
        children: &[Fragment],
        origin: LayoutPoint,
        visits: &mut usize,
    ) -> Option<(LayoutRect, bool)> {
        let (step, path) = path.split_last()?;
        // Probe the old index first. Insertion or rewrapping can move the
        // same descendant into another anonymous line box with no own tag.
        let indices = std::iter::once(step.index)
            .chain((0..children.len()).filter(|index| *index != step.index));
        for index in indices {
            let Some(child) = children.get(index) else {
                continue;
            };
            *visits = visits.checked_sub(1)?;
            let positioned = context.positioned(child);
            let (child, origin) = positioned
                .as_ref()
                .map_or((child, origin), |(node, point)| (node, *point));
            if child.tag() != step.tag {
                continue;
            }
            let mut unchanged = index == step.index;
            if let Some(old) = &step.style {
                let Some(fragment) = child.retrieve_box_fragment() else {
                    continue;
                };
                let style = fragment.style();
                if fragment.position_hidden || excluded(&style) || suppresses(old, &style) {
                    continue;
                }
                unchanged &= ServoArc::ptr_eq(old, &style);
                if path.is_empty() {
                    return Some((rect(fragment.border_rect(), origin), unchanged));
                }
                let overflow = style.effective_overflow(fragment.base.flags);
                unchanged &= overflow.x == Overflow::Visible && overflow.y == Overflow::Visible;
            }
            let Some(base) = child.base() else { continue };
            let bounds = rect(base.rect(), origin);
            if path.is_empty() {
                if let Fragment::Text(text) = child
                    && let Some(start) = self.text_start
                    && text.character_range_in_dom_node.contains(&start)
                {
                    return Some((bounds, unchanged));
                }
                continue;
            }
            if let Some(children) = child.children()
                && let Some((target, same)) =
                    self.locate(context, path, &children, bounds.min, visits)
            {
                return Some((target, unchanged && same));
            }
        }
        None
    }
}

impl ScrollAnchors {
    /// A switch between in-flow and out-of-flow positioning anywhere in a
    /// scroller suppresses adjustments, including changes to siblings of
    /// the selected anchor. A fixed-to-absolute change stays out of flow.
    pub(crate) fn track_out_of_flow(
        &mut self,
        tree: &ScrollTree,
        mut node: ScrollTreeNodeId,
        tag: Tag,
    ) {
        while self.position_visits < MAX_VISITS {
            self.position_visits += 1;
            let frame = tree.get_node(node);
            if let SpatialTreeNodeInfo::Scroll(info) = &frame.info {
                let (min, max) = info.scroll_range();
                if min != max && info.snap.is_none() {
                    self.out_of_flow
                        .entry(info.external_id)
                        .or_default()
                        .insert(tag.to_display_list_fragment_id());
                }
            }
            let Some(parent) = frame.parent else { break };
            node = parent;
        }
    }

    pub(crate) fn register(
        &mut self,
        tree: &ScrollTree,
        node: ScrollTreeNodeId,
        fragment: &Arc<BoxFragment>,
    ) {
        let Some(info) = tree.container_scroll_info(Some(node), false) else {
            return;
        };
        let (min, max) = info.scroll_range();
        if min == max || info.snap.is_some() {
            return;
        }
        let style = fragment.style();
        let has_block_range = if style.writing_mode.is_vertical() {
            min.x != max.x
        } else {
            min.y != max.y
        };
        if has_block_range && style.get_box().overflow_anchor != OverflowAnchor::None {
            self.frames.push(Frame {
                node,
                fragment: Arc::downgrade(fragment),
            });
        }
    }

    pub(crate) fn capture(&mut self, tree: &ScrollTree) {
        let mut visits = MAX_VISITS;
        for frame in &self.frames {
            let Some(info) = tree.container_scroll_info(Some(frame.node), false) else {
                continue;
            };
            if info.offset == LayoutVector2D::zero() {
                if !self.pending.is_empty() {
                    self.pending.remove(&info.external_id);
                }
                continue;
            }
            if self
                .pending
                .get(&info.external_id)
                .is_some_and(|a| a.offset == info.offset)
            {
                continue;
            }
            self.pending.remove(&info.external_id);
            let Some(fragment) = frame.fragment.upgrade() else {
                continue;
            };
            let style = fragment.style();
            let vertical = style.writing_mode.is_vertical();
            if (if vertical {
                info.offset.x
            } else {
                info.offset.y
            }) == 0.
            {
                continue;
            }
            let size = info.clip_rect.size();
            let port = LayoutRect::from_origin_and_size(info.offset.to_point(), size);
            let view = port.inner_box(scroll_padding(&style, size));
            let origin = content_origin(&fragment);
            if let Some(target) = Target::select(
                tree,
                Context::new(frame.node, &fragment),
                &fragment.children,
                origin,
                view,
                0,
                &mut visits,
            ) {
                self.pending.insert(
                    info.external_id,
                    Anchor {
                        offset: info.offset,
                        clip: info.clip_rect,
                        style: (*style).clone(),
                        target,
                    },
                );
            }
        }
    }

    pub(crate) fn adjust(
        &mut self,
        old: &mut Self,
        tree: &mut ScrollTree,
        changes: &mut FxHashMap<ExternalScrollId, LayoutVector2D>,
        scale: f32,
    ) {
        if old.pending.is_empty()
            || self.position_visits == MAX_VISITS
            || old.position_visits == MAX_VISITS
        {
            return;
        }
        let mut visits = MAX_VISITS;
        for frame in &self.frames {
            let Some(info) = tree.container_scroll_info(Some(frame.node), false) else {
                continue;
            };
            let id = info.external_id;
            let Some(anchor) = old.pending.remove(&id) else {
                continue;
            };
            if self.out_of_flow.get(&id) != old.out_of_flow.get(&id) {
                continue;
            }
            let Some(fragment) = frame.fragment.upgrade() else {
                continue;
            };
            let style = fragment.style();
            let wm = style.writing_mode;
            if wm != anchor.style.writing_mode || suppresses(&anchor.style, &style) {
                continue;
            }
            let Some((target, unchanged)) = anchor.target.locate(
                Context::new(frame.node, &fragment),
                &anchor.target.path,
                &fragment.children,
                content_origin(&fragment),
                &mut visits,
            ) else {
                continue;
            };
            // A tail mutation in a long list need not scan all preceding
            // siblings again. Retain the path only if it resolved at every
            // old index with the same styles, target bounds and scrollport.
            // Subsequent layouts still validate it against the current
            // fragments, and an explicit offset change forces reselection.
            if target == anchor.target.bounds {
                if unchanged
                    && info.offset == anchor.offset
                    && info.clip_rect == anchor.clip
                    && ServoArc::ptr_eq(&anchor.style, &style)
                {
                    self.pending.insert(id, anchor);
                }
                continue;
            }
            let edge = |bounds: LayoutRect| {
                let start = if !wm.is_vertical() {
                    bounds.min.y
                } else if wm.is_vertical_lr() {
                    bounds.min.x
                } else {
                    bounds.max.x
                };
                (start * scale).round() / scale
            };
            let delta = edge(target) - edge(anchor.target.bounds);
            if delta == 0. || !delta.is_finite() {
                continue;
            }
            let mut offset = anchor.offset;
            if wm.is_vertical() {
                offset.x += delta;
            } else {
                offset.y += delta;
            }
            if let Some(actual) = tree.set_scroll_offset_for_node_with_external_scroll_id(
                id,
                offset,
                ScrollType::Script,
            ) {
                let before = changes.entry(id).or_insert(anchor.offset);
                if *before == actual {
                    changes.remove(&id);
                }
            }
        }
    }
}
