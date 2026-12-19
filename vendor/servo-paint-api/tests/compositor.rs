/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use euclid::Size2D;
use paint_api::display_list::{
    AxesScrollSensitivity, OverscrollPolicy, ScrollChainResult, ScrollTree, ScrollType,
    ScrollableNodeInfo, SpatialTreeNodeInfo, TouchAction,
};
use servo_base::id::ScrollTreeNodeId;
use webrender_api::units::LayoutVector2D;
use webrender_api::{ExternalScrollId, PipelineId, ScrollLocation};

fn add_mock_scroll_node(tree: &mut ScrollTree) -> (ScrollTreeNodeId, ExternalScrollId) {
    let pipeline_id = PipelineId(0, 0);
    let num_nodes = tree.nodes.len();
    let parent = if num_nodes > 0 {
        Some(ScrollTreeNodeId {
            index: num_nodes - 1,
        })
    } else {
        None
    };

    let external_id = ExternalScrollId(num_nodes as u64, pipeline_id);
    let scroll_node_id = tree.add_scroll_tree_node(
        parent,
        SpatialTreeNodeInfo::Scroll(ScrollableNodeInfo {
            external_id,
            content_rect: Size2D::new(200.0, 200.0).into(),
            clip_rect: Size2D::new(100.0, 100.0).into(),
            scroll_sensitivity: AxesScrollSensitivity {
                x: ScrollType::Script | ScrollType::InputEvents,
                y: ScrollType::Script | ScrollType::InputEvents,
            },
            touch_action: TouchAction::Auto,
            overscroll: OverscrollPolicy::default(),
            snap: None,
            offset: LayoutVector2D::zero(),
        }),
    );
    (scroll_node_id, external_id)
}

#[test]
fn test_scroll_tree_simple_scroll() {
    let mut scroll_tree = ScrollTree::default();
    let (id, external_id) = add_mock_scroll_node(&mut scroll_tree);

    let (scrolled_id, offset) = scroll_tree
        .scroll_node_or_ancestor(
            external_id,
            ScrollLocation::Delta(LayoutVector2D::new(20.0, 40.0)),
            ScrollType::Script,
        )
        .unwrap();
    let expected_offset = LayoutVector2D::new(20.0, 40.0);
    assert_eq!(scrolled_id, external_id);
    assert_eq!(offset, expected_offset);
    assert_eq!(scroll_tree.get_node(id).offset(), Some(expected_offset));

    let (scrolled_id, offset) = scroll_tree
        .scroll_node_or_ancestor(
            external_id,
            ScrollLocation::Delta(LayoutVector2D::new(-20.0, -40.0)),
            ScrollType::Script,
        )
        .unwrap();
    let expected_offset = LayoutVector2D::new(0.0, 0.0);
    assert_eq!(scrolled_id, external_id);
    assert_eq!(offset, expected_offset);
    assert_eq!(scroll_tree.get_node(id).offset(), Some(expected_offset));

    // Scroll offsets must be positive.
    let result = scroll_tree.scroll_node_or_ancestor(
        external_id,
        ScrollLocation::Delta(LayoutVector2D::new(-20.0, -40.0)),
        ScrollType::Script,
    );
    assert!(result.is_none());
    assert_eq!(
        scroll_tree.get_node(id).offset(),
        Some(LayoutVector2D::new(0.0, 0.0))
    );
}

#[test]
fn test_scroll_tree_simple_scroll_chaining() {
    let mut scroll_tree = ScrollTree::default();

    let pipeline_id = PipelineId(0, 0);
    let (parent_id, parent_external_id) = add_mock_scroll_node(&mut scroll_tree);

    let unscrollable_external_id = ExternalScrollId(100 as u64, pipeline_id);
    let unscrollable_child_id = scroll_tree.add_scroll_tree_node(
        Some(parent_id),
        SpatialTreeNodeInfo::Scroll(ScrollableNodeInfo {
            external_id: unscrollable_external_id,
            content_rect: Size2D::new(100.0, 100.0).into(),
            clip_rect: Size2D::new(100.0, 100.0).into(),
            scroll_sensitivity: AxesScrollSensitivity {
                x: ScrollType::Script | ScrollType::InputEvents,
                y: ScrollType::Script | ScrollType::InputEvents,
            },
            touch_action: TouchAction::Auto,
            overscroll: OverscrollPolicy::default(),
            snap: None,
            offset: LayoutVector2D::zero(),
        }),
    );

    let (scrolled_id, offset) = scroll_tree
        .scroll_node_or_ancestor(
            unscrollable_external_id,
            ScrollLocation::Delta(LayoutVector2D::new(20.0, 40.0)),
            ScrollType::Script,
        )
        .unwrap();
    let expected_offset = LayoutVector2D::new(20.0, 40.0);
    assert_eq!(scrolled_id, parent_external_id);
    assert_eq!(offset, expected_offset);
    assert_eq!(
        scroll_tree.get_node(parent_id).offset(),
        Some(expected_offset)
    );

    let (scrolled_id, offset) = scroll_tree
        .scroll_node_or_ancestor(
            unscrollable_external_id,
            ScrollLocation::Delta(LayoutVector2D::new(10.0, 15.0)),
            ScrollType::Script,
        )
        .unwrap();
    let expected_offset = LayoutVector2D::new(30.0, 55.0);
    assert_eq!(scrolled_id, parent_external_id);
    assert_eq!(offset, expected_offset);
    assert_eq!(
        scroll_tree.get_node(parent_id).offset(),
        Some(expected_offset)
    );
    assert_eq!(
        scroll_tree.get_node(unscrollable_child_id).offset(),
        Some(LayoutVector2D::zero())
    );
}

