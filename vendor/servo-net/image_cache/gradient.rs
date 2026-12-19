/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Alpha-only generated masks share asynchronous raster notifications, image
// keys and pipeline cleanup with SVG. No resource loads or synchronous key IPC.
use std::sync::Arc;

use malloc_size_of_derive::MallocSizeOf;
use net_traits::image_cache::{MaskGradient, MaskGradientShape, PendingImageId};
use pixels::{CorsStatus, ImageFrame, ImageMetadata, PixelFormat, RasterImage};
use webrender_api::ImageKey;

use super::{ImageCacheImpl, PendingKey, RasterizationTask};

#[derive(Default, MallocSizeOf)]
pub(super) struct GradientCache {
    entries: Vec<(MaskGradient, PendingImageId)>,
    samples: usize,
}

impl ImageCacheImpl {
    pub(super) fn resolve_gradient_mask(
        &self,
        gradient: MaskGradient,
    ) -> Option<(PendingImageId, Option<ImageKey>)> {
        let count = sample_count(&gradient)?;
        let size = gradient.size;
        let mut store = self.store.lock();
        if let Some((_, id)) = store.gradients.entries.iter().find(|(g, _)| g == &gradient) {
            let task = store.rasterized_vector_images.get(&(*id, size))?;
            return Some((*id, task.result.as_ref().and_then(|raster| raster.id)));
        }
        // Keep all admitted keys alive while a display list may reference them.
        // Count pending work as soon as it is queued to bound worker backlog.
        if store.gradients.entries.len() >= 128 || store.gradients.samples + count > 4 * 1024 * 1024
        {
            return None;
        }
        let id = store.pending_loads.keygen.next();
        store.gradients.samples += count;
        store.gradients.entries.push((gradient.clone(), id));
        store.rasterized_vector_images.insert(
            (id, size),
            RasterizationTask {
                gradient: true,
                ..Default::default()
            },
        );
        drop(store);
        let store = self.store.clone();
        self.thread_pool.spawn(move || {
            let image = rasterize(&gradient);
            let mut store = store.lock();
            if store.rasterized_vector_images.contains_key(&(id, size)) {
                store.load_image_with_keycache(PendingKey::Svg((id, image, size)));
            }
        });
        Some((id, None))
    }
}

fn sample_count(gradient: &MaskGradient) -> Option<usize> {
    let size = gradient.size;
    if !(1..=2048).contains(&size.width)
        || !(1..=2048).contains(&size.height)
        || !(2..=64).contains(&gradient.stops.len())
    {
        return None;
    }
    let count = size.width as usize * size.height as usize;
    if count > 512 * 512 {
        return None;
    }
    match gradient.shape {
        MaskGradientShape::Linear { x, y } => {
            if !x.is_finite() || !y.is_finite() {
                return None;
            }
        }
        MaskGradientShape::Radial { cx, cy, rx, ry } => {
            if !cx.is_finite()
                || !cy.is_finite()
                || !rx.is_finite()
                || !ry.is_finite()
                || rx <= 0.0
                || ry <= 0.0
            {
                return None;
            }
        }
    }
    let mut previous = f32::NEG_INFINITY;
    for &(position, alpha) in &gradient.stops {
        if !position.is_finite() || !alpha.is_finite() || position < previous {
            return None;
        }
        previous = position;
    }
    Some(count)
}

