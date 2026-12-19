use super::*;

#[test]
fn ranks_preserve_software_fallback_and_driver_policy() {
    assert_eq!(preferred_rank(Rank::NONE, true, false), Rank::NONE);
    assert_eq!(preferred_rank(Rank::SECONDARY, true, true), Rank::SECONDARY);
    assert!(preferred_rank(Rank::SECONDARY, true, false) > Rank::PRIMARY);
    assert_eq!(
        preferred_rank(Rank::PRIMARY + 50, true, false),
        Rank::PRIMARY + 50
    );
    assert_eq!(preferred_rank(Rank::PRIMARY, false, true), Rank::NONE);
}

#[test]
fn mime_checks_respect_containers_and_the_active_registry() {
    init(false).unwrap();
    for mime in [
        r#"video/webm; codecs="hvc1""#,
        r#"video/webm; codecs="vvc1""#,
        r#"video/webm; codecs="vp9, mp4a.40.2""#,
        r#"video/mp4; codecs="avc1, mp4a_junk""#,
        r#"audio/mp4; codecs="av01.0.00M.08""#,
        r#"video/mp4; codecs="av01bogus""#,
        r#"video/mp4; codecs="hvc1.""#,
        r#"video/mp4; codecs="vvc1, unknown""#,
        r#"video/mp4; codecs="theora""#,
        r#"video/webm; codecs="1""#,
        r#"audio/ogg; codecs="hvc1""#,
        "application/vnd.apple.mpegurl",
        "application/x-mpegurl",
        "application/dash+xml",
    ] {
        assert_eq!(can_play_type(mime), "", "{mime}");
    }

    let report = diagnostics();
    assert_eq!(report["hardwareAcceleration"], false);
    for codec in report["codecs"].as_array().unwrap() {
        let decoders = codec["decoders"].as_array().unwrap();
        assert!(decoders.iter().all(|d| d["hardware"] == false));
        if decoders.is_empty() {
            for mime in codec["types"].as_array().unwrap() {
                assert_eq!(mime["canPlayType"], "", "{codec}");
            }
        }
    }
}

fn sink(caps: &str) -> gst::Element {
    ElementFactory::make("appsink")
        .property("caps", caps.parse::<gst::Caps>().unwrap())
        .property("sync", false)
        .property("wait-on-eos", false)
        .build()
        .unwrap()
}

fn samples(sink: &gst::Element) -> Vec<gst::Sample> {
    // These tiny clips are bounded to twelve frames. Pull the queued output
    // after EOS without blocking or requiring a display or sound device.
    std::iter::from_fn(|| sink.emit_by_name::<Option<gst::Sample>>("try-pull-sample", &[&0u64]))
        .collect()
}

fn decode(file: &str, mime: &str, has_audio: bool) {
    use std::path::{Path, absolute};

    let path = absolute(
        Path::new(file!())
            .parent()
            .unwrap()
            .join("fixtures")
            .join(file),
    )
    .unwrap();
    let video = sink("video/x-raw,format=BGRA,pixel-aspect-ratio=1/1");
    let audio = sink("audio/x-raw,format=S16LE");
    let pipeline = ElementFactory::make("playbin3")
        .property(
            "uri",
            gst::glib::filename_to_uri(path, None).unwrap().as_str(),
        )
        .property("video-sink", &video)
        .property("audio-sink", &audio)
        .build()
        .unwrap()
        .downcast::<gst::Pipeline>()
        .unwrap();

    pipeline.set_state(gst::State::Playing).unwrap();
    let message = pipeline.bus().unwrap().timed_pop_filtered(
        gst::ClockTime::from_seconds(15),
        &[gst::MessageType::Eos, gst::MessageType::Error],
    );
    let frames = samples(&video);
    let sound = samples(&audio);
    let decoders: Vec<_> = pipeline
        .iterate_recurse()
        .into_iter()
        .filter_map(|element| element.ok()?.factory())
        .filter(|factory| factory.has_type(Kind::DECODER | Kind::MEDIA_VIDEO | Kind::MEDIA_AUDIO))
        .map(|factory| factory.name().to_string())
        .collect();
    pipeline.set_state(gst::State::Null).unwrap();
    if let gst::MessageView::Error(err) = message.expect("timed out waiting for EOS").view() {
        panic!("{file}: {} {:?}", err.error(), err.debug());
    }
    println!(
        "{file}: {} video frames, {} audio buffers via {decoders:?}",
        frames.len(),
        sound.len()
    );
    let has_video = mime.starts_with("video/");
    assert_eq!(frames.len(), if has_video { 12 } else { 0 }, "{file}");
    let pixels = |sample: &gst::Sample| {
        let caps = sample.caps().unwrap().structure(0).unwrap();
        assert_eq!(caps.get::<i32>("width").unwrap(), 160);
        assert_eq!(caps.get::<i32>("height").unwrap(), 96);
        let data = sample.buffer().unwrap().map_readable().unwrap();
        assert_eq!(data.size(), 160 * 96 * 4);
        data.as_slice().to_vec()
    };
    if has_video {
        assert!(
            pixels(&frames[0]) != pixels(&frames[11]),
            "{file} must move"
        );
    }
    assert_eq!(!sound.is_empty(), has_audio, "{file}");
    if has_audio {
        assert!(
            sound.iter().any(|sample| {
                sample
                    .buffer()
                    .unwrap()
                    .map_readable()
                    .unwrap()
                    .as_slice()
                    .iter()
                    .any(|&x| x != 0)
            }),
            "expected a test tone from {file}"
        );
    }
}

// The base browser may run on older systems or without licensed codec plugins.
// A release check explicitly opts in to this stricter complete decoder matrix.
#[test]
#[ignore = "requires GStreamer 1.26+ with base, good, bad and VVC-capable libav"]
fn decode_media_fixtures() {
    init(false).unwrap();
    for (file, mime, audio) in [
        ("av1.webm", r#"video/webm; codecs="av01.0.00M.08""#, false),
        ("av1.mp4", r#"video/mp4; codecs="av01.0.00M.08""#, false),
        ("hvc1.mp4", r#"video/mp4; codecs="hvc1.1.6.L30.90""#, false),
        ("hev1.mp4", r#"video/mp4; codecs="hev1.1.6.L30.90""#, false),
        ("vvc1.mp4", r#"video/mp4; codecs="vvc1""#, false),
        ("vvi1.mp4", r#"video/mp4; codecs="vvi1""#, false),
        (
            "avc1.mp4",
            r#"video/mp4; codecs="avc1.42C01E, mp4a.40.2""#,
            true,
        ),
        (
            "vp9.webm",
            r#"video/webm; codecs="vp09.00.10.08, opus""#,
            true,
        ),
        ("aac.m4a", r#"audio/mp4; codecs="mp4a.40.2""#, true),
        ("opus.ogg", r#"audio/ogg; codecs="opus""#, true),
        ("vorbis.ogg", r#"audio/ogg; codecs="vorbis""#, true),
        ("tone.mp3", "audio/mpeg", true),
        ("tone.flac", "audio/flac", true),
    ] {
        assert_eq!(
            can_play_type(mime),
            if mime.contains("codecs=") {
                "probably"
            } else {
                "maybe"
            },
            "{file} missing codec or demuxer"
        );
        decode(file, mime, audio);
    }
}
