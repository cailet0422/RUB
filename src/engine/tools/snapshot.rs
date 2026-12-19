//! Read the displayed tab surface, never the window or chrome. A full page
//! may span multiple viewports. Scroll and ask Servo to finish painting each
//! one, without resizing the other tabs' shared framebuffer.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use image::{GenericImage, GenericImageView, ImageEncoder, RgbaImage};
use servo::WebViewId;

use super::WebView;
use crate::app::App;
use crate::hooks::{Proxy, run};

const MAX_PIXELS: u64 = 24 * 1024 * 1024;
const MAX_TILES: u32 = 96;
const MAX_WAIT: Duration = Duration::from_secs(30);

struct Mosaic {
    image: RgbaImage,
    page: [u32; 2],
    viewport: [u32; 2],
    frame: [u32; 2],
    next: [u32; 2],
}

impl Mosaic {
    fn new(dimensions: &str, frame: [u32; 2]) -> Option<Self> {
        let css: [f64; 4] = serde_json::from_str(dimensions).ok()?;
        if css.iter().any(|v| !(1.0..=1_000_000.0).contains(v) || v.fract() != 0.0) || frame.contains(&0) {
            return None;
        }
        let [w, h, vw, vh] = css.map(|v| v as u32);
        if w < vw || h < vh || w.div_ceil(vw).checked_mul(h.div_ceil(vh))? > MAX_TILES {
            return None;
        }
        // Convert CSS scroll positions to physical pixels using each axis of
        // the actual framebuffer. This includes DPI, browser zoom and rounding.
        let pixels = |length: u32, visible: u32, physical: u32| {
            u32::try_from((u64::from(length) * u64::from(physical)).div_ceil(u64::from(visible))).ok()
        };
        let width = pixels(w, vw, frame[0])?;
        let height = pixels(h, vh, frame[1])?;
        let area = u64::from(width) * u64::from(height);
        if area > MAX_PIXELS {
            return None;
        }
        let len = area as usize * 4;
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(len).ok()?;
        bytes.resize(len, 0);
        Some(Self {
            image: RgbaImage::from_raw(width, height, bytes)?,
            page: [w, h],
            viewport: [vw, vh],
            frame,
            next: [0, 0],
        })
    }

    fn scroll_position(&self) -> [u32; 2] {
        std::array::from_fn(|i| (self.next[i] * self.viewport[i]).min(self.page[i] - self.viewport[i]))
    }

    /// Last row / column can overlap the previous tile. Keep only the new
    /// pixels from its bottom / right edge, with no translucent seams.
    fn insert(&mut self, frame: &RgbaImage) -> Option<bool> {
        let [w, h] = self.frame;
        if frame.dimensions() != (w, h) {
            return None;
        }
        let [x, y] = [self.next[0] * w, self.next[1] * h];
        let cw = w.min(self.image.width().checked_sub(x)?);
        let ch = h.min(self.image.height().checked_sub(y)?);
        self.image.copy_from(&*frame.view(w - cw, h - ch, cw, ch), x, y).ok()?;
        self.next[0] += 1;
        if x + cw == self.image.width() {
            self.next[0] = 0;
            self.next[1] += 1;
            return Some(y + ch == self.image.height());
        }
        Some(false)
    }
}

type Done = Box<dyn FnOnce(&mut App, Option<Vec<u8>>) + Send>;

struct Capture {
    token: u64,
    id: WebViewId,
    document: u64,
    visibility: u64,
    started: Instant,
    restore: bool,
    mosaic: Option<Mosaic>,
    done: Done,
    encoder: fn(RgbaImage) -> Option<Vec<u8>>,
}

enum Event {
    Measured(String),
    Scrolled(bool),
    Painted(Option<RgbaImage>),
    Encoded(Option<Vec<u8>>),
    TimedOut,
}

thread_local! {
    // Keep the large allocation here, never in a pending Servo callback.
    // Only one capture may scroll a page or hold a mosaic at any time.
    static PENDING: RefCell<Option<Capture>> = const { RefCell::new(None) };
}

