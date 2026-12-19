/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::cell::Cell;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use euclid::default::{Point2D, Rect, Size2D, Transform2D};
use kurbo::Shape;
use malloc_size_of::{MallocConditionalSizeOf, MallocSizeOf};
use paint_api::SerializableImageData;
use pixels::{Snapshot, SnapshotAlphaMode, SnapshotPixelFormat};
use profile_traits::mem::ReportKind;
use servo_base::generic_channel::GenericSharedMemory;
use servo_canvas_traits::canvas::{
    CompositionOptions, CompositionOrBlending, CompositionStyle, FillOrStrokeStyle, FillRule,
    LineOptions, Path, TextRun,
};
use servo_config::pref;
use vello_cpu::{CompositeMode, RasterizerSettings, RenderSettings, kurbo, peniko};
use webrender_api::{ImageDescriptor, ImageDescriptorFlags};

use crate::backend::{CanvasStoreSizesPerType, Convert, GenericDrawTarget};
use crate::canvas_data::Filter;
use crate::peniko_conversions::with_canvas_font;

#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    /// Transparent. The next draw may reuse the previous allocation.
    Blank,
    /// An unclipped opaque background, before any smaller updates.
    Solid(peniko::Color),
    /// Pending commands either replace the old pixels or draw on top of them.
    Drawing(CompositeMode),
    /// The pixmap holds the current canvas contents.
    Rendered,
}

// WebRender accepts immutable shared bytes. Publish the current pixels
// directly and detach on the next partial write, if readers still exist.
#[derive(Default)]
enum Backing {
    #[default]
    Empty,
    Writable(vello_cpu::Pixmap),
    Shared(Arc<Vec<u8>>),
}

impl Backing {
    fn writable(&mut self, size: Size2D<u16>) -> &mut vello_cpu::Pixmap {
        if let Self::Writable(pixmap) = self {
            return pixmap;
        }
        let bytes = if let Self::Shared(bytes) = std::mem::take(self) {
            Arc::unwrap_or_clone(bytes)
        } else {
            // Zeroed bytes let sparse writes leave untouched pages uncommitted.
            vec![0u8; size.to_usize().area() * 4]
        };
        *self = Self::Writable(vello_cpu::Pixmap::from_parts(
            bytemuck::cast_vec(bytes),
            size.width,
            size.height,
        ));
        let Self::Writable(pixmap) = self else {
            unreachable!()
        };
        pixmap
    }

    fn publish(&mut self) -> Arc<Vec<u8>> {
        let bytes = match std::mem::take(self) {
            Self::Writable(pixmap) => Arc::new(bytemuck::cast_vec(pixmap.take())),
            Self::Shared(bytes) => bytes,
            Self::Empty => unreachable!("a rendered canvas has pixels"),
        };
        *self = Self::Shared(Arc::clone(&bytes));
        bytes
    }
}

pub(crate) struct VelloCPUDrawTarget {
    size: Size2D<u16>,
    state: State,
    // Blank canvases need neither a backing buffer nor a Vello worker pool.
    // Direct pixel transfers only need the backing buffer.
    backing: Backing,
    rasterizer: RasterizerSlot,
    resources: vello_cpu::Resources,
}

// Each multithreaded RenderContext owns a Rayon pool. The canvas thread
// serializes rendering, so keep just one idle context between flushes. There
// is no strong thread-local reference keeping workers alive after the last
// participating canvas goes away. Pixels and glyph resources stay per canvas.
#[derive(Default)]
struct IdleRasterizer(Cell<Option<Box<Rasterizer>>>);

impl IdleRasterizer {
    fn local() -> Rc<Self> {
        thread_local! {
            static IDLE: Cell<Weak<IdleRasterizer>> = const { Cell::new(Weak::new()) };
        }
        IDLE.with(|slot| {
            let idle = slot.take().upgrade().unwrap_or_default();
            slot.set(Rc::downgrade(&idle));
            idle
        })
    }

