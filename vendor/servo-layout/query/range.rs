/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Geometry for CSSOM View ranges. The DOM supplies nodes in tree order.
//! Layout text offsets account for collapsed white space and text transforms.

use std::ops::Range;

use app_units::Au;
use euclid::{Point2D, Rect};
use icu_segmenter::GraphemeClusterSegmenter;
use itertools::Either;
use layout_api::{BoxAreaType, CSSPixelRectVec, LayoutNode};
use paint_api::display_list::ScrollTree;
use rustc_hash::{FxHashMap, FxHashSet};
use script::layout_dom::ServoLayoutNode;
use servo_base::text::{RangeAny, Utf32CodeUnits};
use servo_geometry::FastLayoutTransform;
use smallvec::SmallVec;
use style::dom::{NodeInfo, OpaqueNode};
use style_traits::CSSPixel;

use super::{LayoutThread, StackingContextTree, transform_au_rectangle};
use crate::dom::NodeExt;
use crate::fragment_tree::{Fragment, TextFragment};

type Rectangles = SmallVec<[Rect<Au, CSSPixel>; 1]>;

struct Selection {
    slot: usize,
    range: RangeAny<Utf32CodeUnits>,
}

/// Expand partial typographic units, including split surrogate pairs, before
/// applying the text run's whitespace and transformation map. Interior nodes
/// need neither a string scan nor segmentation.
fn text_bounds(
    node: ServoLayoutNode<'_>,
    start: Option<u32>,
    end: Option<u32>,
) -> RangeAny<Utf32CodeUnits> {
    if start.is_none() && end.is_none() {
        return RangeAny::full();
    }
    let text = node.text_content();
    if text.is_ascii() && !text.contains("\r\n") {
        return RangeAny::new(start.map(Utf32CodeUnits), end.map(Utf32CodeUnits));
    }

    let mut from = start.map(|_| Utf32CodeUnits(0));
    let mut to = end.map(|_| Utf32CodeUnits(0));
    let limit = end.or(start).unwrap_or_default();
    let mut utf16 = 0;
    let mut utf32 = 0;
    let mut previous = 0;
    for boundary in GraphemeClusterSegmenter::new().segment_str(&text) {
        for ch in text[previous..boundary].chars() {
            utf16 += ch.len_utf16() as u32;
            utf32 += 1;
        }
        if start.is_some_and(|s| s >= utf16) {
            from = Some(Utf32CodeUnits(utf32));
        }
        to = end.map(|_| Utf32CodeUnits(utf32));
        if utf16 >= limit {
            break;
        }
        previous = boundary;
    }
    // The start boundary may be earlier than the end by several clusters.
    // A collapsed caret inside one cluster stays at its leading edge.
    if start == end {
        to = from;
    }
    RangeAny::new(from, to)
}

/// Distance from logical inline-start to the requested character boundary.
/// Whole glyph stores use their cached metrics. The boundary store may
/// contain ligatures and multiple glyphs for a single character.
fn advance_to(fragment: &TextFragment, offset: Utf32CodeUnits, rtl: bool, extent: Au) -> Au {
    let mut position = fragment.character_range_in_dom_node.start;
    if offset <= position {
        return Au(0);
    }
    if offset >= fragment.character_range_in_dom_node.end {
        return extent;
    }
    let mut advance = Au(0);
    let slices = fragment.glyphs.iter();
    let slices = if rtl {
        Either::Left(slices.rev())
    } else {
        Either::Right(slices)
    };
    for slice in slices {
        let next = position + slice.character_count();
        if next <= offset {
            advance += slice.total_advance()
                + fragment.justification_adjustment * slice.total_word_separators() as i32;
            position = next;
            continue;
        }
        let glyphs = slice.glyphs();
        let glyphs = if rtl {
            Either::Left(glyphs.rev())
        } else {
            Either::Right(glyphs)
        };
        for glyph in glyphs {
            let count = glyph.character_count();
            let mut width = glyph.advance();
            if glyph.char_is_word_separator() {
                width += fragment.justification_adjustment;
            }
            if position + count > offset {
                let fraction = (offset - position).0 as f32 / count.0 as f32;
                return advance + width.scale_by(fraction);
            }
            advance += width;
            position += count;
        }
    }
    advance
}

fn text_rect(
    fragment: &TextFragment,
    range: &Range<Utf32CodeUnits>,
    origin: Point2D<Au, CSSPixel>,
    transform: FastLayoutTransform,
) -> Option<Rect<Au, CSSPixel>> {
    let run = &fragment.character_range_in_dom_node;
    if range.is_empty() {
        if range.start < run.start || range.start > run.end {
            return None;
        }
    } else if range.start >= run.end || range.end <= run.start {
        return None;
    }
    let mut rect = fragment.base.rect().translate(origin.to_vector());
    if range.start > run.start || range.end < run.end {
        let mode = fragment.style().writing_mode;
        let vertical = mode.is_vertical();
        let rtl = fragment.glyphs.first().is_some_and(|slice| slice.is_rtl());
        let reverse = if vertical {
            !mode.is_inline_tb() ^ (rtl == mode.is_bidi_ltr())
        } else {
            rtl
        };
        let extent = if vertical {
            rect.size.height
        } else {
            rect.size.width
        };
        let start = advance_to(fragment, range.start, rtl, extent);
        let end = advance_to(fragment, range.end, rtl, extent);
        let offset = if reverse { extent - end } else { start };
        if vertical {
            rect.origin.y += offset;
            rect.size.height = end - start;
        } else {
            rect.origin.x += offset;
            rect.size.width = end - start;
        }
    }
    transform_au_rectangle(rect, transform)
}

