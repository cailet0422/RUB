/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// https://drafts.fxtf.org/css-masking-1/#the-mask-image
use app_units::Au;
use style::computed_values::mask_clip::single_value::T as Clip;
use style::computed_values::mask_origin::single_value::T as Origin;
use style::values::computed::image::Image;
use style::values::specified::svg::MaskMode;
use webrender_api::{self as wr, units};

use super::{
    BuilderForBoxFragment, DisplayListBuilder, StackingContext, StackingContextFragments,
    background,
};
use crate::replaced::NaturalSizes;
use crate::style_ext::ComputedValuesExt;

impl DisplayListBuilder<'_> {
    /// Attach a single image mask to the element's group, including its
    /// descendants. Mask alpha does not modify the CSS hit-test geometry.
    pub(super) fn css_mask_clip(
        &mut self,
        context: &StackingContext,
        spatial_id: wr::SpatialId,
        parent: Option<wr::ClipChainId>,
    ) -> Option<wr::ClipChainId> {
        let StackingContextFragments::Fragment(fragment) = &context.fragment else {
            return parent;
        };
        if !fragment.style().has_css_image_mask() {
            return parent;
        }
        let fragment = fragment.with_style();
        let bounds = BuilderForBoxFragment::new(&fragment, context.containing_block_origin);
        let svg = fragment.style().get_svg();
        if matches!(svg.mask_mode.0.first(), Some(MaskMode::Luminance)) {
            // The compositor can currently sample only the alpha channel.
            return parent;
        }

        let Some((mask, area)) = self.image_mask(&bounds) else {
            // The mask is transparent until its anonymous image request and
            // SVG rasterization succeed. Never expose an unmasked rectangle.
            let empty = self
                .wr()
                .define_clip_rect(spatial_id, units::LayoutRect::zero());
            return Some(self.wr().define_clip_chain(parent, [empty]));
        };
        let clip = self.wr().define_clip_rect(spatial_id, area);
        let image = self
            .wr()
            .define_clip_image_mask(spatial_id, mask, &[], wr::FillRule::Nonzero);
        Some(self.wr().define_clip_chain(parent, [clip, image]))
    }

    fn image_mask(
        &mut self,
        bounds: &BuilderForBoxFragment<'_>,
    ) -> Option<(wr::ImageMask, units::LayoutRect)> {
        let svg = bounds.fragment.style().get_svg();
        let layer = svg.mask_image.0.first()?;
        let area = match svg.mask_origin.0.first()? {
            Origin::ContentBox => *bounds.content_rect(),
            Origin::PaddingBox => *bounds.padding_rect(),
            Origin::BorderBox => bounds.border_rect,
        };
        let clip = match svg.mask_clip.0.first()? {
            Clip::ContentBox => *bounds.content_rect(),
            Clip::PaddingBox => *bounds.padding_rect(),
            _ => bounds.border_rect,
        };
        if area.is_empty() || clip.is_empty() {
            return None;
        }
        let node = bounds.fragment.base.tag?.node;
        let (source, sizes) = match layer {
            Image::Url(url) => {
                let url = url.url()?;
                if url.fragment().is_some() {
                    return None;
                }
                let image = self.image_resolver.mask_image(node, url.clone().into())?;
                let intrinsic = image.metadata();
                if intrinsic.width == 0 || intrinsic.height == 0 {
                    return None;
                }
                let sizes = NaturalSizes::from_width_and_height(
                    intrinsic.width as f32, intrinsic.height as f32,
                );
                (Some(image), sizes)
            },
            Image::Gradient(_) => (None, NaturalSizes::empty()),
            _ => return None,
        };
        let tile = background::tile_size(area, sizes, svg.mask_size.0.first()?);
        if !tile.width.is_finite()
            || !tile.height.is_finite()
            || tile.width <= 0.
            || tile.height <= 0.
        {
            return None;
        }
        let offset = |length: &style::values::computed::LengthPercentage, free: f32| {
            length.to_used_value(Au::from_f32_px(free)).to_f32_px()
        };
        let x = offset(svg.mask_position_x.0.first()?, area.width() - tile.width);
        let y = offset(svg.mask_position_y.0.first()?, area.height() - tile.height);
        let rect = units::LayoutRect::from_origin_and_size(
            area.min + units::LayoutVector2D::new(x, y),
            tile,
        );
        if !rect.intersects(&clip) {
            return None;
        }
        // Keep the aspect ratio at high DPR and bound each vector raster
        // to at most 2048² pixels. Sampling still uses the CSS tile rect.
        if !rect.min.x.is_finite()
            || !rect.min.y.is_finite()
            || !rect.max.x.is_finite()
            || !rect.max.y.is_finite()
        {
            return None;
        }
        let scale = self
            .device_pixel_ratio
            .get()
            .min(2048.0 / tile.width.max(tile.height));
        let size = units::DeviceIntSize::new(
            (tile.width * scale).round().max(1.) as i32,
            (tile.height * scale).round().max(1.) as i32,
        );
        if let Image::Gradient(gradient) = layer {
            let mask = super::gradient::mask_gradient(
                bounds.fragment.style(), gradient, tile, size,
            )?;
            let size = mask.size;
            let (id, key) = self.image_resolver.image_cache.gradient_mask(mask)?;
            if let Some(image) = key {
                return Some((wr::ImageMask { image, rect }, clip));
            }
            self.image_resolver.pending_rasterization_images.lock().push(
                layout_api::PendingRasterizationImage { id, node: node.into(), size },
            );
            return None;
        }
        let image = source?;
        let size = match &image {
            net_traits::image_cache::Image::Vector(vector) => {
                self.image_resolver.image_cache.mask_raster_size(vector.id, size)?
            },
            _ => size,
        };
        let key = self
            .image_resolver
            .image_key_from_cached_image(&image, size, Some(node))?;
        Some((wr::ImageMask { image: key, rect }, clip))
    }
}
