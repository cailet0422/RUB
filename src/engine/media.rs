//! Configure the registry shared by Servo's HTML media elements and diagnostics.
//! A factory in the registry is a candidate, not proof that a stream played.

use std::sync::{Mutex, OnceLock};

use gst::prelude::*;
use gstreamer::{self as gst, ElementFactory, ElementFactoryType as Kind, Rank};
use serde_json::{Value, json};
use servo_media_gstreamer::{SupportsMediaType, apply_registry_workarounds, query_media_type};

static HARDWARE_ACCELERATION: OnceLock<bool> = OnceLock::new();

// One process-local diagnostic. Retaining stream addresses, frame data or
// a history of decoder changes is unnecessary for verifying acceleration.
static LAST_VIDEO_OUTPUT: Mutex<Option<Value>> = Mutex::new(None);

pub(crate) fn observe_video_output() {
    servo_media_gstreamer::player::observe_video_output(|name, hardware, format, source| {
        let output = json!({
            "name": name, "hardware": hardware, "format": format, "source": source,
        });
        *LAST_VIDEO_OUTPUT.lock().unwrap_or_else(|e| e.into_inner()) = Some(output);
    });
}

fn last_video_output() -> Option<Value> {
    LAST_VIDEO_OUTPUT.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

// Some hardware decoders only expose a device surface. An absent, wildcard
// or dynamic template is inconclusive and must preserve the plugin's rank.
fn system_memory_output(caps: impl IntoIterator<Item = gst::Caps>) -> Option<bool> {
    let mut device_only = false;
    let mut unknown = false;
    for caps in caps {
        if caps.is_any() || caps.is_empty() {
            unknown = true;
        }
        for (entry, features) in caps.iter_with_features() {
            if entry.name() != "video/x-raw" {
                continue;
            }
            if features.is_any() {
                unknown = true;
            } else if features.is_empty() || features.contains("memory:SystemMemory") {
                return Some(true);
            } else if features.iter().any(|f| f.starts_with("memory:")) {
                device_only = true;
            } else {
                unknown = true;
            }
        }
    }
    (device_only && !unknown).then_some(false)
}

fn decoder_output(factory: &ElementFactory) -> Option<bool> {
    system_memory_output(
        factory
            .static_pad_templates()
            .iter()
            .filter(|p| p.direction() == gst::PadDirection::Src)
            .map(|p| p.caps()),
    )
}

fn hardware_rank(
    rank: Rank,
    enabled: bool,
    custom: bool,
    output: Option<bool>,
    windows: bool,
) -> Rank {
    match output {
        _ if !enabled => Rank::NONE,
        // Respect GST_PLUGIN_FEATURE_RANK and driver-disabled decoders.
        _ if custom || rank < Rank::MARGINAL => rank,
        // The Windows player requires downloadable BGRA frames. decodebin3
        // cannot retry a decoder after the output negotiation already failed.
        Some(false) if windows => Rank::NONE,
        // Leave one rank above libav for the optional optimized VVC decoder.
        Some(true) => rank.max(Rank::PRIMARY + 2),
        _ => rank,
    }
}

/// Call before Servo starts. Its MIME scanner caches the active registry on
/// first use, so a change to the browser's acceleration setting needs a restart.
pub fn init(hardware_acceleration: bool) -> Result<(), String> {
    gst::init().map_err(|err| format!("GStreamer initialization failed: {err}"))?;
    let active = HARDWARE_ACCELERATION.get_or_init(|| {
        // Windows ships the upstream plugin. On Linux many distributions
        // include libdav1d but omit GStreamer's Rust plugin. Register the
        // in-process copy only if the system hasn't already provided it.
        #[cfg(target_os = "linux")]
        if ElementFactory::find("dav1ddec").is_none() &&
            let Err(error) = gstdav1d::plugin_register_static() &&
            std::env::var_os("RUB_LOG").is_some()
        {
            eprintln!("RUB could not register the dav1d decoder: {error}");
        }
        apply_registry_workarounds();
        let custom_ranks = std::env::var_os("GST_PLUGIN_FEATURE_RANK").is_some();
        #[cfg(feature = "fast-vvc")]
        {
            if ElementFactory::find("vvdec").is_none() &&
                let Err(error) = gstvvdec::plugin_register_static() &&
                std::env::var_os("RUB_LOG").is_some()
            {
                eprintln!("RUB could not register VVdeC: {error}");
            }
            // Prefer VVdeC to avdec_h266 while retaining libav for formats
            // the byte-stream decoder cannot negotiate. User ranks win.
            if !custom_ranks && let Some(factory) = ElementFactory::find("vvdec") {
                let rank = factory.rank();
                if rank >= Rank::MARGINAL && rank <= Rank::PRIMARY {
                    factory.set_rank(Rank::PRIMARY + 1);
                }
            }
        }
        let decoders =
            ElementFactory::factories_with_type(Kind::DECODER | Kind::MEDIA_VIDEO, Rank::NONE);
        let mut hardware_candidates = 0;
        for factory in decoders {
            if factory.has_type(Kind::HARDWARE) {
                // Never lower the rank of software decoders. decodebin still
                // needs them when no hardware decoder accepts the stream.
                let rank = hardware_rank(
                    factory.rank(), hardware_acceleration, custom_ranks,
                    decoder_output(&factory), cfg!(windows),
                );
                if rank >= Rank::MARGINAL {
                    hardware_candidates += 1;
                }
                if rank != factory.rank() {
                    factory.set_rank(rank);
                }
            }
        }
        if std::env::var_os("RUB_LOG").is_some() {
            eprintln!("RUB media pid={} hardware_allowed={hardware_acceleration} hardware_candidates={hardware_candidates}", std::process::id());
        }
        hardware_acceleration
    });
    if *active != hardware_acceleration {
        return Err("Restart RUB to change video acceleration".into());
    }
    Ok(())
}

fn can_play_type(mime: &str) -> &'static str {
    match query_media_type(mime) {
        SupportsMediaType::Probably => "probably",
        SupportsMediaType::Maybe => "maybe",
        SupportsMediaType::No => "",
    }
}