/// Adjacent glyph stores can result from word-break opportunities, font
/// shaping or justification. Keep separate visual lines and font metrics.
/// A caret at a shared boundary may be reported by both adjacent stores.
fn append_piece(
    rectangles: &mut Rectangles,
    rect: Rect<Au, CSSPixel>,
    text: &TextFragment,
    transform: FastLayoutTransform,
) {
    if let Some(previous) = rectangles.last_mut() {
        if *previous == rect {
            return;
        }
        if matches!(transform, FastLayoutTransform::Offset(_)) {
            let contiguous = if text.style().writing_mode.is_vertical() {
                previous.origin.x == rect.origin.x
                    && previous.size.width == rect.size.width
                    && (previous.max_y() == rect.min_y() || previous.min_y() == rect.max_y())
            } else {
                previous.origin.y == rect.origin.y
                    && previous.size.height == rect.size.height
                    && (previous.max_x() == rect.min_x() || previous.min_x() == rect.max_x())
            };
            if contiguous {
                *previous = previous.union(&rect);
                return;
            }
        }
    }
    rectangles.push(rect);
}

/// Line boxes and anonymous wrappers are physical children of a text run's
/// parent. Each supplies its own coordinate system, even for nested scrolling
/// or transformed writing modes.
fn collect_text(
    layout: &LayoutThread,
    tree: &ScrollTree,
    parent: &Fragment,
    selected: &FxHashMap<OpaqueNode, Selection>,
    result: &mut [Rectangles],
) {
    struct Frame<'a> {
        children: std::slice::Iter<'a, Fragment>,
        origin: Point2D<Au, CSSPixel>,
        transform: FastLayoutTransform,
    }

    fn frame<'a>(
        fragment: &'a Fragment,
        layout: &LayoutThread,
        tree: &ScrollTree,
    ) -> Option<Frame<'a>> {
        let children = match fragment {
            Fragment::Positioning(positioning) => &positioning.children,
            Fragment::Box(box_) | Fragment::Float(box_) => &box_.children,
            _ => return None,
        };
        let area = fragment.cumulative_box_area_rect(BoxAreaType::Content, layout.into())?;
        Some(Frame {
            children: children.iter(),
            origin: area.origin,
            transform: tree.cumulative_node_to_root_transform(fragment.spatial_tree_node()?),
        })
    }

    // Keep one cursor per nesting level, not one entry per line of text.
    let Some(first) = frame(parent, layout, tree) else {
        return;
    };
    let mut stack = SmallVec::<[Frame<'_>; 2]>::new();
    stack.push(first);
    while let Some(current) = stack.last_mut() {
        let Some(child) = current.children.next() else {
            stack.pop();
            continue;
        };
        if let Fragment::Text(text) = child {
            let Some(selection) = text.base.tag.and_then(|tag| selected.get(&tag.node)) else {
                continue;
            };
            let range = text
                .run_data
                .map_dom_range_to_transformed_range(selection.range);
            if let Some(rect) = text_rect(text, &range, current.origin, current.transform) {
                append_piece(&mut result[selection.slot], rect, text, current.transform);
            }
        } else if (matches!(child, Fragment::Positioning(_))
            || matches!(child, Fragment::Box(_)) && child.tag().is_none())
            && let Some(descendant) = frame(child, layout, tree)
        {
            stack.push(descendant);
        }
    }
}

/// Query each immediate text parent once, even when many sibling text nodes
/// share thousands of line boxes. Results are returned in the DOM order of
/// the original selection rather than layout's visual traversal order.
pub(crate) fn client_rects<'dom>(
    layout: &LayoutThread,
    context: &StackingContextTree,
    nodes: impl Iterator<Item = (ServoLayoutNode<'dom>, Option<u32>, Option<u32>)>,
) -> CSSPixelRectVec {
    let tree = &context.paint_info.scroll_tree;
    let mut selected = FxHashMap::default();
    let mut result = Vec::with_capacity(nodes.size_hint().0);
    let mut seen = FxHashSet::default();
    let mut parents = Vec::new();
    for (slot, (node, start, end)) in nodes.enumerate() {
        let mut rectangles = Rectangles::new();
        if !node.is_text_node() {
            node.with_fragments(|fragments| {
                for fragment in fragments {
                    let Some(area) =
                        fragment.cumulative_box_area_rect(BoxAreaType::Border, layout.into())
                    else {
                        continue;
                    };
                    let Some(spatial) = fragment.spatial_tree_node() else {
                        continue;
                    };
                    let transform = tree.cumulative_node_to_root_transform(spatial);
                    if let Some(rect) = transform_au_rectangle(area, transform) {
                        rectangles.push(rect);
                    }
                }
            });
            result.push(rectangles);
            continue;
        }
        result.push(rectangles);
        let range = text_bounds(node, start, end);
        selected.insert(node.opaque(), Selection { slot, range });

        // Incremental layout can replace a text run without attaching a new
        // weak parent to it. Find the current owning box through the flat
        // tree, skipping display:contents and respecting slotted content.
        // SAFETY: This is a synchronous script query after all layout
        // workers have joined, as in the offset parent query.
        let mut current = node;
        #[expect(unsafe_code)]
        while let Some(parent) = unsafe { current.dangerous_flat_tree_parent() } {
            if !seen.insert(parent.opaque()) {
                break;
            }
            if parent.with_fragments(|fragments| !fragments.is_empty()) == Some(true) {
                parents.push(parent);
                break;
            }
            current = parent;
        }
    }
    for parent in parents {
        parent.with_fragments(|fragments| {
            for fragment in fragments {
                if let Fragment::LayoutRoot(root) = fragment {
                    collect_text(layout, tree, &root.inner(), &selected, &mut result);
                } else {
                    collect_text(layout, tree, fragment, &selected, &mut result);
                }
            }
        });
    }
    result.into_iter().flatten().collect()
}
