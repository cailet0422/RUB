//! One presentation surface per window. Servo creates a WebRender instance
//! (including a worker pool) per distinct RenderingContext. A tab strip has
//! exactly one visible page, so its pages share both WebRender and the FBO.
//! Chrome and overlays have separate FBOs and can be repainted independently.

use std::cell::{Cell, RefCell};
use std::num::NonZeroU32;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use euclid::Scale;
use euclid::default::{Point2D, Rect as BlitRect, Size2D};
use gleam::gl;
use servo::{
    DeviceIntPoint, DeviceIntRect, DeviceIntSize, OffscreenRenderingContext, RenderingContext,
    RgbaImage, ScreenGeometry, SoftwareRenderingContext, WebView, WebViewId,
    WindowRenderingContext,
};
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::WindowEvent;
use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use winit::window::Window;

use super::Rect;
use super::input::{Activation, ImeField, Input};
use crate::hooks::{Proxy, Src};

type Size = PhysicalSize<u32>;
type Color = (u8, u8, u8, u8);
type SoftwareSurface = softbuffer::Surface<Arc<Window>, Arc<Window>>;

/// The software presenter reads each layer once and reuses it until a new
/// paint. Keep the buffer in GL row order to combine flipping with conversion
/// to the window's XRGB pixels. Captures still need a top-down RGBA image.
struct SoftwareImage(RgbaImage);

impl SoftwareImage {
    fn read(context: &SoftwareRenderingContext, previous: Option<Self>) -> Option<Self> {
        context.make_current().ok()?;
        context.prepare_for_rendering();
        let Size { width, height } = context.size();
        // gleam computes the readback length in signed GLsizei units.
        let len = i32::try_from(width.checked_mul(height)?.checked_mul(4)?).ok()? as usize;
        let mut pixels = match previous {
            Some(image) if image.0.dimensions() == (width, height) => image,
            _ => {
                let mut data = Vec::new();
                data.try_reserve_exact(len).ok()?;
                data.resize(len, 0);
                Self(RgbaImage::from_raw(width, height, data)?)
            }
        };
        let gl = context.gleam_gl_api();
        // Match Servo's OSMesa workaround in Framebuffer::read_framebuffer_to_image.
        gl.bind_vertex_array(0);
        // Read directly to the tightly packed CPU buffer. gleam sets PACK_ALIGNMENT.
        gl.bind_buffer(gl::PIXEL_PACK_BUFFER, 0);
        gl.pixel_store_i(gl::PACK_ROW_LENGTH, 0);
        gl.pixel_store_i(gl::PACK_SKIP_ROWS, 0);
        gl.pixel_store_i(gl::PACK_SKIP_PIXELS, 0);
        gl.read_pixels_into_buffer(
            0,
            0,
            width as i32,
            height as i32,
            gl::RGBA,
            gl::UNSIGNED_BYTE,
            pixels.0.as_mut(),
        );
        // An unsuccessful read must never display cached pixels.
        (gl.get_error() == gl::NO_ERROR).then_some(pixels)
    }

    fn capture(&self) -> RgbaImage {
        image::imageops::flip_vertical(&self.0)
    }
}

enum Presenter {
    Window(Rc<WindowRenderingContext>),
    Software(RefCell<SoftwareSurface>),
}

enum Target {
    Offscreen(Rc<OffscreenRenderingContext>),
    Software(Rc<SoftwareRenderingContext>),
}

impl Target {
    fn context(&self) -> Rc<dyn RenderingContext> {
        match self {
            Self::Offscreen(context) => context.clone(),
            Self::Software(context) => context.clone(),
        }
    }

    fn read(&self) -> Option<RgbaImage> {
        let context = self.context();
        context.make_current().ok()?;
        let size = context.size2d().to_i32();
        context.read_to_image(DeviceIntRect::from_origin_and_size(
            DeviceIntPoint::zero(),
            size,
        ))
    }
}

impl Drop for Target {
    fn drop(&mut self) {
        // OffscreenRenderingContext deletes its own GL objects on drop. A
        // different window may have made its context current since last paint.
        let _ = self.context().make_current();
    }
}