/// Report registry candidates and the actual answer Servo gives <source type>.
/// Do not create a pipeline, query a website or open a camera/audio device here.
pub fn diagnostics() -> Value {
    let Some(hardware_acceleration) = HARDWARE_ACCELERATION.get() else {
        return json!({ "error": "GStreamer has not been initialized" });
    };
    let video = Kind::MEDIA_VIDEO;
    let audio = Kind::MEDIA_AUDIO;
    let specs: &[(&str, Kind, &str, &[&str])] = &[
        (
            "AV1",
            video,
            "video/x-av1",
            &[
                r#"video/webm; codecs="av01.0.04M.08""#,
                r#"video/mp4; codecs="av01.0.04M.08""#,
            ],
        ),
        (
            "HEVC / H.265",
            video,
            "video/x-h265",
            &[
                r#"video/mp4; codecs="hvc1.1.6.L93.B0""#,
                r#"video/mp4; codecs="hev1.1.6.L93.B0""#,
            ],
        ),
        (
            "VVC / H.266",
            video,
            "video/x-h266",
            &[r#"video/mp4; codecs="vvc1""#, r#"video/mp4; codecs="vvi1""#],
        ),
        (
            "AVC / H.264",
            video,
            "video/x-h264",
            &[r#"video/mp4; codecs="avc1.42E01E""#],
        ),
        (
            "VP9",
            video,
            "video/x-vp9,codec-alpha=(boolean)false",
            &[r#"video/webm; codecs="vp09.00.10.08""#],
        ),
        (
            "VP8",
            video,
            "video/x-vp8,codec-alpha=(boolean)false",
            &[r#"video/webm; codecs="vp8""#],
        ),
        (
            "AAC",
            audio,
            "audio/mpeg,mpegversion=(int)4",
            &[r#"audio/mp4; codecs="mp4a.40.2""#],
        ),
        (
            "Opus",
            audio,
            "audio/x-opus",
            &[r#"audio/webm; codecs="opus""#],
        ),
        (
            "Vorbis",
            audio,
            "audio/x-vorbis",
            &[r#"audio/ogg; codecs="vorbis""#],
        ),
        ("FLAC", audio, "audio/x-flac", &["audio/flac"]),
        (
            "MP3",
            audio,
            "audio/mpeg,mpegversion=(int)1,layer=(int)3",
            &["audio/mp3"],
        ),
    ];

    let decoders =
        ElementFactory::factories_with_type(Kind::DECODER | video | audio, Rank::MARGINAL);
    let parsers = ElementFactory::factories_with_type(Kind::PARSER | video | audio, Rank::MARGINAL);
    let mut codecs = Vec::new();
    for &(name, kind, caps, types) in specs {
        let caps: gst::Caps = caps.parse().expect("static GStreamer caps");
        let matching =
            |factory: &&ElementFactory| factory.has_type(kind) && factory.can_sink_any_caps(&caps);
        let candidates: Vec<_> = decoders
            .iter()
            .filter(matching)
            .map(|factory| {
                json!({
                    "name": factory.name().as_str(),
                    "plugin": factory.plugin_name().as_deref(),
                    "hardware": factory.has_type(Kind::HARDWARE),
                    "rank": i32::from(factory.rank()),
                    "systemMemoryVideoOutput": (kind == video).then(|| decoder_output(factory)).flatten(),
                })
            })
            .collect();
        let parsers: Vec<_> = parsers
            .iter()
            .filter(matching)
            .map(|f| f.name().to_string())
            .collect();
        let answers: Vec<_> = types
            .iter()
            .map(|mime| {
                json!({
                    "type": mime,
                    "canPlayType": can_play_type(mime),
                })
            })
            .collect();
        codecs.push(json!({
            "name": name,
            "hardwareCandidate": candidates.iter().any(|d| d["hardware"] == true),
            "softwareCandidate": candidates.iter().any(|d| d["hardware"] == false),
            "decoders": candidates,
            "parsers": parsers,
            "types": answers,
        }));
    }

    let missing: Vec<_> = [
        "playbin3",
        "decodebin3",
        "queue",
        "appsrc",
        "appsink",
        "typefind",
        "videoconvert",
        "videoscale",
        "audioconvert",
        "audioresample",
        "qtdemux",
        "matroskademux",
        #[cfg(feature = "mse")]
        "volume",
    ]
    .into_iter()
    .filter(|name| ElementFactory::find(name).is_none())
    .collect();
    let hardware_video = decoders
        .iter()
        .filter(|d| d.has_type(Kind::MEDIA_VIDEO) && d.has_type(Kind::HARDWARE))
        .count();
    let excluded_plugins: &[&str] = if cfg!(target_os = "linux") {
        &["va", "vaapi"]
    } else {
        &[]
    };
    let (major, minor, micro, _) = gst::version();
    json!({
        "backend": "GStreamer",
        "version": format!("{major}.{minor}.{micro}"),
        "hardwareAcceleration": hardware_acceleration,
        "lastVideoOutput": last_video_output(),
        "decoderPolicy": {
            "hardwareAllowed": hardware_acceleration,
            "hardwareVideoCandidateCount": hardware_video,
            "excludedPlugins": excluded_plugins,
        },
        "optionalFeatures": {
            "mediaSource": cfg!(feature = "mse"),
            "webCodecs": cfg!(feature = "webcodecs"),
        },
        "missingElements": missing,
        "codecs": codecs,
    })
}

#[cfg(test)]
#[path = "../../tests/media/playback.rs"]
mod tests;

#[cfg(test)]
#[path = "../../tests/media/browser.rs"]
mod browser_tests;