    fn take(&self, size: Size2D<u16>, num_threads: u16) -> Box<Rasterizer> {
        if let Some(mut rasterizer) = self.0.take() {
            debug_assert!(rasterizer.clips.is_empty());
            if rasterizer.ctx.width() != size.width || rasterizer.ctx.height() != size.height {
                rasterizer.ctx.reset_and_resize(size.width, size.height);
            }
            return rasterizer;
        }
        Box::new(Rasterizer::new(size, num_threads))
    }
}

struct Rasterizer {
    // Each command establishes its own transform, paint and stroke. Restore
    // the identity paint transform and nonzero fill rule after use.
    ctx: vello_cpu::RenderContext,
    clips: Vec<(Path, kurbo::Affine, peniko::Fill)>,
}

impl Rasterizer {
    fn new(size: Size2D<u16>, num_threads: u16) -> Self {
        let settings = RenderSettings {
            num_threads,
            ..Default::default()
        };
        Self {
            ctx: vello_cpu::RenderContext::new_with(size.width, size.height, settings),
            clips: Vec::new(),
        }
    }

    fn with_composition(
        &mut self,
        composition_operation: CompositionOrBlending,
        f: impl FnOnce(&mut Self),
    ) {
        // Fast-path for default and most common composition operation
        if composition_operation == CompositionOrBlending::Composition(CompositionStyle::SourceOver)
        {
            f(self);
            return;
        }
        self.ctx.push_blend_layer(composition_operation.convert());
        f(self);
        self.ctx.pop_layer();
    }

    fn ignore_clips(&mut self, f: impl FnOnce(&mut Self)) {
        // pop all clip layers
        for _ in &self.clips {
            self.ctx.pop_layer();
        }
        f(self);
        // push all clip layers back
        for (path, affine, fill) in &self.clips {
            self.ctx.set_transform(*affine);
            self.ctx.set_fill_rule(*fill);
            self.ctx.push_clip_layer(&path.0);
        }
        self.ctx.set_fill_rule(peniko::Fill::NonZero);
    }
}

#[derive(Default)]
struct RasterizerSlot {
    active: Option<Box<Rasterizer>>,
    idle: Option<Rc<IdleRasterizer>>,
}

impl RasterizerSlot {
    fn get(&mut self, size: Size2D<u16>) -> &mut Rasterizer {
        self.active.get_or_insert_with(|| {
            let workers = worker_thread_count(&size);
            if workers == 0 {
                return Box::new(Rasterizer::new(size, 0));
            }
            self.idle
                .get_or_insert_with(IdleRasterizer::local)
                .take(size, workers)
        })
    }

    fn finish(&mut self, render: impl FnOnce(&mut Rasterizer)) {
        let rasterizer = self.active.as_mut().expect("pending canvas commands");
        rasterizer.ignore_clips(|target| {
            render(target);
            target.ctx.reset();
        });
        // Open clip layers have just been restored. Keep their context
        // exclusive to the original canvas until the clip stack is empty.
        if let Some(idle) = &self.idle && rasterizer.clips.is_empty() {
            idle.0.set(self.active.take());
        }
    }
}

impl VelloCPUDrawTarget {
    fn ensure_drawing(&mut self) -> (&mut Rasterizer, &mut vello_cpu::Resources) {
        let rasterizer = self.rasterizer.get(self.size);
        self.state = match self.state {
            State::Drawing(_) => self.state,
            State::Blank => State::Drawing(CompositeMode::Replace),
            State::Solid(color) => {
                // Replay an opaque background as geometry without materializing
                // a separate full canvas. Any active clip came after this fill.
                let size = self.size;
                rasterizer.ignore_clips(|target| {
                    target.ctx.set_transform(kurbo::Affine::IDENTITY);
                    target.ctx.set_paint(color);
                    target.ctx.fill_rect(&kurbo::Rect::new(
                        0.0,
                        0.0,
                        f64::from(size.width),
                        f64::from(size.height),
                    ));
                });
                State::Drawing(CompositeMode::Replace)
            },
            // Vello initializes raster strips from the destination, without
            // cloning and painting the entire previous frame.
            State::Rendered => State::Drawing(CompositeMode::SrcOver),
        };
        (rasterizer, &mut self.resources)
    }

