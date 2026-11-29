//! Built-in screenshot: visible area, full page, or a selected region.

use serde_json::json;
#[cfg(windows)]
use {base64::Engine, crate::hooks::cdp, serde_json::Value, wry::WebViewExtWindows};

use crate::app::App;
use crate::store::DlItem;
use crate::util;

impl App {
    /// Linux: WebKit renders the snapshot itself.
    #[cfg(not(windows))]
    pub fn capture(&mut self, mode: &str) {
        self.hide_popups();
        let Some(wv) = self.active_wv() else { return };
        let mode = mode.to_string();
        let full = mode == "full";
        crate::hooks::snapshot(wv, full, &self.proxy.clone(), move |app, png| app.on_capture_png(&mode, png));
    }

    #[cfg(windows)]
    pub fn capture(&mut self, mode: &str) {
        self.hide_popups();
        let Some(wv) = self.active_wv() else { return };
        let core = wv.webview();
        let proxy = self.proxy.clone();
        let mode = mode.to_string();
        match mode.as_str() {
            "full" => {
                let core2 = core.clone();
                let p2 = proxy.clone();
                // NOTE: COM objects are not Send; the follow-up call is made from the
                // completion callback, which runs on the UI thread.
                let core_ptr = SendCore(core2);
                cdp(&core, &proxy, "Page.getLayoutMetrics", "{}", move |app, res| {
                    let v: Value = res.ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null);
                    let size = v.get("cssContentSize").or_else(|| v.get("contentSize"));
                    let w = size.and_then(|s| s.get("width")).and_then(Value::as_f64).unwrap_or(1280.0).ceil();
                    let h = size.and_then(|s| s.get("height")).and_then(Value::as_f64).unwrap_or(800.0).ceil().min(16000.0);
                    let params = json!({
                        "format": "png",
                        "captureBeyondViewport": true,
                        "clip": { "x": 0, "y": 0, "width": w, "height": h, "scale": 1 }
                    });
                    let core = core_ptr.into_inner();
                    cdp(&core, &p2, "Page.captureScreenshot", &params.to_string(), move |app, res| app.on_capture_data("full", res));
                    let _ = app;
                });
            }
            _ => {
                cdp(&core, &proxy, "Page.captureScreenshot", r#"{"format":"png"}"#, move |app, res| app.on_capture_data(&mode, res));
            }
        }
    }

    #[cfg(windows)]
    fn on_capture_data(&mut self, mode: &str, res: Result<String, String>) {
        let bytes = res
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .and_then(|v| v.get("data").and_then(Value::as_str).map(String::from))
            .and_then(|d| base64::engine::general_purpose::STANDARD.decode(d).ok());
        self.on_capture_png(mode, bytes);
    }

    fn on_capture_png(&mut self, mode: &str, bytes: Option<Vec<u8>>) {
        let Some(png) = bytes else {
            self.toast("info", json!({ "text": "capture_failed" }));
            return;
        };
        if mode == "region" {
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
        self.hide_popup();
        let Some(png) = png else { return };
        let Ok(img) = image::load_from_memory(&png) else { return };
        let (iw, ih) = (img.width() as f64, img.height() as f64);
        let cx = (x.clamp(0.0, 1.0) * iw) as u32;
        let cy = (y.clamp(0.0, 1.0) * ih) as u32;
        let cw = ((w.clamp(0.0, 1.0) * iw) as u32).max(1).min(img.width() - cx.min(img.width() - 1));
        let ch = ((h.clamp(0.0, 1.0) * ih) as u32).max(1).min(img.height() - cy.min(img.height() - 1));
        let crop = img.crop_imm(cx, cy, cw, ch);
        let mut out = std::io::Cursor::new(Vec::new());
        if crop.write_to(&mut out, image::ImageFormat::Png).is_ok() {
            self.save_capture(out.into_inner(), copy_only);
        }
    }

    fn save_capture(&mut self, png: Vec<u8>, copy_only: bool) {
        let mut copied = false;
        if self.store.settings.capture_copy || copy_only {
            if let Ok(img) = image::load_from_memory(&png) {
                let rgba = img.to_rgba8();
                let (w, h) = rgba.dimensions();
                if let Ok(mut cb) = arboard::Clipboard::new() {
                    copied = cb
                        .set_image(arboard::ImageData { width: w as usize, height: h as usize, bytes: rgba.into_raw().into() })
                        .is_ok();
                }
            }
        }
        if copy_only {
            self.toast("capture", json!({ "copied": copied, "path": "" }));
            return;
        }
        let dir = self.store.settings.capture_dir();
        let _ = std::fs::create_dir_all(&dir);
        let path = util::unique_path(dir.join(format!("RUB_{}.png", util::local_stamp())));
        if std::fs::write(&path, &png).is_err() {
            self.toast("info", json!({ "text": "capture_failed" }));
            return;
        }
        let page = self.tab(self.active()).map(|t| t.url.clone()).unwrap_or_default();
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

#[cfg(windows)]
struct SendCore(webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2);
#[cfg(windows)]
// SAFETY: the wrapped interface is only touched again inside a closure that the
// event loop runs on the same UI thread that created it.
unsafe impl Send for SendCore {}
#[cfg(windows)]
impl SendCore {
    fn into_inner(self) -> webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2 {
        self.0
    }
}
