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
            #[cfg(feature = "webcodecs")]
            "/webcodecs.html" => ("text/html;charset=utf-8", include_bytes!("webcodecs.html")),
            #[cfg(feature = "webcodecs")]
            "/webcodecs.js" => ("text/javascript", include_bytes!("webcodecs.js")),
            #[cfg(feature = "webcodecs")]
            "/insecure" => (
                "text/html",
                br#"<!doctype html><script>
                document.title = !isSecureContext &&
                  ['VideoDecoder','AudioDecoder','VideoFrame','AudioData','EncodedAudioChunk',
                   'EncodedVideoChunk'].every(name => !(name in window)) ?
                  'insecure PASS' : 'error WebCodecs exposed over HTTP';
                </script>"#,
            ),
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

// Servo's preferences can be initialized only once per process.
fn run_in_child(marker: &str) -> bool {
    if std::env::var_os(marker).is_none() {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--nocapture",
                "--exact",
                std::thread::current().name().unwrap(),
            ])
            .env(marker, "1")
            .status()
            .unwrap();
        assert!(status.success(), "graphics test exited with {status}");
        return false;
    }
    true
}

// The user opts in to an actual decode test via --ignored. An installation
// missing the required baseline must not silently turn this into a pass.
#[cfg(feature = "webcodecs")]
fn require_webcodecs_baseline() {
    use gstreamer::{ElementFactory, Rank, prelude::*};
    let mut missing: Vec<_> = ["appsrc", "appsink", "videoconvert", "audioconvert"]
        .into_iter()
        .filter(|name| ElementFactory::find(name).is_none())
        .collect();
    let available =
        |name: &str| ElementFactory::find(name).is_some_and(|factory| factory.rank() > Rank::NONE);
    if !available("vp8dec") && !available("avdec_vp8") {
        missing.push("vp8dec or avdec_vp8");
    }
    if !available("opusdec") {
        missing.push("opusdec");
    }
    assert!(
        missing.is_empty(),
        "Cannot run WebCodecs integration. Missing or disabled GStreamer elements: {}. \
         Verify the runtime and its plugins with gst-inspect-1.0.",
        missing.join(", ")
    );
}

#[cfg(feature = "webcodecs")]
#[test]
#[ignore = "requires GStreamer VP8 and Opus decoders and software GL"]
fn webcodecs_decodes_in_window_and_worker() {
    if !run_in_child("RUB_WEBCODECS_TEST_PROCESS") {
        return;
    }
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    crate::engine::media::init(false).unwrap();
    require_webcodecs_baseline();
    let servo = ServoBuilder::default()
        .opts(Opts {
            temporary_storage: true,
            ..Opts::default()
        })
        .build();
    let target = Target::Software(Rc::new(
        SoftwareRenderingContext::new(Size::new(256, 128)).unwrap(),
    ));
    let page = WebViewBuilder::new(&servo, target.context())
        .url(url::Url::parse("https://rub.invalid/webcodecs.html").unwrap())
        .delegate(Rc::new(GraphicsPage))
        .build();
    let start = Instant::now();
    loop {
        servo.spin_event_loop();
        page.paint();
        let state = page.page_title().unwrap_or_default();
        assert!(!state.starts_with("error "), "{state}");
        if state == "WebCodecs PASS" || state.starts_with("WebCodecs PASS, skipped ") {
            let frame = target.read().expect("WebRender frame");
            if [24, 96].into_iter().all(|x| {
                let [r, g, b, a] = frame.get_pixel(x, 24).0;
                r > 220 && g < 24 && b < 24 && a == 255
            }) {
                println!("{state}");
                break;
            }
        }
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "page state: {state}"
        );
        std::thread::sleep(Duration::from_millis(12));
    }
    page.load(url::Url::parse("http://rub.invalid/insecure").unwrap());
    let start = Instant::now();
    loop {
        servo.spin_event_loop();
        let title = page.page_title().unwrap_or_default();
        if title == "insecure PASS" {
            break;
        }
        assert!(
            !title.starts_with("error ") && start.elapsed() < Duration::from_secs(10),
            "HTTP page state: {title}"
        );
        std::thread::sleep(Duration::from_millis(12));
    }
}

#[test]
#[ignore = "requires GL and a WebGPU adapter (software or hardware)"]
fn webgpu_and_webgl_render_to_the_shared_tab_surface() {
    if !run_in_child("RUB_WEBGPU_TEST_PROCESS") {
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