pub(super) struct Surface {
    src: Src,
    initial_bounds: Rect,
    target: Rc<Target>,
}

impl Surface {
    pub(super) fn context(&self) -> Rc<dyn RenderingContext> {
        self.target.context()
    }
}

pub(crate) struct Compositor {
    presenter: Presenter,
    // Keep the native window alive until after all its surfaces are destroyed.
    pub(super) window: Arc<Window>,
    pub(super) proxy: Proxy,
    pub(super) input: RefCell<Input>,
    // Just the current view in each stacking slot. Pointer events and
    // redraws cost the same with one tab open or a hundred.
    layers: RefCell<[Weak<Layer>; 4]>,
    tab_target: RefCell<Weak<Target>>,
    pub(super) size: Cell<Size>,
    pub(super) scale: Cell<f64>,
    occluded: Cell<bool>,
    backend: &'static str,
}

pub(super) struct Layer {
    pub(super) view: WebView,
    pub(super) src: Src,
    target: Rc<Target>,
    pub(super) owner: Rc<Compositor>,
    bounds: Cell<Rect>,
    requested: Cell<bool>,
    shown: Cell<bool>,
    visibility_epoch: Cell<u64>,
    dirty: Cell<bool>,
    painted: Cell<bool>,
    background: Cell<Color>,
    software_image: RefCell<Option<SoftwareImage>>,
    pub(super) ime: Cell<Option<ImeField>>,
    pub(super) activation: Activation,
    pub(super) control_owner: Cell<Option<WebViewId>>,
}

impl Compositor {
    pub(super) fn new(
        window: Arc<Window>,
        accelerated: bool,
        proxy: Proxy,
    ) -> Result<Rc<Self>, String> {
        let size = window.inner_size();
        let native = if accelerated {
            let display = window.display_handle().map_err(|error| error.to_string())?;
            let handle = window.window_handle().map_err(|error| error.to_string())?;
            let initial = Size::new(size.width.max(1), size.height.max(1));
            match WindowRenderingContext::new(display, handle, initial) {
                Ok(context) => Some(context),
                Err(error) => {
                    eprintln!(
                        "RUB: window GL initialization failed ({error:?}), trying software rendering"
                    );
                    None
                }
            }
        } else {
            None
        };
        let (presenter, backend) = match native {
            Some(context) => {
                let renderer = context
                    .gleam_gl_api()
                    .get_string(gl::RENDERER)
                    .to_lowercase();
                let software = [
                    "llvmpipe",
                    "softpipe",
                    "swrast",
                    "swiftshader",
                    "software rasterizer",
                ]
                .iter()
                .any(|name| renderer.contains(name));
                let backend = if software {
                    "WebRender / OpenGL (software)"
                } else {
                    "WebRender / OpenGL"
                };
                (Presenter::Window(Rc::new(context)), backend)
            }
            None => {
                let context = softbuffer::Context::new(window.clone())
                    .map_err(|error| format!("software display: {error}"))?;
                let surface = softbuffer::Surface::new(&context, window.clone())
                    .map_err(|error| format!("software surface: {error}"))?;
                (
                    Presenter::Software(RefCell::new(surface)),
                    "WebRender / software buffer",
                )
            }
        };
        Ok(Rc::new(Self {
            presenter,
            scale: Cell::new(window.scale_factor()),
            size: Cell::new(size),
            input: RefCell::new(Input::new(window.has_focus())),
            window,
            proxy,
            layers: RefCell::default(),
            tab_target: RefCell::new(Weak::new()),
            occluded: Cell::new(false),
            backend,
        }))
    }