    fn pixmap(&mut self) -> &mut vello_cpu::Pixmap {
        // A partial putImageData after a full clear must not expose old pixels.
        // A normal clear/draw sequence instead reuses the allocation in Replace mode.
        if self.state == State::Blank {
            self.backing = Backing::Empty;
        }
        let pixmap = self.backing.writable(self.size);
        if let State::Solid(color) = self.state {
            // A partial putImageData requires writable pixels outside the patch.
            pixmap.data_mut().fill(color.premultiply().to_rgba8());
        } else if let State::Drawing(composite_mode) = self.state {
            self.rasterizer.finish(|target| {
                target.ctx.flush();
                target.ctx.render_with(
                    &mut *pixmap,
                    &mut self.resources,
                    RasterizerSettings {
                        composite_mode,
                        ..Default::default()
                    },
                );
            });
        }
        self.state = State::Rendered;
        pixmap
    }

    fn size(&self) -> Size2D<u32> {
        self.size.cast()
    }

    fn replace_contents(&mut self, state: State) {
        if matches!(self.state, State::Drawing(_)) {
            self.rasterizer.finish(|_| {});
        }
        // Neither a clear nor a complete replacement needs the old contents.
        if matches!(self.backing, Backing::Shared(_)) {
            self.backing = Backing::Empty;
        }
        self.state = state;
    }

    fn solid_pixels(color: peniko::Color, size: Size2D<u32>) -> Vec<u8> {
        bytemuck::cast_vec(vec![color.premultiply().to_rgba8(); size.to_usize().area()])
    }

    fn has_clip(&self) -> bool {
        self.rasterizer.active.as_ref().is_some_and(|r| !r.clips.is_empty())
    }

    // A small pixel-aligned update after a read or present need not schedule
    // a full raster pass. Keep queued draws and larger fills together in
    // Vello so it can still batch them and cull obscured geometry.
    fn try_write_rect(
        &mut self,
        rect: &Rect<f32>,
        transform: Transform2D<f64>,
        color: impl FnOnce() -> peniko::color::PremulRgba8,
    ) -> bool {
        const MAX_PIXELS: f64 = 64.0 * 64.0;
        if self.state != State::Rendered || self.has_clip() || transform != Transform2D::identity() {
            return false;
        }
        let rect: Rect<f64> = rect.cast();
        if !rect.is_finite() || rect.is_empty() || rect.round() != rect {
            return false;
        }
        let viewport = Rect::from_size(self.size.cast());
        let Some(rect) = rect.intersection(&viewport) else {
            return true;
        };
        if rect.area() > MAX_PIXELS {
            return false;
        }
        let rect = rect.to_usize();
        let color = color();
        let stride = usize::from(self.size.width);
        let pixels = self.backing.writable(self.size).data_mut();
        for y in rect.min_y()..rect.max_y() {
            let start = y * stride + rect.min_x();
            pixels[start..start + rect.size.width].fill(color);
        }
        true
    }

    fn covers_viewport(&self, rect: &Rect<f32>, transform: Transform2D<f64>) -> bool {
        // A clip can have holes, and a rotated or skewed rectangle can miss
        // corners even if its bounding box covers the entire viewport.
        if self.has_clip() ||
            transform.m12 != 0.0 ||
            transform.m21 != 0.0
        {
            return false;
        }
        let viewport: Rect<f64> = Rect::from_size(self.get_size().cast());
        transform
            .outer_transformed_rect(&rect.cast())
            .contains_rect(&viewport)
    }
}