// Resolve a sample against ordered CSS stops. At a discontinuity, the
// upper-bound search selects the last color at that exact position.
fn alpha(gradient: &MaskGradient, mut t: f32) -> u8 {
    let stops = &gradient.stops;
    let (start, first) = stops[0];
    let (end, last) = stops[stops.len() - 1];
    if gradient.repeating {
        let period = end - start;
        if period > 0.0 && period.is_finite() {
            t = start + (t - start).rem_euclid(period);
        }
    }
    let value = match stops.partition_point(|&(pos, _)| pos <= t) {
        0 => first,
        i if i == stops.len() => last,
        i => {
            let (left, a) = stops[i - 1];
            let (right, b) = stops[i];
            a + (b - a) * ((t - left) / (right - left))
        }
    };
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn rasterize(gradient: &MaskGradient) -> RasterImage {
    // Validated by sample_count before admission.
    let width = gradient.size.width as u32;
    let height = gradient.size.height as u32;
    let mut bytes = Vec::with_capacity(width as usize * height as usize);
    for row in 0..height {
        let v = (row as f32 + 0.5) / height as f32;
        for column in 0..width {
            let u = (column as f32 + 0.5) / width as f32;
            let t = match gradient.shape {
                MaskGradientShape::Linear { x, y } => 0.5 + (u - 0.5) * x + (v - 0.5) * y,
                MaskGradientShape::Radial { cx, cy, rx, ry } => {
                    let x = (u - cx) / rx;
                    let y = (v - cy) / ry;
                    (x * x + y * y).sqrt()
                }
            };
            bytes.push(alpha(gradient, t));
        }
    }
    RasterImage {
        metadata: ImageMetadata { width, height },
        format: PixelFormat::K8,
        frames: vec![ImageFrame {
            delay: None,
            byte_range: 0..bytes.len(),
            width,
            height,
        }],
        bytes: Arc::new(bytes),
        id: None,
        cors_status: CorsStatus::Safe,
        load_time: None,
        is_opaque: false,
        loop_count: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use webrender_api::units::DeviceIntSize;

    fn ramp() -> MaskGradient {
        MaskGradient {
            shape: MaskGradientShape::Linear { x: 1., y: 0. },
            size: DeviceIntSize::new(3, 1),
            stops: vec![(0.2, 1.), (0.8, 0.)],
            repeating: false,
        }
    }

    #[test]
    fn opacity_and_coordinates() {
        let mut g = ramp();
        assert_eq!(sample_count(&g), Some(3));
        assert_eq!(&**rasterize(&g).bytes, &[255, 128, 0]);
        g.shape = MaskGradientShape::Linear { x: -1., y: 0. };
        assert_eq!(&**rasterize(&g).bytes, &[0, 128, 255]);
        g.shape = MaskGradientShape::Radial {
            cx: 0.5,
            cy: 0.5,
            rx: 0.25,
            ry: 0.5,
        };
        assert_eq!(&**rasterize(&g).bytes, &[0, 255, 0]);
        g.stops = vec![(0., 0.), (0.5, 0.), (0.5, 1.), (1., 1.)];
        assert_eq!(alpha(&g, 0.5), 255);
        assert_eq!(alpha(&g, 0.49), 0);
        g.repeating = true;
        assert_eq!(alpha(&g, -0.25), 255);
        assert_eq!(alpha(&g, 1.25), 0);
    }

    #[test]
    fn rejects_invalid_dimensions_and_stops() {
        let mut g = ramp();
        for (w, h) in [
            (0, 1),
            (1, -10),
            (513, 512),
            (2049, 1),
            (i32::MAX, i32::MAX),
        ] {
            g.size = DeviceIntSize::new(w, h);
            assert!(sample_count(&g).is_none());
        }
        g.size = DeviceIntSize::new(512, 512);
        assert_eq!(sample_count(&g), Some(262144));
        g.stops[1].0 = f32::INFINITY;
        assert!(sample_count(&g).is_none());
        g.stops[1].0 = -1.;
        assert!(sample_count(&g).is_none());
        g.stops = vec![(0., 0.); 65];
        assert!(sample_count(&g).is_none());
        g.stops.clear();
        assert!(sample_count(&g).is_none());
        g = ramp();
        g.shape = MaskGradientShape::Radial {
            cx: 0.,
            cy: f32::NAN,
            rx: 1.,
            ry: 1.,
        };
        assert!(sample_count(&g).is_none());
        g.shape = MaskGradientShape::Radial {
            cx: 0.,
            cy: 0.,
            rx: 0.,
            ry: 1.,
        };
        assert!(sample_count(&g).is_none());
    }
}