#[test]
fn test_scroll_tree_chain_when_at_extent() {
    let mut scroll_tree = ScrollTree::default();

    let (parent_id, parent_external_id) = add_mock_scroll_node(&mut scroll_tree);
    let (child_id, child_external_id) = add_mock_scroll_node(&mut scroll_tree);

    let (scrolled_id, offset) = scroll_tree
        .scroll_node_or_ancestor(child_external_id, ScrollLocation::End, ScrollType::Script)
        .unwrap();

    let expected_offset = LayoutVector2D::new(0.0, 100.0);
    assert_eq!(scrolled_id, child_external_id);
    assert_eq!(offset, expected_offset);
    assert_eq!(
        scroll_tree.get_node(child_id).offset(),
        Some(expected_offset)
    );

    // The parent will have scrolled because the child is already at the extent
    // of its scroll area in the y axis.
    let (scrolled_id, offset) = scroll_tree
        .scroll_node_or_ancestor(
            child_external_id,
            ScrollLocation::Delta(LayoutVector2D::new(0.0, 10.0)),
            ScrollType::Script,
        )
        .unwrap();
    let expected_offset = LayoutVector2D::new(0.0, 10.0);
    assert_eq!(scrolled_id, parent_external_id);
    assert_eq!(offset, expected_offset);
    assert_eq!(
        scroll_tree.get_node(parent_id).offset(),
        Some(expected_offset)
    );
}

#[test]
fn test_overscroll_filters_input_after_local_scrolling() {
    let mut tree = ScrollTree::default();
    let (_, parent) = add_mock_scroll_node(&mut tree);
    let (id, child) = add_mock_scroll_node(&mut tree);
    let SpatialTreeNodeInfo::Scroll(info) = &mut tree.get_node_mut(id).info else {
        unreachable!()
    };
    info.overscroll.contain_y = true;
    info.scroll_sensitivity.y |= ScrollType::Touch;
    assert!(matches!(
        tree.scroll_chain(child, ScrollLocation::End, ScrollType::Touch),
        ScrollChainResult::Scrolled(actual, _) if actual == child
    ));
    assert!(matches!(
        tree.scroll_chain(child, ScrollLocation::End, ScrollType::Touch),
        ScrollChainResult::Contained
    ));
    // The child's x offset is already at its starting boundary.
    let delta = ScrollLocation::Delta(LayoutVector2D::new(-20., 30.));
    assert!(matches!(
        tree.scroll_chain(child, delta, ScrollType::InputEvents),
        ScrollChainResult::Propagate(rest) if matches!(
            rest, ScrollLocation::Delta(v) if v == LayoutVector2D::new(-20., 0.)
        )
    ));
    assert_eq!(tree.scroll_offset(parent), Some(LayoutVector2D::zero()));
    // Script-originated movement is not an overscroll boundary action.
    assert!(matches!(
        tree.scroll_chain(child, delta, ScrollType::Script),
        ScrollChainResult::Scrolled(actual, offset)
            if actual == parent && offset == LayoutVector2D::new(0., 30.)
    ));
}