fn worker_thread_count(size: &Size2D<u16>) -> u16 {
    // Synchronizing worker queues cost more than rasterizing small targets
    // in the 640x480 fill benchmark. Keep parallel drawing for larger scenes.
    const SMALL_CANVAS_SIZE: u32 = 512 * 1024;
    // For small sizes single-threaded is better.
    if u32::from(size.width) * u32::from(size.height) < SMALL_CANVAS_SIZE {
        0
    } else {
        // The fallback `3` is the default value from `prefs.rs`
        pref!(thread_pool_canvas_workers).try_into().unwrap_or(3)
    }
}

impl GenericDrawTarget for VelloCPUDrawTarget {
    type SourceSurface = Arc<vello_cpu::Pixmap>;

    fn new(size: Size2D<u32>) -> Self {
        Self {
            size: size.cast(),
            state: State::Blank,
            backing: Backing::Empty,
            rasterizer: RasterizerSlot::default(),
            resources: vello_cpu::Resources::new(),
        }
    }

    fn canvas_store_sizes(
        &self,
        ops: &mut malloc_size_of::MallocSizeOfOps,
    ) -> Option<Vec<CanvasStoreSizesPerType>> {
        Some(vec![CanvasStoreSizesPerType {
            name: "backing-buffer",
            size: match &self.backing {
                Backing::Empty => 0,
                Backing::Writable(pixmap) => pixmap.size_of(ops),
                Backing::Shared(bytes) => bytes.conditional_size_of(ops),
            },
            kind: ReportKind::ExplicitJemallocHeapSize,
        }])
    }

    fn clear_rect(&mut self, rect: &Rect<f32>, transform: Transform2D<f64>) {
        if self.state == State::Blank {
            return;
        }
        if self.covers_viewport(rect, transform) {
            self.replace_contents(State::Blank);
            return;
        }
        if self.try_write_rect(rect, transform, || peniko::color::PremulRgba8::from_u32(0)) {
            return;
        }
        let (rasterizer, _) = self.ensure_drawing();
        let transform_before_clear = *rasterizer.ctx.transform();
        let fill_before_clear = *rasterizer.ctx.fill_rule();
        // A clip layer isolates its contents. To erase previously drawn pixels,
        // apply the same paths as masks on the underlying scene for this command.
        rasterizer.ignore_clips(|target| {
            for (path, affine, fill) in &target.clips {
                target.ctx.set_transform(*affine);
                target.ctx.set_fill_rule(*fill);
                target.ctx.push_clip_path(&path.0);
            }
            target.ctx.set_fill_rule(peniko::Fill::NonZero);
            target.ctx.set_transform(transform.cast().into());
            let rect: kurbo::Rect = rect.cast().into();
            target.ctx.push_layer(
                Some(&rect.to_path(0.1)),
                Some(peniko::Compose::Clear.into()),
                None,
                None,
                None,
            );
            target.ctx.pop_layer();
            for _ in &target.clips {
                target.ctx.pop_clip_path();
            }
        });
        rasterizer.ctx.set_transform(transform_before_clear);
        rasterizer.ctx.set_fill_rule(fill_before_clear);
    }

    fn copy_surface(
        &mut self,
        mut surface: Self::SourceSurface,
        source: Rect<i32>,
        destination: Point2D<i32>,
    ) {
        let canvas = Rect::from_size(self.size().to_i32());
        // putImageData ignores clipping. When the transfer owns a complete
        // replacement, discard pending draws and adopt the converted pixels.
        if source == canvas &&
            destination == canvas.origin &&
            surface.width() == self.size.width &&
            surface.height() == self.size.height
        {
            surface = match Arc::try_unwrap(surface) {
                Ok(replacement) => {
                    self.replace_contents(State::Rendered);
                    self.backing = Backing::Writable(replacement);
                    return;
                },
                Err(shared) => shared,
            };
        }
        let Some(dest) = Rect::new(destination, source.size).intersection(&canvas) else {
            return;
        };
        let source_origin = source.origin + (dest.origin - destination);
        pixels::copy_rgba8_image(
            Size2D::new(surface.width(), surface.height()).cast(),
            Rect::new(source_origin, dest.size).to_u32(),
            surface.data_as_u8_slice(),
            self.size(),
            dest.to_u32(),
            self.pixmap().data_as_u8_slice_mut(),
        );
    }