    pub(crate) fn backend(&self) -> &'static str {
        self.backend
    }

    pub(super) fn scale_factor(&self) -> f64 {
        self.window.scale_factor()
    }

    fn native_display_state(&self) -> script::display::DisplayState {
        use script::display::DisplayState;
        if self.window.is_minimized() == Some(true) {
            DisplayState::Minimized
        } else if self.window.fullscreen().is_some() {
            DisplayState::Fullscreen
        } else if self.window.is_maximized() {
            DisplayState::Maximized
        } else {
            DisplayState::Normal
        }
    }

    fn sync_display_state(&self) {
        let state = self.native_display_state();
        for layer in self.layers.borrow().iter().filter_map(Weak::upgrade) {
            script::display::update(layer.view.id(), state);
        }
    }

    pub(super) fn screen_geometry(&self) -> Option<ScreenGeometry> {
        let window = &self.window;
        let screen = window.current_monitor()?.size();
        let size = DeviceIntSize::new(screen.width as i32, screen.height as i32);
        let outer = window.outer_size();
        let position = window.outer_position().unwrap_or_default();
        Some(ScreenGeometry {
            size,
            available_size: size,
            window_rect: DeviceIntRect::from_origin_and_size(
                DeviceIntPoint::new(position.x, position.y),
                DeviceIntSize::new(outer.width as i32, outer.height as i32),
            ),
        })
    }

    pub(super) fn surface(&self, src: Src, bounds: Rect) -> Result<Surface, String> {
        let tab = matches!(src, Src::Tab(_));
        let existing = tab.then(|| self.tab_target.borrow().upgrade()).flatten();
        let target = if let Some(target) = existing {
            // A background tab must never resize the currently visible page.
            target
        } else {
            let size = surface_size(device_rect(bounds, self.scale.get(), self.size.get()));
            let target = Rc::new(match &self.presenter {
                Presenter::Window(parent) => {
                    parent
                        .make_current()
                        .map_err(|error| format!("GL context: {error:?}"))?;
                    Target::Offscreen(Rc::new(parent.offscreen_context(size)))
                }
                Presenter::Software(_) => Target::Software(Rc::new(
                    SoftwareRenderingContext::new(size)
                        .map_err(|error| format!("software GL context: {error:?}"))?,
                )),
            });
            if tab {
                self.tab_target.replace(Rc::downgrade(&target));
            }
            target
        };
        Ok(Surface {
            src,
            initial_bounds: bounds,
            target,
        })
    }

    pub(super) fn attach(
        self: &Rc<Self>,
        surface: Surface,
        view: WebView,
        visible: bool,
    ) -> Rc<Layer> {
        // Servo views initially have system focus and are visible. Resolve both
        // before returning to the event loop (also for background window.open).
        view.set_focused(false);
        script::display::update(view.id(), self.native_display_state());
        let layer = Rc::new(Layer {
            owner: self.clone(),
            src: surface.src,
            view,
            target: surface.target,
            bounds: Cell::new(surface.initial_bounds),
            requested: Cell::new(false),
            shown: Cell::new(false),
            dirty: Cell::new(false),
            painted: Cell::new(false),
            visibility_epoch: Cell::new(0),
            background: Cell::new((255, 255, 255, 255)),
            software_image: RefCell::new(None),
            ime: Cell::new(None),
            activation: Activation::default(),
            control_owner: Cell::new(None),
        });
        layer.set_visible(visible);
        if !layer.visible() {
            layer.view.hide();
        }
        layer
    }

    pub(super) fn find(&self, test: impl Fn(&Layer) -> bool) -> Option<Rc<Layer>> {
        self.layers
            .borrow()
            .iter()
            .rev()
            .filter_map(Weak::upgrade)
            .find(|layer| layer.visible() && test(layer))
    }

    pub(super) fn layer(&self, id: WebViewId) -> Option<Rc<Layer>> {
        self.find(|layer| layer.view.id() == id)
    }

    pub(super) fn hit_test(&self, cursor: PhysicalPosition<f64>) -> Option<Rc<Layer>> {
        self.find(|layer| contains(layer.rect(), cursor))
    }

    pub(crate) fn animating(&self) -> bool {
        !self.occluded.get()
            && !empty(self.size.get())
            && self.find(|layer| layer.view.animating()).is_some()
    }

    pub(crate) fn window_event(&self, event: &WindowEvent) -> Option<(Src, &'static str)> {
        match event {
            WindowEvent::RedrawRequested => self.redraw(),
            WindowEvent::Resized(size) => self.resize(*size, self.window.scale_factor()),
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                self.resize(self.window.inner_size(), *scale_factor)
            }
            WindowEvent::Occluded(value) => {
                self.occluded.set(*value);
                self.sync_display_state();
                if !value {
                    self.window.request_redraw();
                }
            }
            _ => return self.input.borrow_mut().window_event(self, event),
        }
        None
    }

    fn resize(&self, size: Size, scale: f64) {
        self.size.set(size);
        self.scale.set(scale);
        self.sync_display_state();
        if empty(size) {
            return;
        }
        // Size changes may have moved a zero-height chrome layer on screen.
        for layer in self.layers.borrow().iter().filter_map(Weak::upgrade) {
            if layer.requested.get() {
                layer.sync_visibility();
            }
        }
        self.window.request_redraw();
    }

    fn redraw(&self) {
        let size = self.size.get();
        if empty(size) || self.occluded.get() {
            return;
        }
        let visible = self
            .layers
            .borrow()
            .each_ref()
            .map(|weak| weak.upgrade().filter(|layer| layer.visible()));
        for layer in visible.iter().flatten() {
            if layer.dirty.replace(false) {
                layer.view.paint();
                layer.painted.set(true);
                if let Target::Software(context) = &*layer.target {
                    let previous = layer.software_image.take();
                    layer
                        .software_image
                        .replace(SoftwareImage::read(context, previous));
                }
            }
        }

        match &self.presenter {
            Presenter::Window(parent) => {
                if let Err(error) = parent.make_current() {
                    eprintln!("RUB: cannot present window ({error:?})");
                    return;
                }
                if size != parent.size() {
                    parent.resize(size);
                }
                // Bind the window before clearing uncovered pixels.
                parent.prepare_for_rendering();
                let gl = parent.gleam_gl_api();
                gl.disable(gl::SCISSOR_TEST);
                gl.color_mask(true, true, true, true);
                gl.clear_color(1., 1., 1., 1.);
                gl.clear(gl::COLOR_BUFFER_BIT);
                let glow = parent.glow_gl_api();
                for layer in visible.iter().flatten() {
                    let rect = blit_rect(layer.rect(), size);
                    if layer.painted.get()
                        && let Target::Offscreen(context) = &*layer.target
                        && let Some(blit) = context.render_to_parent_callback()
                    {
                        blit(&glow, rect);
                    } else {
                        let (r, g, b, a) = layer.background.get();
                        gl.enable(gl::SCISSOR_TEST);
                        gl.scissor(rect.origin.x, rect.origin.y, rect.width(), rect.height());
                        gl.clear_color(
                            r as f32 / 255.,
                            g as f32 / 255.,
                            b as f32 / 255.,
                            a as f32 / 255.,
                        );
                        gl.clear(gl::COLOR_BUFFER_BIT);
                        gl.disable(gl::SCISSOR_TEST);
                    }
                }
                self.window.pre_present_notify();
                parent.present();
            }
            Presenter::Software(surface) => {
                if let Err(error) = self.present_software(&mut surface.borrow_mut(), size, &visible)
                {
                    eprintln!("RUB: cannot present software buffer ({error})");
                }
            }
        }
    }

    fn present_software(
        &self,
        surface: &mut SoftwareSurface,
        size: Size,
        layers: &[Option<Rc<Layer>>],
    ) -> Result<(), softbuffer::SoftBufferError> {
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return Ok(());
        };
        surface.resize(w, h)?;
        let mut buffer = surface.buffer_mut()?;
        buffer.fill(0x00ff_ffff);
        for layer in layers.iter().flatten() {
            let image = layer.software_image.borrow();
            copy_layer(
                &mut buffer,
                size,
                layer.rect(),
                layer.background.get(),
                image.as_ref(),
            );
        }
        self.window.pre_present_notify();
        buffer.present()
    }
}

