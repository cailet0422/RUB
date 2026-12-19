// Run this in a separate test process. Servo owns process-wide services.
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::time::{Duration, Instant};

use servo::{
    DeviceIntPoint, DeviceIntRect, DeviceIntSize, Opts, Preferences, RenderingContext,
    ServoBuilder, SoftwareRenderingContext, WebViewBuilder,
};
use winit::dpi::PhysicalSize;

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
#[ignore = "run alone with Python 3, FFmpeg 7.1+, GStreamer 1.26+ and all test decoders"]
fn inline_media_and_fragmented_mp4() {
    run_browser_suite("stream.py", "index.html?autoplay=1");
}

#[test]
#[ignore = "run alone with Python 3, FFmpeg, GStreamer with tsdemux, AVC and AAC"]
fn inline_hls_vod_and_request_policy() {
    run_browser_suite("hls.py", "");
}

#[test]
#[ignore = "run alone with Python 3 and GStreamer with AVC, HEVC and AAC"]
fn inline_video_playback_quality() {
    run_browser_suite("quality.py", "");
}

#[cfg(feature = "mse")]
#[test]
#[ignore = "run alone with Python 3, FFmpeg 7.1+, GStreamer 1.26+ and all test decoders"]
fn inline_media_source() {
    run_browser_suite("mse.py", "");
}

fn run_browser_suite(script: &str, entry: &str) {
    let python = std::env::var_os("PYTHON")
        .unwrap_or_else(|| if cfg!(windows) { "python" } else { "python3" }.into());
    let mut server = Server(
        Command::new(python)
            .arg("-B")
            .arg(Path::new(file!()).with_file_name(script))
            .args(["--port", "0", "--once"])
            .stdout(Stdio::piped())
            .spawn()
            .expect("could not start local media server"),
    );
    let stdout = server.0.stdout.take().unwrap();
    let origin = BufReader::new(stdout)
        .lines()
        .next()
        .expect("local media server failed")
        .unwrap();
    assert!(origin.starts_with("http://127.0.0.1:"));

    super::init(false).unwrap();
    assert!(super::last_video_output().is_none());
    super::observe_video_output();
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let context = Rc::new(SoftwareRenderingContext::new(PhysicalSize::new(640, 640)).unwrap());
    context.make_current().unwrap();
    let mut prefs = Preferences::default();
    prefs.network_http_proxy_uri.clear();
    prefs.network_https_proxy_uri.clear();
    let servo = ServoBuilder::default()
        .opts(Opts {
            temporary_storage: true,
            ..Default::default()
        })
        .preferences(prefs)
        .build();
    let view = WebViewBuilder::new(&servo, context.clone())
        .url(format!("{origin}{entry}").parse().unwrap())
        .build();
    view.show();
    view.set_focused(true);

    let mut frames = [0; 3];
    let mut last_pixels = Vec::new();
    let mut phase = match script {
        "hls.py" => "hls",
        "quality.py" => "quality",
        "mse.py" => "mse",
        _ => "video",
    };
    let mut sample = Instant::now();
    let start = Instant::now();
    loop {
        servo.spin_event_loop();
        view.paint();
        let title = view.page_title().unwrap_or_default();
        assert!(
            start.elapsed() < Duration::from_secs(85),
            "timeout: {title}"
        );
        match title.as_str() {
            "RUB media PASS" if phase == "video" => {
                phase = "audio";
                view.load(
                    format!("{origin}index.html?audio=1&autoplay=1")
                        .parse()
                        .unwrap(),
                );
            }
            "RUB audio PASS" if phase == "audio" => {
                phase = "stream";
                view.load(origin.parse().unwrap());
            }
            "RUB stream PASS" if phase == "stream" => break,
            "RUB HLS PASS" if phase == "hls" => break,
            "RUB quality PASS" if phase == "quality" => break,
            "RUB quality FAIL" => panic!("{title}"),
            "RUB MSE PASS" if phase == "mse" => break,
            "RUB MSE FAIL" => panic!("{title}"),
            "RUB media FAIL" | "RUB audio FAIL" | "RUB stream FAIL" | "RUB HLS FAIL" => {
                panic!("{title}")
            }
            _ => {}
        }
        if sample.elapsed() >= Duration::from_millis(250)
            && let Some(codec) = title
                .strip_prefix("RUB stream RUNNING ")
                .or_else(|| title.strip_prefix("RUB MSE RUNNING "))
            && let Some(i) = ["av1", "hvc1", "vvc1"]
                .iter()
                .position(|&name| name == codec)
        {
            // The centre of the viewport is inside the controls-free test video.
            // Verify changing, saturated colour bars in the composed WebView.
            let rect = DeviceIntRect::from_origin_and_size(
                DeviceIntPoint::new(80, 260),
                DeviceIntSize::new(480, 120),
            );
            let image = context.read_to_image(rect).unwrap();
            let bars = image.pixels().filter(|p| p[0].abs_diff(p[2]) > 128).count();
            if bars > 1000 && image.as_raw() != &last_pixels {
                frames[i] += 1;
                last_pixels = image.into_raw();
            }
            sample = Instant::now();
        }
        context.present();
        std::thread::sleep(Duration::from_millis(15));
    }
    if matches!(phase, "stream" | "mse") {
        println!("Changing frames sampled from AV1, HEVC, VVC: {frames:?}");
        assert!(frames.into_iter().all(|count| count > 2));
    }
    let output = super::last_video_output().expect("No video decoder emitted a frame");
    assert_eq!(output["source"], if phase == "mse" { "mse" } else { "media" });
    assert_eq!(output["hardware"], false);
    assert!(output["name"].as_str().is_some_and(|name| !name.is_empty()));
    assert!(output["format"].as_str().is_some_and(|format| format != "unknown"));
    println!("Last video decoder with output: {output}");
    // Give fetch("/pass") a chance to reach the server before closing the WebView.
    while start.elapsed() < Duration::from_secs(90) {
        servo.spin_event_loop();
        if let Some(status) = server.0.try_wait().unwrap() {
            assert!(status.success());
            return;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    panic!("no {script} completion report");
}