    fn create_similar_draw_target(&self, size: &Size2D<i32>) -> Self {
        Self::new(size.cast())
    }

    fn draw_surface(
        &mut self,
        mut surface: Self::SourceSurface,
        dest: Rect<f64>,
        source: Rect<f64>,
        filter: Filter,
        composition_options: CompositionOptions,
        transform: Transform2D<f64>,
    ) {
        let (rasterizer, _) = self.ensure_drawing();
        let scale_up = dest.size.width > source.size.width || dest.size.height > source.size.height;
        if composition_options.alpha != 1.0 {
            // The temporary shadow may have shared the original pixels.
            Arc::make_mut(&mut surface).multiply_alpha((composition_options.alpha * 255.0) as u8);
        }
        rasterizer.with_composition(composition_options.composition_operation, move |self_| {
            self_.ctx.set_transform(transform.cast().into());
            self_.ctx.set_paint(vello_cpu::Image {
                image: vello_cpu::ImageSource::Pixmap(surface),
                sampler: peniko::ImageSampler {
                    x_extend: peniko::Extend::Pad,
                    y_extend: peniko::Extend::Pad,
                    // we should only do bicubic when scaling up
                    quality: if scale_up {
                        filter.convert()
                    } else {
                        peniko::ImageQuality::Low
                    },
                    alpha: 1.0,
                },
            });
            self_.ctx.set_paint_transform(
                kurbo::Affine::translate((dest.origin.x, dest.origin.y)).pre_scale_non_uniform(
                    dest.size.width / source.size.width,
                    dest.size.height / source.size.height,
                ),
            );
            self_.ctx.fill_rect(&dest.into());
            self_.ctx.reset_paint_transform();
        })
    }

    fn fill(
        &mut self,
        path: &Path,
        fill_rule: FillRule,
        style: FillOrStrokeStyle,
        composition_options: CompositionOptions,
        transform: Transform2D<f64>,
    ) {
        let (rasterizer, _) = self.ensure_drawing();
        rasterizer.with_composition(composition_options.composition_operation, |self_| {
            self_.ctx.set_transform(transform.cast().into());
            self_.ctx.set_fill_rule(fill_rule.convert());
            self_.ctx.set_paint(paint(style, composition_options.alpha));
            self_.ctx.fill_path(&path.0);
        });
        rasterizer.ctx.set_fill_rule(peniko::Fill::NonZero);
    }

    fn fill_text(
        &mut self,
        text_runs: Vec<TextRun>,
        style: FillOrStrokeStyle,
        composition_options: CompositionOptions,
        transform: Transform2D<f64>,
    ) {
        let (rasterizer, resources) = self.ensure_drawing();
        rasterizer
            .ctx
            .set_paint(paint(style, composition_options.alpha));
        rasterizer.ctx.set_transform(transform.cast().into());
        rasterizer.with_composition(composition_options.composition_operation, |self_| {
            for text_run in text_runs.iter() {
                with_canvas_font(&text_run.font, |font| {
                    self_
                        .ctx
                        .glyph_run(resources, font)
                        .font_size(text_run.pt_size)
                        .fill_glyphs(text_run.glyphs_and_positions.iter().map(
                            |glyph_and_position| vello_cpu::Glyph {
                                id: glyph_and_position.id,
                                x: glyph_and_position.point.x,
                                y: glyph_and_position.point.y,
                            },
                        ));
                });
            }
        })
    }