impl Layer {
    pub(super) fn rect(&self) -> DeviceIntRect {
        device_rect(
            self.bounds.get(),
            self.owner.scale.get(),
            self.owner.size.get(),
        )
    }

    pub(super) fn set_bounds(&self, bounds: Rect) {
        if self.bounds.replace(bounds) != bounds {
            self.sync_visibility();
        }
    }

    pub(super) fn set_visible(self: &Rc<Self>, visible: bool) {
        if self.requested.replace(visible) == visible {
            return;
        }
        if visible {
            let index = z_order(self.src);
            let previous = self.owner.layers.borrow()[index].upgrade();
            if let Some(previous) = previous
                && !Rc::ptr_eq(self, &previous)
            {
                previous.set_visible(false);
            }
            self.owner.layers.borrow_mut()[index] = Rc::downgrade(self);
        }
        self.sync_visibility();
    }

    pub(super) fn visible(&self) -> bool {
        self.shown.get()
    }

    pub(super) fn visibility_epoch(&self) -> u64 {
        self.visibility_epoch.get()
    }

    fn wants_display(&self) -> bool {
        self.requested.get() && !self.rect().is_empty()
    }

    fn sync_visibility(&self) {
        let show = self.wants_display();
        let changed = show != self.shown.get();
        if changed {
            self.shown.set(show);
            self.visibility_epoch
                .set(self.visibility_epoch.get().wrapping_add(1));
            // Never composite cached pixels from the previous owner of this FBO.
            self.painted.set(false);
            self.dirty.set(false);
            self.software_image.take();
            if !show {
                self.owner.input.borrow_mut().detach(self);
                self.view.hide();
            }
        }
        if show {
            let size = surface_size(self.rect());
            self.view
                .set_hidpi_scale_factor(Scale::new(self.owner.scale.get() as f32));
            if self.target.context().size() != size {
                self.view.resize(size);
                self.painted.set(false);
                self.software_image.take();
            }
            if changed {
                // The local servo-paint patch synchronizes pending WebRender
                // root changes on show, including the new size and scale.
                self.view.show();
            }
            self.owner.input.borrow_mut().sync_ime(self);
        }
        if changed || show {
            self.owner.window.request_redraw();
        }
    }

