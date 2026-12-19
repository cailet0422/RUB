//! A headless integration test of Servo's compositor. This exercises WebGPU's
//! canvas path as well as the same compute/readback code used by RUB's About page.

use std::borrow::Cow;
use std::rc::Rc;
use std::time::{Duration, Instant};

use http::{Response, StatusCode, header};
use servo::{
    Opts, Preferences, ServoBuilder, SoftwareRenderingContext, WebResourceLoad, WebView,
    WebViewBuilder, WebViewDelegate,
};

use super::{Size, Target};
use crate::engine::bridge;

struct GraphicsPage;

impl WebViewDelegate for GraphicsPage {
    fn load_web_resource(&self, _: WebView, load: WebResourceLoad) {
        // Serve a secure origin in memory. No network or public service is used.
        let (mime, body): (&str, &[u8]) = match load.request().url.as_url().path() {
            "/graphics" => ("text/html;charset=utf-8", include_bytes!("graphics.html")),
            "/shared/web-platform.js" => (
                "text/javascript",
                include_bytes!("../../../ui/shared/web-platform.js"),
            ),
            _ => return bridge::reject(load, StatusCode::NOT_FOUND),
        };
        let reply = Response::builder()
            .header(header::CONTENT_TYPE, mime)
            .body(Cow::Borrowed(body))
            .unwrap();
        bridge::send(load, reply);
    }
}

#[test]
#[ignore = "requires GL and a WebGPU adapter (software or hardware)"]
fn webgpu_and_webgl_render_to_the_shared_tab_surface() {
    // Servo's preferences can be initialized only once per process. Keep this
    // test independent of the GL-only test even with cargo test -- --ignored.
    const CHILD: &str = "RUB_WEBGPU_TEST_PROCESS";
    if std::env::var_os(CHILD).is_none() {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                std::thread::current().name().unwrap(),
            ])
            .env(CHILD, "1")
            .status()
            .unwrap();
        assert!(status.success(), "graphics test exited with {status}");
        return;
    }
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let servo = ServoBuilder::default()
        .opts(Opts {
            temporary_storage: true,
            ..Opts::default()
        })
        .preferences(Preferences {
            dom_webgpu_enabled: true,
            dom_webgl2_enabled: true,
            ..Preferences::default()
        })
        .build();
    let target = Target::Software(Rc::new(
        SoftwareRenderingContext::new(Size::new(256, 128)).unwrap(),
    ));
    let page = WebViewBuilder::new(&servo, target.context())
        .url(url::Url::parse("https://rub.invalid/graphics").unwrap())
        .delegate(Rc::new(GraphicsPage))
        .build();
    let check = || {
        let start = Instant::now();
        loop {
            servo.spin_event_loop();
            let state = page.page_title().unwrap_or_default();
            assert!(!state.starts_with("error "), "{state}");
            page.paint();
            if state == "ready 7,14,21,28" {
                let frame = target.read().expect("WebRender frame");
                let sample = |x, y| frame.get_pixel(x, y).0;
                let pixels = [sample(64, 64), sample(2, 2), sample(192, 64)];
                let expected = [[0, 255, 0, 255], [0, 0, 255, 255], [255, 0, 0, 255]];
                if pixels == expected {
                    return;
                }
                if start.elapsed() > Duration::from_secs(20) {
                    assert_eq!(pixels, expected, "WebGPU triangle, clear and WebGL2 canvas");
                }
            }
            assert!(
                start.elapsed() < Duration::from_secs(25),
                "page state: {state}"
            );
            std::thread::sleep(Duration::from_millis(12));
        }
    };
    check();
    page.resize(Size::new(310, 160));
    check();
    page.hide();
    let other = WebViewBuilder::new(&servo, target.context()).build();
    other.show();
    other.paint();
    other.hide();
    page.show();
    check();
}