    fn fill_rect(
        &mut self,
        rect: &Rect<f32>,
        style: FillOrStrokeStyle,
        composition_options: CompositionOptions,
        transform: Transform2D<f64>,
    ) {
        // Only an opaque source-over fill without any clip can discard every
        // previous pixel. Delay rasterization until a later non-uniform draw.
        if composition_options.alpha == 1.0 &&
            composition_options.composition_operation == CompositionOrBlending::default() &&
            let FillOrStrokeStyle::Color(color) = &style &&
            color.alpha == 1.0
        {
            if self.covers_viewport(rect, transform) {
                self.replace_contents(State::Solid((*color).convert()));
                return;
            }
            if self.try_write_rect(rect, transform, || {
                let solid: peniko::Color = (*color).convert();
                solid.premultiply().to_rgba8()
            }) {
                return;
            }
        }
        let (rasterizer, _) = self.ensure_drawing();
        rasterizer.with_composition(composition_options.composition_operation, |self_| {
            self_.ctx.set_transform(transform.cast().into());
            self_.ctx.set_paint(paint(style, composition_options.alpha));
            self_.ctx.fill_rect(&rect.cast().into());
        })
    }

    fn get_size(&self) -> Size2D<i32> {
        self.size().cast()
    }

    fn pop_clip(&mut self) {
        if let Some(rasterizer) = &mut self.rasterizer.active &&
            rasterizer.clips.pop().is_some()
        {
            rasterizer.ctx.pop_layer();
        }
    }

    fn push_clip(&mut self, path: &Path, fill_rule: FillRule, transform: Transform2D<f64>) {
        let rasterizer = self.rasterizer.get(self.size);
        let affine = transform.cast().into();
        let fill = fill_rule.convert();
        rasterizer.ctx.set_transform(affine);
        rasterizer.ctx.set_fill_rule(fill);
        rasterizer.ctx.push_clip_layer(&path.0);
        rasterizer.clips.push((path.clone(), affine, fill));
        rasterizer.ctx.set_fill_rule(peniko::Fill::NonZero);
    }

    fn push_clip_rect(&mut self, rect: &Rect<i32>) {
        let mut path = Path::new();
        let rect = rect.cast();
        path.rect(
            rect.origin.x,
            rect.origin.y,
            rect.size.width,
            rect.size.height,
        );
        self.push_clip(&path, FillRule::Nonzero, Transform2D::identity());
    }

    fn stroke(
        &mut self,
        path: &Path,
        style: FillOrStrokeStyle,
        line_options: LineOptions,
        composition_options: CompositionOptions,
        transform: Transform2D<f64>,
    ) {
        let (rasterizer, _) = self.ensure_drawing();
        rasterizer.with_composition(composition_options.composition_operation, |self_| {
            self_.ctx.set_transform(transform.cast().into());
            self_.ctx.set_paint(paint(style, composition_options.alpha));
            self_.ctx.set_stroke(line_options.convert());
            self_.ctx.stroke_path(&path.0);
        })
    }

    fn stroke_text(
        &mut self,
        text_runs: Vec<TextRun>,
        style: FillOrStrokeStyle,
        line_options: LineOptions,
        composition_options: CompositionOptions,
        transform: Transform2D<f64>,
    ) {
        let (rasterizer, resources) = self.ensure_drawing();
        rasterizer
            .ctx
            .set_paint(paint(style, composition_options.alpha));
        rasterizer.ctx.set_stroke(line_options.convert());
        rasterizer.ctx.set_transform(transform.cast().into());
        rasterizer.with_composition(composition_options.composition_operation, |self_| {
            for text_run in text_runs.iter() {
                with_canvas_font(&text_run.font, |font| {
                    self_
                        .ctx
                        .glyph_run(resources, font)
                        .font_size(text_run.pt_size)
                        .stroke_glyphs(text_run.glyphs_and_positions.iter().map(
                            |glyph_and_position| vello_cpu::Glyph {
                                id: glyph_and_position.id,
                                x: glyph_and_position.point.x,
                                y: glyph_and_position.point.y,
                            },
                        ));
                });
            }
        })
    }