    pub(super) fn frame_ready(&self) {
        // Visibility can change between the paint notification and redraw.
        if self.visible() && !self.dirty.replace(true) && !self.owner.occluded.get() {
            self.owner.window.request_redraw();
        }
    }

    pub(super) fn focus(&self) {
        if self.visible() {
            self.owner.input.borrow_mut().focus(self);
        }
    }

    pub(super) fn reparent(&self, new_owner: &Rc<Compositor>) -> bool {
        // Servo pins a WebView to its rendering context for life. Cross-window
        // moves need a new view on the destination's own WebRender document.
        Rc::ptr_eq(&self.owner, new_owner)
    }

    pub(super) fn set_background_color(&self, color: Color) {
        self.background.set(color);
        if self.visible() && !self.painted.get() {
            self.owner.window.request_redraw();
        }
    }

    pub(super) fn capture(&self) -> Option<RgbaImage> {
        if !self.visible() || !self.painted.get() || empty(self.owner.size.get()) {
            return None;
        }
        match &*self.target {
            Target::Offscreen(_) => self.target.read(),
            Target::Software(_) => self
                .software_image
                .borrow()
                .as_ref()
                .map(SoftwareImage::capture),
        }
    }
}

impl Drop for Layer {
    fn drop(&mut self) {
        script::display::update(self.view.id(), script::display::DisplayState::Normal);
        if self.visible() {
            // An application may drop its last windows after run_app returned.
            // X11's redraw channel is already closed at that point.
            self.owner.input.borrow_mut().detach(self);
            if Rc::strong_count(&self.target) > 1 {
                // A callback can still hold the underlying Servo WebView.
                // Remove its pipeline before a sibling inherits the target.
                self.view.hide();
            }
        }
    }
}

fn z_order(src: Src) -> usize {
    match src {
        Src::Tab(_) => 0,
        Src::Ui(_) => 1,
        Src::Popup => 2,
        Src::ExtPopup => 3,
    }
}

fn empty(size: Size) -> bool {
    size.width == 0 || size.height == 0
}

fn surface_size(rect: DeviceIntRect) -> Size {
    Size::new(rect.width().max(1) as u32, rect.height().max(1) as u32)
}