#[test]
fn test_overscroll_chain_accumulates_axis_restrictions() {
    let mut tree = ScrollTree::default();
    let (_, ancestor) = add_mock_scroll_node(&mut tree);
    let mut leaf = ancestor;
    for contain_x in [true, false] {
        let (id, external_id) = add_mock_scroll_node(&mut tree);
        let SpatialTreeNodeInfo::Scroll(info) = &mut tree.get_node_mut(id).info else {
            unreachable!()
        };
        info.content_rect = info.clip_rect;
        info.overscroll = OverscrollPolicy { contain_x, contain_y: !contain_x };
        leaf = external_id;
    }
    let delta = ScrollLocation::Delta(LayoutVector2D::new(20., 30.));
    assert!(matches!(
        tree.scroll_chain(leaf, delta, ScrollType::InputEvents),
        ScrollChainResult::Contained
    ));
    assert_eq!(tree.scroll_offset(ancestor), Some(LayoutVector2D::zero()));
}

#[test]
fn test_scroll_tree_chain_through_overflow_hidden() {
    let mut scroll_tree = ScrollTree::default();

    // Create a tree with a scrollable leaf, but make its `scroll_sensitivity`
    // reflect `overflow: hidden` ie not responsive to non-script scroll events.
    let (parent_id, parent_external_id) = add_mock_scroll_node(&mut scroll_tree);
    let (overflow_hidden_id, overflow_hidden_external_id) = add_mock_scroll_node(&mut scroll_tree);
    let node = scroll_tree.get_node_mut(overflow_hidden_id);

    if let SpatialTreeNodeInfo::Scroll(ref mut scroll_node_info) = node.info {
        scroll_node_info.scroll_sensitivity = AxesScrollSensitivity {
            x: ScrollType::Script,
            y: ScrollType::Script,
        };
    }

    let (scrolled_id, offset) = scroll_tree
        .scroll_node_or_ancestor(
            overflow_hidden_external_id,
            ScrollLocation::Delta(LayoutVector2D::new(20.0, 40.0)),
            ScrollType::InputEvents,
        )
        .unwrap();
    let expected_offset = LayoutVector2D::new(20.0, 40.0);
    assert_eq!(scrolled_id, parent_external_id);
    assert_eq!(offset, expected_offset);
    assert_eq!(
        scroll_tree.get_node(parent_id).offset(),
        Some(expected_offset)
    );
    assert_eq!(
        scroll_tree.get_node(overflow_hidden_id).offset(),
        Some(LayoutVector2D::new(0.0, 0.0))
    );
}

#[test]
fn test_scroll_lookup_survives_growth_reset_and_relayout() {
    let mut tree = ScrollTree::default();
    let mut nodes = Vec::new();
    for _ in 0..64 {
        nodes.push(add_mock_scroll_node(&mut tree));
    }
    let (_, middle) = nodes[32];
    let (leaf, end) = nodes[63];
    let origin = webrender_api::units::LayoutPoint::zero();
    let position = |tree: &ScrollTree| {
        tree.cumulative_node_to_root_transform(leaf)
            .transform_point2d(origin)
            .unwrap()
    };

    assert_eq!(position(&tree), origin);
    let delta = LayoutVector2D::new(12., 24.);
    tree.set_scroll_offset_for_node_with_external_scroll_id(middle, delta, ScrollType::Script);
    assert_eq!(position(&tree), origin - delta);
    // A second lookup shares the index, but adding a frame must invalidate it.
    assert_eq!(tree.scroll_offset(end), Some(LayoutVector2D::zero()));
    let (_, added) = add_mock_scroll_node(&mut tree);
    assert_eq!(tree.scroll_offset(added), Some(LayoutVector2D::zero()));
    assert_eq!(tree.scroll_offset(ExternalScrollId(999, PipelineId(0, 0))), None);

    let old = tree.clone();
    tree.reset_all_scroll_offsets();
    assert_eq!(position(&tree), origin);
    tree.restore_scroll_offsets(Some(&old), &mut Default::default());
    assert_eq!(position(&tree), origin - delta);
    let mut updates = tree.scroll_offsets();
    updates.insert(end, delta);
    tree.set_all_scroll_offsets(&updates);
    assert_eq!(position(&tree), origin - delta - delta);
}

#[test]
fn test_deep_scroll_chain_has_bounded_stack_use() {
    let mut tree = ScrollTree::default();
    let (_, mut leaf) = add_mock_scroll_node(&mut tree);
    for _ in 0..16_384 {
        leaf = add_mock_scroll_node(&mut tree).1;
    }
    assert!(matches!(
        tree.scroll_chain(leaf, ScrollLocation::Start, ScrollType::InputEvents),
        ScrollChainResult::Propagate(ScrollLocation::Start)
    ));
    assert!(matches!(
        tree.scroll_chain(leaf, ScrollLocation::End, ScrollType::InputEvents),
        ScrollChainResult::Scrolled(actual, _) if actual == leaf
    ));
}