    fn stroke_rect(
        &mut self,
        rect: &Rect<f32>,
        style: FillOrStrokeStyle,
        line_options: LineOptions,
        composition_options: CompositionOptions,
        transform: Transform2D<f64>,
    ) {
        let (rasterizer, _) = self.ensure_drawing();
        rasterizer.with_composition(composition_options.composition_operation, |self_| {
            self_.ctx.set_transform(transform.cast().into());
            self_.ctx.set_paint(paint(style, composition_options.alpha));
            self_.ctx.set_stroke(line_options.convert());
            self_.ctx.stroke_rect(&rect.cast().into());
        })
    }

    fn image_descriptor_and_serializable_data(
        &mut self,
    ) -> (ImageDescriptor, SerializableImageData) {
        let image_desc = ImageDescriptor {
            format: webrender_api::ImageFormat::RGBA8,
            size: self.size().cast().cast_unit(),
            stride: None,
            offset: 0,
            flags: ImageDescriptorFlags::empty(),
        };
        // Preserve the real image dimensions, including WebRender's tiling
        // decision. Uniform canvases only need the transfer buffer.
        let bytes = match self.state {
            State::Blank => {
                self.backing = Backing::Empty;
                GenericSharedMemory::from_byte(0, self.size.to_usize().area() * 4)
            },
            State::Solid(color) => {
                self.backing = Backing::Empty;
                GenericSharedMemory::from_vec(Self::solid_pixels(color, self.size()))
            },
            _ => {
                if matches!(self.state, State::Drawing(_)) {
                    self.pixmap();
                }
                GenericSharedMemory::from_arc_vec(self.backing.publish())
            },
        };
        (image_desc, SerializableImageData::Raw(bytes))
    }

    fn snapshot(&mut self) -> Snapshot {
        self.snapshot_rect(Rect::from_size(self.size()))
    }

    fn into_snapshot(mut self) -> Snapshot {
        if self.state == State::Blank {
            return Snapshot::cleared(self.size());
        }
        self.pixmap();
        let Backing::Writable(pixels) = self.backing else {
            unreachable!()
        };
        Snapshot::from_vec(
            self.size.cast(),
            SnapshotPixelFormat::RGBA,
            SnapshotAlphaMode::Transparent {
                premultiplied: true,
            },
            bytemuck::cast_vec(pixels.take()),
        )
    }

    fn snapshot_rect(&mut self, rect: Rect<u32>) -> Snapshot {
        // Copy only the requested pixels, even for a one-pixel sample of a
        // large canvas. Uniform content does not need a full backing store.
        let size = self.size();
        let pixels = match (self.state, &self.backing) {
            (State::Blank, _) => {
                self.backing = Backing::Empty;
                return Snapshot::cleared(rect.size);
            },
            (State::Solid(color), _) => {
                self.backing = Backing::Empty;
                Self::solid_pixels(color, rect.size)
            },
            _ if rect.is_empty() => return Snapshot::cleared(rect.size),
            (State::Rendered, Backing::Shared(bytes)) => {
                if rect == Rect::from_size(size) {
                    return Snapshot::from_arc_vec(
                        size,
                        SnapshotPixelFormat::RGBA,
                        SnapshotAlphaMode::Transparent { premultiplied: true },
                        Arc::clone(bytes),
                        ..,
                    );
                }
                pixels::rgba8_get_rect(bytes, size, rect).into_owned()
            },
            _ => pixels::rgba8_get_rect(self.pixmap().data_as_u8_slice(), size, rect).into_owned(),
        };
        Snapshot::from_vec(
            rect.size,
            SnapshotPixelFormat::RGBA,
            SnapshotAlphaMode::Transparent {
                premultiplied: true,
            },
            pixels,
        )
    }