fn device_rect(bounds: Rect, scale: f64, size: Size) -> DeviceIntRect {
    // Round shared edges once to keep chrome and page flush at fractional DPI.
    // Constrain individual FBO allocations to the native window's dimensions.
    fn axis(start: f64, length: f64, scale: f64, limit: u32) -> (i32, i32) {
        let limit = limit.min(i32::MAX as u32 / 2) as i32;
        let begin = ((start * scale).round() as i32).clamp(-limit, limit);
        let end = ((start + length.max(0.0)) * scale).round() as i32;
        (begin, end.clamp(begin, begin + limit))
    }
    let (x0, x1) = axis(bounds.x, bounds.width, scale, size.width);
    let (y0, y1) = axis(bounds.y, bounds.height, scale, size.height);
    DeviceIntRect::new(DeviceIntPoint::new(x0, y0), DeviceIntPoint::new(x1, y1))
}

fn contains(rect: DeviceIntRect, cursor: PhysicalPosition<f64>) -> bool {
    cursor.x >= rect.min.x as f64
        && cursor.x < rect.max.x as f64
        && cursor.y >= rect.min.y as f64
        && cursor.y < rect.max.y as f64
}

fn blit_rect(rect: DeviceIntRect, size: Size) -> BlitRect<i32> {
    // Window coordinates start at the top left, OpenGL starts at the bottom.
    BlitRect::new(
        Point2D::new(rect.min.x, size.height as i32 - rect.max.y),
        Size2D::new(rect.width(), rect.height()),
    )
}

