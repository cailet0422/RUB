//! Built-in screenshot: visible area, full page, or a selected region.

use std::cell::{Cell, RefCell};
use std::io::Write;

use serde_json::json;

use crate::app::App;
use crate::hooks::WinKind;
use crate::store::DlItem;
use crate::util;

thread_local! {
    // X11 clipboard selections are owned by a live client.
    static CLIPBOARD: RefCell<Option<arboard::Clipboard>> = const { RefCell::new(None) };
    static REGION: Cell<Option<(servo::WebViewId, u64)>> = const { Cell::new(None) };
}

fn copy_png(png: &[u8]) -> bool {
    let Ok(image) = image::load_from_memory_with_format(png, image::ImageFormat::Png) else { return false };
    let rgba = image.into_rgba8();
    let (w, h) = rgba.dimensions();
    CLIPBOARD.with_borrow_mut(|slot| {
        if slot.is_none() {
            *slot = arboard::Clipboard::new().ok();
        }
        slot.as_mut().is_some_and(|cb| {
            cb.set_image(arboard::ImageData { width: w as usize, height: h as usize, bytes: rgba.into_raw().into() })
                .is_ok()
        })
    })
}

fn region(start: f64, length: f64, pixels: u32) -> Option<(u32, u32)> {
    if !start.is_finite() || !length.is_finite() || length <= 0.0 {
        return None;
    }
    // The JS side sends normalized coordinates. Round away floating-point
    // noise around an exact pixel edge before expanding fractional selections.
    let edge = |value: f64| {
        let scaled = value.clamp(0.0, 1.0) * pixels as f64;
        if (scaled - scaled.round()).abs() <= 4.0 * f64::EPSILON * pixels as f64 { scaled.round() } else { scaled }
    };
    let left = edge(start).floor() as u32;
    let right = edge(start + length).ceil() as u32;
    (right > left && right <= pixels).then(|| (left, right - left))
}

impl App {
    pub fn capture(&mut self, mode: &str) {
        self.hide_popups();
        let Some(wv) = self.active_wv() else { return };
        let mode = mode.to_string();
        crate::hooks::snapshot(wv, mode == "full", &self.proxy, move |app, png| {
            app.on_capture_png(&mode, png);
        });
    }

    fn on_capture_png(&mut self, mode: &str, bytes: Option<Vec<u8>>) {
        let Some(png) = bytes else {
            self.toast("info", json!({ "text": "capture_failed" }));
            return;
        };
        if mode == "region" {
            let Some(wv) = self.active_wv() else { return };
            REGION.set(Some((wv.inner().id(), wv.document_epoch())));
            if let Ok(mut c) = self.proto.capture.lock() {
                *c = Some(png);
            }
            let b = self.content_box();
            self.open_popup("capture_region", json!({ "t": util::now_ms() }), b, "left", false);
        } else {
            self.save_capture(png, false);
        }
    }

    /// Fractions of the captured image (0..1).
    pub fn capture_region_done(&mut self, x: f64, y: f64, w: f64, h: f64, copy_only: bool) {
        let png = self.proto.capture.lock().ok().and_then(|mut c| c.take());
        let owner = REGION.take();
        self.hide_popup();
        let Some(png) = png else { return };
        let Some((id, epoch)) = owner else { return };
        if !self.active_wv().is_some_and(|wv| wv.matches_document(id, epoch)) {
            return;
        }
        let Ok(img) = image::load_from_memory_with_format(&png, image::ImageFormat::Png) else { return };
        let Some((cx, cw)) = region(x, w, img.width()) else { return };
        let Some((cy, ch)) = region(y, h, img.height()) else { return };
        let crop = img.crop_imm(cx, cy, cw, ch);
        let mut out = std::io::Cursor::new(Vec::new());
        if crop.write_to(&mut out, image::ImageFormat::Png).is_ok() {
            self.save_capture(out.into_inner(), copy_only);
        } else {
            self.toast("info", json!({ "text": "capture_failed" }));
        }
    }

    fn save_capture(&mut self, png: Vec<u8>, copy_only: bool) {
        let copied = (self.store.settings.capture_copy || copy_only) && copy_png(&png);
        if copy_only {
            if copied {
                self.toast("capture", json!({ "copied": true, "path": "" }));
            } else {
                self.toast("info", json!({ "text": "capture_failed" }));
            }
            return;
        }
        let dir = self.store.settings.capture_dir();
        let _ = std::fs::create_dir_all(&dir);
        let path = util::unique_path(dir.join(format!("RUB_{}.png", util::local_stamp())));
        if std::fs::File::create_new(&path).and_then(|mut file| file.write_all(&png)).is_err() {
            self.toast("info", json!({ "text": "capture_failed" }));
            return;
        }
        // The requested file is saved, but private tabs do not leave a download
        // entry containing the source URL in the regular browser profile.
        if self.kind_of_tab(self.active()) == WinKind::Incognito {
            self.toast("capture", json!({ "copied": copied, "path": path.to_string_lossy(), "id": 0 }));
            return;
        }
        let page =
            self.tab(self.active()).filter(|t| crate::app::is_web(&t.url)).map(|t| t.url.clone()).unwrap_or_default();
        self.store.downloads.ensure_label("캡처", "#8e4ec6");
        let len = png.len() as i64;
        let id = self.store.downloads.add(DlItem {
            url: page.clone(),
            path: path.to_string_lossy().to_string(),
            filename: path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
            mime: "image/png".into(),
            total: len,
            received: len,
            state: "done".into(),
            finished: util::now_ms(),
            category: "image".into(),
            labels: vec!["캡처".into()],
            source: "capture".into(),
            page,
            ..Default::default()
        });
        self.store.save_downloads();
        self.pages_send("downloads_changed", json!({}));
        self.push_downloads(true);
        self.toast("capture", json!({ "copied": copied, "path": path.to_string_lossy(), "id": id }));
    }
}

#[cfg(test)]
mod tests {
    use super::region;

    #[test]
    fn crop_is_clipped_and_invalid_or_empty_selections_do_not_reach_image() {
        assert_eq!(region(0.125, 0.5, 16), Some((2, 8)));
        assert_eq!(region(10.0 / 706.0, 227.0 / 706.0, 706), Some((10, 227)));
        assert_eq!(region(10.5 / 706.0, 227.0 / 706.0, 706), Some((10, 228)));
        assert_eq!(region(0.999, 0.2, 100), Some((99, 1)));
        assert_eq!(region(-0.25, 0.5, 16), Some((0, 4)));
        assert_eq!(region(1.0, 0.1, 100), None);
        assert_eq!(region(0.5, 0.0, 100), None);
        assert_eq!(region(0.0, 0.1, 0), None);
        assert_eq!(region(f64::NAN, 0.5, 100), None);
        assert_eq!(region(0.1, f64::INFINITY, 100), None);
    }
}
