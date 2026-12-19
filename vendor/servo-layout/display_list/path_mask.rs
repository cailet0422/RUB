/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Per-document CSS clip masks. Reuse keys when a clip moves or animates,
//! retire unused keys after replacing the display list, and upload one byte
//! per sample. Ordinary boxes never allocate a mask or an image key.

use std::sync::Arc;

use kurbo::PathEl;
use net_traits::image_cache::ImageCache;
use paint_api::{CrossProcessPaintApi, SerializableImageData};
use servo_base::generic_channel::GenericSharedMemory;
use tiny_skia::{FillRule, Mask, PathBuilder, Transform};
use webrender_api::{self as wr, units::DeviceIntSize};

use super::path_clip::Outline;

const MAX_PER_MASK: usize = 1024 * 1024;
const FRAME_BUDGET: usize = 8 * MAX_PER_MASK;
const MAX_SIDE: f64 = 2048.;
pub(super) const MAX_KEYS: usize = 512;

struct Slot {
    outline: Outline,
    size: DeviceIntSize,
    key: wr::ImageKey,
}

#[derive(Default)]
pub(crate) struct PathMasks {
    slots: Vec<Slot>,
    active: usize,
    pixels: usize,
}

impl PathMasks {
    pub(super) fn resolve(
        &mut self,
        outline: &Outline,
        dpr: f32,
        images: &dyn ImageCache,
        paint: &CrossProcessPaintApi,
    ) -> Option<wr::ImageKey> {
        let remaining = FRAME_BUDGET.saturating_sub(self.pixels + (MAX_KEYS - self.active) * 4096);
        let size = mask_size(outline.bounds, dpr, remaining.min(MAX_PER_MASK))?;
        let same = |slot: &Slot| slot.size == size && slot.outline == *outline;
        // Adjacent identical decorations share the same mask even on their
        // first display. Keep this search independent of the total clip count.
        if let Some(slot) = self.slots[..self.active]
            .iter()
            .rev()
            .take(4)
            .find(|s| same(s))
        {
            return Some(slot.key);
        }
        let count = size.width as usize * size.height as usize;
        if self.active >= MAX_KEYS || count > FRAME_BUDGET - self.pixels {
            return None;
        }
        let slot = self.slots.get(self.active);
        let key = if let Some(slot) = slot.filter(|s| same(s)) {
            slot.key
        } else {
            let bytes = rasterize(outline, size)?;
            let descriptor = wr::ImageDescriptor {
                size,
                stride: None,
                format: wr::ImageFormat::R8,
                offset: 0,
                flags: wr::ImageDescriptorFlags::empty(),
            };
            let data =
                SerializableImageData::Raw(GenericSharedMemory::from_arc_vec(Arc::new(bytes)));
            if let Some(slot) = self.slots.get_mut(self.active) {
                paint.update_image(slot.key, descriptor, data, None);
                slot.size = size;
                slot.outline = outline.clone();
                slot.key
            } else {
                let key = images.get_image_key()?;
                paint.add_image(key, descriptor, data, false);
                self.slots.push(Slot {
                    outline: outline.clone(),
                    size,
                    key,
                });
                key
            }
        };
        self.active += 1;
        self.pixels += count;
        Some(key)
    }

    pub(crate) fn finish(&mut self, paint: &CrossProcessPaintApi) {
        for old in self.slots.drain(self.active..) {
            paint.delete_image(old.key);
        }
        self.active = 0;
        self.pixels = 0;
    }

    pub(crate) fn clear(&mut self, paint: &CrossProcessPaintApi) {
        self.active = 0;
        self.finish(paint);
    }
}

fn mask_size(bounds: kurbo::Rect, dpr: f32, budget: usize) -> Option<DeviceIntSize> {
    let (w, h) = (bounds.width(), bounds.height());
    if !bounds.is_finite() || !dpr.is_finite() || w <= 0. || h <= 0. || dpr <= 0. {
        return None;
    }
    // Scale both axes together. Rounding is accounted for when mapping
    // path coordinates into the mask, so its CSS bounds remain unchanged.
    let s = (dpr as f64).min(MAX_SIDE / w.max(h));
    let (mut x, mut y) = ((w * s).ceil().max(1.), (h * s).ceil().max(1.));
    if x * y > budget as f64 {
        let shrink = (budget as f64 / (x * y)).sqrt();
        x = (x * shrink).floor().max(1.);
        y = (y * shrink).floor().max(1.);
    }
    Some(DeviceIntSize::new(x as i32, y as i32))
}

fn rasterize(outline: &Outline, size: DeviceIntSize) -> Option<Vec<u8>> {
    let b = outline.bounds;
    let x = |v: f64| ((v - b.x0) * size.width as f64 / b.width()) as f32;
    let y = |v: f64| ((v - b.y0) * size.height as f64 / b.height()) as f32;
    let len = outline.path.elements().len();
    let mut builder = PathBuilder::with_capacity(len, len);
    for el in outline.path.iter() {
        match el {
            PathEl::MoveTo(p) => builder.move_to(x(p.x), y(p.y)),
            PathEl::LineTo(p) => builder.line_to(x(p.x), y(p.y)),
            PathEl::QuadTo(a, p) => builder.quad_to(x(a.x), y(a.y), x(p.x), y(p.y)),
            PathEl::CurveTo(a, c, p) => {
                builder.cubic_to(x(a.x), y(a.y), x(c.x), y(c.y), x(p.x), y(p.y))
            }
            PathEl::ClosePath => builder.close(),
        }
    }
    let path = builder.finish()?;
    let rule = if outline.even_odd {
        FillRule::EvenOdd
    } else {
        FillRule::Winding
    };
    let mut mask = Mask::new(size.width as u32, size.height as u32)?;
    mask.fill_path(&path, rule, true, Transform::identity());
    Some(mask.take())
}