pub(super) fn forget(id: WebViewId) {
    let _ = PENDING.try_with(|slot| slot.borrow_mut().take_if(|c| c.id == id));
}

pub(crate) fn expire_snapshot(app: &mut App) {
    let expired = PENDING.with_borrow(|slot| {
        slot.as_ref().filter(|c| c.started.elapsed() >= MAX_WAIT || !c.visible_in(app)).map(|c| c.token)
    });
    if let Some(token) = expired {
        advance(app, token, Event::TimedOut);
    }
}

pub(crate) fn snapshot(
    wv: &WebView,
    full: bool,
    proxy: &Proxy,
    done: impl FnOnce(&mut App, Option<Vec<u8>>) + Send + 'static,
) {
    capture(wv, full, proxy, png, done);
}

pub(super) fn capture(
    wv: &WebView,
    full: bool,
    proxy: &Proxy,
    encoder: fn(RgbaImage) -> Option<Vec<u8>>,
    done: impl FnOnce(&mut App, Option<Vec<u8>>) + Send + 'static,
) {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    if !wv.layer.visible() || PENDING.with_borrow(Option::is_some) {
        run(proxy, move |app| done(app, None));
        return;
    }
    let token = NEXT.fetch_add(1, Ordering::Relaxed);
    let capture = Capture {
        token,
        id: wv.inner().id(),
        document: wv.document_epoch(),
        visibility: wv.layer.visibility_epoch(),
        started: Instant::now(),
        restore: full,
        mosaic: None,
        done: Box::new(done),
        encoder,
    };
    let proxy = proxy.clone();
    if full {
        let script = format!("{}({token})", include_str!("../snapshot.js"));
        wv.evaluate_script_with_callback(&script, move |value| {
            run(&proxy, move |app| advance(app, token, Event::Measured(value)));
        });
    } else if let Some(frame) = wv.layer.capture() {
        // The displayed frame is available even when some page resources
        // never finish loading. No need to wait for screenshot readiness.
        run(&proxy, move |app| advance(app, token, Event::Painted(Some(frame))));
    } else {
        // A freshly activated view may not have painted its first frame yet.
        capture.paint(wv, &proxy);
    }
    PENDING.set(Some(capture));
}

impl Capture {
    fn visible_in(&self, app: &App) -> bool {
        !app.wins.is_empty()
            && app.active_wv().is_some_and(|view| {
                view.matches_document(self.id, self.document)
                    && view.layer.visible()
                    && view.layer.visibility_epoch() == self.visibility
            })
    }

    fn restore(&mut self, wv: &WebView) {
        if std::mem::take(&mut self.restore) {
            let token = self.token;
            wv.evaluate_script(&format!("if(window.__rubSnapshot?.token==={token})window.__rubSnapshot.restore()"));
        }
    }

    fn scroll(&self, wv: &WebView, proxy: &Proxy) {
        let [x, y] = self.mosaic.as_ref().unwrap().scroll_position();
        let token = self.token;
        let proxy = proxy.clone();
        let script = format!("window.__rubSnapshot?.token==={token} && window.__rubSnapshot.move({x},{y})");
        wv.evaluate_script_with_callback(&script, move |reply| {
            run(&proxy, move |app| advance(app, token, Event::Scrolled(reply == "true")));
        });
    }

    fn paint(&self, wv: &WebView, proxy: &Proxy) {
        let token = self.token;
        let epoch = self.visibility;
        let layer = Rc::downgrade(&wv.layer);
        let proxy = proxy.clone();
        wv.inner().take_screenshot(None, move |result| {
            // A switch away and back also invalidates the shared framebuffer.
            let image =
                result.ok().filter(|_| layer.upgrade().is_some_and(|l| l.visible() && l.visibility_epoch() == epoch));
            run(&proxy, move |app| advance(app, token, Event::Painted(image)));
        });
    }
}