fn copy_layer(
    buffer: &mut [u32],
    size: Size,
    rect: DeviceIntRect,
    bg: Color,
    image: Option<&SoftwareImage>,
) {
    let window = DeviceIntRect::from_origin_and_size(
        DeviceIntPoint::zero(),
        DeviceIntSize::new(size.width as i32, size.height as i32),
    );
    let Some(clip) = rect.intersection(&window) else {
        return;
    };
    let image = image
        .map(|image| &image.0)
        .filter(|image| image.dimensions() == (rect.width() as u32, rect.height() as u32));
    let width = clip.width() as usize;
    for y in clip.min.y..clip.max.y {
        let offset = y as usize * size.width as usize + clip.min.x as usize;
        let row = &mut buffer[offset..offset + width];
        if let Some(image) = image {
            let start = ((rect.max.y - 1 - y) as usize * rect.width() as usize
                + (clip.min.x - rect.min.x) as usize)
                * 4;
            let rgba = &image.as_raw()[start..start + width * 4];
            for (dst, pixel) in row.iter_mut().zip(rgba.chunks_exact(4)) {
                *dst = u32::from_be_bytes([0, pixel[0], pixel[1], pixel[2]]);
            }
        } else {
            row.fill(u32::from_be_bytes([0, bg.0, bg.1, bg.2]));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Run in its own test process. Servo initializes process-wide services.
    #[test]
    #[ignore = "requires a working GL implementation and isolated Servo process"]
    fn shared_painter_never_presents_a_previous_tab_on_show() {
        use std::time::{Duration, Instant};

        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let servo = servo::ServoBuilder::default().build();
        let target = Target::Software(Rc::new(
            SoftwareRenderingContext::new(Size::new(64, 64)).unwrap(),
        ));
        let tab = |color: &str| {
            let url = format!("data:text/html,<body style='background:{color}'>");
            servo::WebViewBuilder::new(&servo, target.context())
                .url(url::Url::parse(&url).unwrap())
                .build()
        };
        let views = [tab("red"), tab("blue")];
        let pixel = |index: usize| {
            views[index].paint();
            target.read().unwrap().get_pixel(32, 32).0
        };
        views[1].hide();
        let colors = [[255, 0, 0, 255], [0, 0, 255, 255]];
        for (i, color) in colors.iter().enumerate() {
            views[1 - i].hide();
            views[i].show();
            let start = Instant::now();
            loop {
                servo.spin_event_loop();
                if pixel(i) == *color {
                    break;
                }
                assert!(start.elapsed() < Duration::from_secs(10), "loading tab {i}");
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        // No spin, sleep or next-frame notification between show and paint.
        // This exercises the visibility barrier in vendor/servo-paint.
        for i in [0, 1].into_iter().cycle().take(32) {
            views[1 - i].hide();
            views[i].show();
            assert_eq!(pixel(i), colors[i]);
        }
    }

    #[test]
    fn toolbar_and_page_share_one_edge_at_fractional_dpi() {
        let size = Size::new(1321, 871);
        for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
            let width = size.width as f64 / scale;
            let height = size.height as f64 / scale;
            let top = 73.5;
            let toolbar = device_rect(
                Rect {
                    x: 0.,
                    y: 0.,
                    width,
                    height: top,
                },
                scale,
                size,
            );
            let page = device_rect(
                Rect {
                    x: 0.,
                    y: top,
                    width,
                    height: height - top,
                },
                scale,
                size,
            );
            assert_eq!(toolbar.max.y, page.min.y);
            assert_eq!(page.max, DeviceIntPoint::new(1321, 871));
            let edge = PhysicalPosition::new(500., page.min.y as f64);
            assert!(!contains(toolbar, edge));
            assert!(contains(page, edge));
            let top_gl = blit_rect(toolbar, size);
            let page_gl = blit_rect(page, size);
            assert_eq!(page_gl.origin.y, 0);
            assert_eq!(top_gl.origin.y, page_gl.height());
            assert_eq!(top_gl.max_y(), size.height as i32);
        }
    }

    #[test]
    fn hidden_or_untrusted_sizes_never_create_a_zero_or_unbounded_fbo() {
        let size = Size::new(1024, 768);
        let hidden = device_rect(Rect::default(), 1.5, size);
        assert!(hidden.is_empty());
        assert_eq!(surface_size(hidden), Size::new(1, 1));
        let oversized = Rect {
            x: 11.,
            y: 20.,
            width: f64::MAX,
            height: f64::MAX,
        };
        assert_eq!(surface_size(device_rect(oversized, 2., size)), size);
        assert_eq!(
            surface_size(device_rect(oversized, 2., Size::new(0, 0))),
            Size::new(1, 1)
        );
    }

    #[test]
    fn software_buffer_clips_an_overlay_without_flipping_or_swapping_channels() {
        let size = Size::new(4, 3);
        let rect = device_rect(
            Rect {
                x: -1.,
                y: 1.,
                width: 3.,
                height: 3.,
            },
            1.,
            size,
        );
        // A 3x3 GL readback with distinct channels and rows, bottom first.
        let bytes: Vec<u8> = [7, 8, 9, 4, 5, 6, 1, 2, 3]
            .into_iter()
            .flat_map(|i| [0x20, i, 0xff, 0xff])
            .collect();
        let image = SoftwareImage(RgbaImage::from_raw(3, 3, bytes).unwrap());
        let capture = image.capture();
        assert_eq!(capture.get_pixel(0, 0).0, [0x20, 1, 0xff, 0xff]);
        assert_eq!(capture.get_pixel(2, 2).0, [0x20, 9, 0xff, 0xff]);
        let mut buffer = [0; 12];
        copy_layer(&mut buffer, size, rect, (0, 0, 0, 0), Some(&image));
        assert_eq!(
            buffer,
            [
                0, 0, 0, 0, 0x2002ff, 0x2003ff, 0, 0, 0x2005ff, 0x2006ff, 0, 0,
            ]
        );
    }

    #[test]
    fn a_resized_layer_does_not_show_pixels_from_the_previous_size() {
        let size = Size::new(2, 1);
        let rect = device_rect(
            Rect {
                width: 2.,
                height: 1.,
                ..Rect::default()
            },
            1.,
            size,
        );
        let image = SoftwareImage(RgbaImage::new(1, 1));
        let mut buffer = [0; 2];
        copy_layer(&mut buffer, size, rect, (33, 34, 35, 255), Some(&image));
        assert_eq!(buffer, [0x212223; 2]);
    }
}

#[cfg(test)]
mod graphics;
