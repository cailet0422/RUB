/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Taffy lays columns on x and rows on y. Give it a coordinate system
//! where x points right or down, and y always advances from block-start.
//! Taffy handles reversed column order itself, including RTL grids.

use app_units::Au;
use style::logical_geometry::WritingMode;
use taffy::{Direction, Rect, Size};

use crate::geom::{PhysicalPoint, PhysicalRect, PhysicalSides, PhysicalSize};

#[derive(Clone, Copy)]
pub(super) struct GridAxes(pub(super) WritingMode);

impl GridAxes {
    #[inline]
    pub(super) fn direction(self) -> Direction {
        let forward = if self.0.is_vertical() {
            self.0.is_inline_tb()
        } else {
            self.0.is_bidi_ltr()
        };
        if forward {
            Direction::Ltr
        } else {
            Direction::Rtl
        }
    }

    /// Whether the start line is at the physical right or bottom edge.
    #[inline]
    pub(super) fn reversed(self, axis: taffy::AbstractAxis) -> bool {
        match axis {
            taffy::AbstractAxis::Inline => self.direction() == Direction::Rtl,
            taffy::AbstractAxis::Block => self.0.is_vertical_rl(),
        }
    }

    #[inline]
    pub(super) fn size<T>(self, size: Size<T>) -> Size<T> {
        if self.0.is_horizontal() {
            return size;
        }
        Size {
            width: size.height,
            height: size.width,
        }
    }

    #[inline]
    pub(super) fn sides<T>(self, sides: Rect<T>) -> Rect<T> {
        if self.0.is_horizontal() {
            return sides;
        }
        let (top, bottom) = if self.0.is_vertical_rl() {
            (sides.right, sides.left)
        } else {
            (sides.left, sides.right)
        };
        Rect {
            left: sides.top,
            right: sides.bottom,
            top,
            bottom,
        }
    }

    #[inline]
    pub(super) fn offsets<T>(self, sides: PhysicalSides<T>) -> Rect<T> {
        self.sides(Rect {
            left: sides.left,
            right: sides.right,
            top: sides.top,
            bottom: sides.bottom,
        })
    }

    #[inline]
    pub(super) fn physical_sides<T>(self, sides: Rect<T>) -> PhysicalSides<T> {
        if self.0.is_horizontal() {
            return PhysicalSides::new(sides.top, sides.right, sides.bottom, sides.left);
        }
        let (right, left) = if self.0.is_vertical_rl() {
            (sides.top, sides.bottom)
        } else {
            (sides.bottom, sides.top)
        };
        PhysicalSides::new(sides.left, right, sides.right, left)
    }

    /// Convert an area relative to the grid content box. In vertical-rl
    /// the origin needs to reflect both the position and the item's extent.
    #[inline]
    pub(super) fn physical_rect(self, rect: PhysicalRect<Au>, block_size: Au) -> PhysicalRect<Au> {
        if self.0.is_horizontal() {
            return rect;
        }
        let left = if self.0.is_vertical_rl() {
            block_size - rect.origin.y - rect.size.height
        } else {
            rect.origin.y
        };
        PhysicalRect::new(
            PhysicalPoint::new(left, rect.origin.x),
            PhysicalSize::new(rect.size.height, rect.size.width),
        )
    }
}