fn advance(app: &mut App, token: u64, event: Event) {
    let Some(mut capture) = PENDING.with_borrow_mut(|slot| slot.take_if(|c| c.token == token)) else {
        return;
    };
    let Some(wv) = app
        .wins
        .iter()
        .flat_map(|w| &w.tabs)
        .filter_map(|t| t.wv.as_ref())
        .find(|v| v.matches_document(capture.id, capture.document))
    else {
        return;
    };
    if !capture.visible_in(app) {
        capture.restore(wv);
        return;
    }

    let mut encoded = None;
    let waiting = match event {
        Event::Measured(value) => {
            let frame = wv.inner().size();
            capture.mosaic = Mosaic::new(&value, [frame.width as u32, frame.height as u32]);
            if capture.mosaic.is_some() {
                capture.scroll(wv, &app.proxy);
                true
            } else {
                false
            }
        }
        Event::Scrolled(true) => {
            capture.paint(wv, &app.proxy);
            true
        }
        Event::Painted(Some(image)) => {
            if let Some(mosaic) = &mut capture.mosaic {
                match mosaic.insert(&image) {
                    Some(false) => {
                        capture.scroll(wv, &app.proxy);
                        true
                    }
                    Some(true) => {
                        capture.restore(wv);
                        encode(&app.proxy, token, capture.encoder, capture.mosaic.take().unwrap().image)
                    }
                    None => false,
                }
            } else {
                encode(&app.proxy, token, capture.encoder, image)
            }
        }
        Event::Encoded(bytes) => {
            encoded = bytes;
            false
        }
        Event::Scrolled(false) | Event::Painted(None) | Event::TimedOut => false,
    };
    if waiting {
        PENDING.set(Some(capture));
    } else {
        capture.restore(wv);
        (capture.done)(app, encoded);
    }
}

fn png(image: RgbaImage) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    image::codecs::png::PngEncoder::new(&mut bytes)
        .write_image(&image, image.width(), image.height(), image::ExtendedColorType::Rgba8)
        .ok()
        .map(|_| bytes)
}

fn encode(proxy: &Proxy, token: u64, encoder: fn(RgbaImage) -> Option<Vec<u8>>, image: RgbaImage) -> bool {
    let proxy = proxy.clone();
    std::thread::Builder::new()
        .name("rub-snapshot".into())
        .spawn(move || {
            let result = encoder(image);
            run(&proxy, move |app| advance(app, token, Event::Encoded(result)));
        })
        .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn stitch_partial_bottom_right_and_nonunit_scale() {
        let mut mosaic = Mosaic::new("[7.0, 5.0, 4.0, 3.0]", [8, 6]).unwrap();
        assert_eq!(mosaic.image.dimensions(), (14, 10));
        for (index, [x, y]) in [[0, 0], [3, 0], [0, 2], [3, 2]].into_iter().enumerate() {
            assert_eq!(mosaic.scroll_position(), [x, y]);
            let frame = RgbaImage::from_fn(8, 6, |dx, dy| Rgba([(2 * x + dx) as u8, (2 * y + dy) as u8, 1, 255]));
            assert_eq!(mosaic.insert(&frame), Some(index == 3));
        }
        for (x, y, px) in mosaic.image.enumerate_pixels() {
            assert_eq!(*px, Rgba([x as u8, y as u8, 1, 255]));
        }
    }

    #[test]
    fn reject_invalid_layout_unbounded_allocations_and_mid_capture_resize() {
        for value in [
            "null",
            "[5,6,0,0]",
            "[1,1,2,2]",
            "[1.5,2,1,1]",
            "[50,1000000,5,5]",
            "[1000000,1000000,1,1]",
            "[8000,8000,1000,1000]",
        ] {
            assert!(Mosaic::new(value, [1000, 1000]).is_none(), "{value}");
        }
        let mut mosaic = Mosaic::new("[4,3,4,3]", [5, 4]).unwrap();
        assert_eq!(mosaic.insert(&RgbaImage::new(4, 4)), None);
    }
}