    fn create_source_surface_from_data(&self, data: Snapshot) -> Option<Self::SourceSurface> {
        Some(snapshot_as_pixmap(data))
    }
}

fn snapshot_as_pixmap(mut snapshot: Snapshot) -> Arc<vello_cpu::Pixmap> {
    let size = snapshot.size().cast();
    snapshot.transform(
        SnapshotAlphaMode::Transparent {
            premultiplied: true,
        },
        SnapshotPixelFormat::RGBA,
    );

    Arc::new(vello_cpu::Pixmap::from_parts(
        bytemuck::cast_vec(snapshot.into()),
        size.width,
        size.height,
    ))
}

impl Convert<vello_cpu::PaintType> for FillOrStrokeStyle {
    fn convert(self) -> vello_cpu::PaintType {
        use servo_canvas_traits::canvas::FillOrStrokeStyle::*;
        match self {
            Color(absolute_color) => vello_cpu::PaintType::Solid(absolute_color.convert()),
            LinearGradient(style) => vello_cpu::PaintType::Gradient(style.convert()),
            RadialGradient(style) => vello_cpu::PaintType::Gradient(style.convert()),
            Surface(surface_style) => {
                let pixmap = snapshot_as_pixmap(surface_style.surface_data.to_owned());
                vello_cpu::PaintType::Image(vello_cpu::Image {
                    image: vello_cpu::ImageSource::Pixmap(pixmap),
                    sampler: peniko::ImageSampler {
                        x_extend: if surface_style.repeat_x {
                            peniko::Extend::Repeat
                        } else {
                            peniko::Extend::Pad
                        },
                        y_extend: if surface_style.repeat_y {
                            peniko::Extend::Repeat
                        } else {
                            peniko::Extend::Pad
                        },
                        quality: peniko::ImageQuality::Low,
                        alpha: 1.0,
                    },
                })
            },
        }
    }
}

fn paint(style: FillOrStrokeStyle, alpha: f64) -> vello_cpu::PaintType {
    assert!((0.0..=1.0).contains(&alpha));
    let paint = style.convert();
    if alpha == 1.0 {
        paint
    } else {
        match paint {
            vello_cpu::PaintType::Solid(alpha_color) => {
                vello_cpu::PaintType::Solid(alpha_color.multiply_alpha(alpha as f32))
            },
            vello_cpu::PaintType::Gradient(gradient) => {
                vello_cpu::PaintType::Gradient(gradient.multiply_alpha(alpha as f32))
            },
            vello_cpu::PaintType::Image(mut image) => {
                match &mut image.image {
                    vello_cpu::ImageSource::Pixmap(pixmap) => Arc::get_mut(pixmap)
                        .expect("pixmap should not be shared with anyone at this point")
                        .multiply_alpha((alpha * 255.0) as u8),
                    vello_cpu::ImageSource::OpaqueId { .. } => unimplemented!(),
                };
                vello_cpu::PaintType::Image(image)
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn publishing_transfers_and_later_writes_detach_only_with_readers() {
        let size = Size2D::new(2, 1);
        let mut backing = Backing::Empty;
        let pixels = backing.writable(size).data_as_u8_slice_mut();
        pixels.copy_from_slice(&[7, 6, 5, 255, 4, 3, 2, 255]);
        let original = pixels.as_ptr();
        let reader = backing.publish();
        assert_eq!(reader.as_ptr(), original);
        assert!(Arc::ptr_eq(&reader, &backing.publish()));

        let pixels = backing.writable(size).data_as_u8_slice_mut();
        pixels[0] = 42;
        assert_eq!(reader.as_slice(), &[7, 6, 5, 255, 4, 3, 2, 255]);
        let current = backing.publish();
        assert_eq!(current.as_slice(), &[42, 6, 5, 255, 4, 3, 2, 255]);
        let pointer = current.as_ptr();
        drop(current);
        assert_eq!(backing.writable(size).data_as_u8_slice().as_ptr(), pointer);
    }
}
