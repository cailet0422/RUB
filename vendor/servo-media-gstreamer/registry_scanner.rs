/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::collections::HashSet;
use std::str::FromStr;
use std::sync::LazyLock;

use gstreamer::prelude::*;

// The GStreamer registry holds the metadata of the set of plugins available in the host.
// This scanner is used to lazily analyze the registry and to provide information about
// the set of supported mime types and codecs that the backend is able to deal with.
pub static GSTREAMER_REGISTRY_SCANNER: LazyLock<GStreamerRegistryScanner> =
    LazyLock::new(GStreamerRegistryScanner::new);

pub struct GStreamerRegistryScanner {
    supported_mime_types: HashSet<&'static str>,
    video_codecs: HashSet<(&'static str, &'static str)>,
    supported_codecs: HashSet<&'static str>,
}

impl GStreamerRegistryScanner {
    fn new() -> GStreamerRegistryScanner {
        let mut registry_scanner = GStreamerRegistryScanner {
            supported_mime_types: HashSet::new(),
            video_codecs: HashSet::new(),
            supported_codecs: HashSet::new(),
        };
        registry_scanner.initialize();
        registry_scanner
    }

    pub fn is_container_type_supported(&self, container_type: &str) -> bool {
        self.supported_mime_types.contains(container_type)
    }

    pub fn is_codec_supported(&self, container: &str, codec: &str) -> bool {
        let container = match container {
            "application/vnd.apple.mpegurl" | "application/x-mpegurl" => "video/mp4",
            "audio/mpegurl" | "audio/x-mpegurl" => "audio/mp4",
            _ => container,
        };
        // RFC 6381 sample entries are case-sensitive. Match a complete fourcc
        // and optional dot-separated parameters, never a loose prefix such as
        // "av01bogus". These checks indicate codec families, not every profile.
        let mut parts = codec.split('.');
        let tag = parts.next().unwrap_or_default();
        let is_mp4a = tag == "mp4a" &&
            self.supported_codecs.contains("mp4a") &&
            matches!(container, "audio/mp4" | "audio/x-m4a" | "video/mp4" | "video/x-m4v" | "audio/aac");
        if is_mp4a || self.video_codecs.contains(&(container, tag)) {
            return parts.all(|part| {
                !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric())
            });
        }

        if !self.supported_codecs.contains(codec) {
            return false;
        }
        match codec {
            "opus" | "x-opus" => matches!(container,
                "audio/opus" | "audio/mp4" | "audio/x-m4a" | "video/mp4" | "video/x-m4v" |
                "audio/webm" | "video/webm" | "video/x-matroska" |
                "application/ogg" | "audio/ogg" | "video/ogg"),
            "vorbis" | "x-vorbis" => matches!(container,
                "audio/webm" | "video/webm" | "video/x-matroska" | "audio/x-vorbis+ogg" |
                "application/ogg" | "audio/ogg" | "video/ogg"),
            "theora" => matches!(container, "application/ogg" | "video/ogg" | "video/x-matroska"),
            "speex" => matches!(container, "application/ogg" | "audio/ogg" | "video/ogg" | "audio/speex"),
            "1" => matches!(container, "audio/wav" | "audio/x-wav" | "audio/vnd.wav"),
            "audio/mp3" => matches!(container, "audio/mp3" | "audio/x-mp3" | "audio/mpeg"),
            "mpeg" => matches!(container, "audio/mpeg" | "video/mpeg"),
            _ => false,
        }
    }

    fn add_video_codecs(&mut self, container: &'static str, tags: &[&'static str]) {
        self.supported_mime_types.insert(container);
        for tag in tags {
            self.video_codecs.insert((container, tag));
        }
    }

    fn initialize(&mut self) {
        // Missing core elements fail before type-specific demuxing can begin.
        if ["playbin3", "decodebin3", "queue", "appsrc", "appsink", "typefind"]
            .iter()
            .any(|name| gstreamer::ElementFactory::find(name).is_none())
        {
            return;
        }
        let audio_decoder_factories = gstreamer::ElementFactory::factories_with_type(
            gstreamer::ElementFactoryType::DECODER | gstreamer::ElementFactoryType::MEDIA_AUDIO,
            gstreamer::Rank::MARGINAL,
        );
        let audio_parser_factories = gstreamer::ElementFactory::factories_with_type(
            gstreamer::ElementFactoryType::PARSER | gstreamer::ElementFactoryType::MEDIA_AUDIO,
            gstreamer::Rank::NONE,
        );
        let video_decoder_factories = gstreamer::ElementFactory::factories_with_type(
            gstreamer::ElementFactoryType::DECODER | gstreamer::ElementFactoryType::MEDIA_VIDEO,
            gstreamer::Rank::MARGINAL,
        );
        let video_parser_factories = gstreamer::ElementFactory::factories_with_type(
            gstreamer::ElementFactoryType::PARSER | gstreamer::ElementFactoryType::MEDIA_VIDEO,
            gstreamer::Rank::MARGINAL,
        );
        let demux_factories = gstreamer::ElementFactory::factories_with_type(
            gstreamer::ElementFactoryType::DEMUXER,
            gstreamer::Rank::MARGINAL,
        );
        let demuxer = |name: &str| demux_factories.iter().find(|f| f.name() == name);
        let mp4 = demuxer("qtdemux");
        let matroska = demuxer("matroskademux");

        if has_element_for_media_type(&audio_decoder_factories, "audio/mpeg, mpegversion=(int)4") {
            self.supported_mime_types.insert("audio/aac");
            if mp4.is_some() {
                self.supported_mime_types.insert("audio/mp4");
                self.supported_mime_types.insert("audio/x-m4a");
            }
            self.supported_codecs.insert("mpeg");
            self.supported_codecs.insert("mp4a");
        }

        let is_opus_supported =
            has_element_for_media_type(&audio_decoder_factories, "audio/x-opus");
        if is_opus_supported && has_element_for_media_type(&audio_parser_factories, "audio/x-opus")
        {
            self.supported_mime_types.insert("audio/opus");
            self.supported_codecs.insert("opus");
            self.supported_codecs.insert("x-opus");
        }

        let is_vorbis_supported =
            has_element_for_media_type(&audio_decoder_factories, "audio/x-vorbis");
        if is_vorbis_supported &&
            has_element_for_media_type(&audio_parser_factories, "audio/x-vorbis")
        {
            self.supported_codecs.insert("vorbis");
            self.supported_codecs.insert("x-vorbis");
        }

        // The MP4 and WebM demuxers can carry AV1 even on systems without
        // H.264 or VPx. Check the container, parser and decoder independently.
        if matroska.is_some() {
            self.supported_mime_types.insert("video/x-matroska");
            if is_opus_supported || is_vorbis_supported {
                self.supported_mime_types.insert("audio/webm");
            }
        }
        for (caps, tags, webm, needs_parser) in [
            ("video/x-h264", &["avc1", "avc3", "x-h264"][..], false, true),
            ("video/x-h265", &["hvc1", "hev1"], false, true),
            ("video/x-h266", &["vvc1", "vvi1"], false, true),
            ("video/x-av1", &["av01"], true, true),
            // The alpha wrapper bins still require an ordinary VPx decoder.
            ("video/x-vp9, codec-alpha=(boolean)false", &["vp09", "vp9", "x-vp9"], true, false),
            ("video/x-vp8, codec-alpha=(boolean)false", &["vp8", "x-vp8"], true, false),
        ] {
            if !has_element_for_media_type(&video_decoder_factories, caps)
                || (needs_parser && !has_element_for_media_type(&video_parser_factories, caps))
            {
                continue;
            }

            // The 1.26 good plugins added support for VVC sample entries.
            let handles_codec = |factory: &gstreamer::ElementFactory| {
                caps != "video/x-h266" || factory.check_version(1, 26, 0)
            };
            if !caps.starts_with("video/x-vp8") && mp4.is_some_and(handles_codec) {
                self.add_video_codecs("video/mp4", tags);
                self.add_video_codecs("video/x-m4v", tags);
            }
            if matroska.is_some_and(handles_codec) {
                self.add_video_codecs("video/x-matroska", tags);
                if webm {
                    self.add_video_codecs("video/webm", tags);
                }
            }
        }
        if mp4.is_some() && has_element_for_media_type(
            &video_decoder_factories,
            "video/mpeg, mpegversion=(int)4, systemstream=(boolean)false",
        ) {
            self.add_video_codecs("video/mp4", &["mp4v"]);
            self.add_video_codecs("video/x-m4v", &["mp4v"]);
        }

        if has_element_for_media_type(&audio_decoder_factories, "audio/midi") {
            self.supported_mime_types.insert("audio/midi");
            self.supported_mime_types.insert("audio/riff-midi");
        }

        if has_element_for_media_type(&audio_decoder_factories, "audio/x-ac3") {
            self.supported_mime_types.insert("audio/x-ac3");
        }

        if has_element_for_media_type(&audio_decoder_factories, "audio/x-flac") {
            self.supported_mime_types.insert("audio/flac");
            self.supported_mime_types.insert("audio/x-flac");
        }

        if has_element_for_media_type(&audio_decoder_factories, "audio/x-speex") {
            self.supported_mime_types.insert("audio/speex");
            self.supported_mime_types.insert("audio/x-speex");
        }

        if has_element_for_media_type(&audio_decoder_factories, "audio/x-wavpack") {
            self.supported_mime_types.insert("audio/x-wavpack");
        }

        if has_element_for_media_type(
            &video_decoder_factories,
            "video/mpeg, mpegversion=(int){1,2}, systemstream=(boolean)false",
        ) {
            self.supported_mime_types.insert("video/mpeg");
            self.supported_codecs.insert("mpeg");
        }

        if has_element_for_media_type(&video_decoder_factories, "video/x-flash-video") {
            self.supported_mime_types.insert("video/flv");
            self.supported_mime_types.insert("video/x-flv");
        }

        if has_element_for_media_type(&video_decoder_factories, "video/x-msvideocodec") {
            self.supported_mime_types.insert("video/x-msvideo");
        }

        // RUB's Servo Fetch path resolves clear, same-origin HLS VOD. The
        // player receives the selected fMP4 or TS stream, never a playlist.
        if mp4.is_some() || demuxer("tsdemux").is_some() {
            if !self.video_codecs.is_empty() {
                self.supported_mime_types.insert("application/vnd.apple.mpegurl");
                self.supported_mime_types.insert("application/x-mpegurl");
            }
            if self.supported_codecs.contains("mp4a") {
                self.supported_mime_types.insert("audio/mpegurl");
                self.supported_mime_types.insert("audio/x-mpegurl");
            }
        }

        if has_element_for_media_type(&demux_factories, "application/x-wav") ||
            has_element_for_media_type(&demux_factories, "audio/x-wav")
        {
            self.supported_mime_types.insert("audio/wav");
            self.supported_mime_types.insert("audio/vnd.wav");
            self.supported_mime_types.insert("audio/x-wav");
            self.supported_codecs.insert("1");
        }

        if has_element_for_media_type(&demux_factories, "video/quicktime, variant=(string)3gpp") {
            self.supported_mime_types.insert("video/3gpp");
        }

        if has_element_for_media_type(&demux_factories, "application/ogg") {
            self.supported_mime_types.insert("application/ogg");

            if is_opus_supported {
                self.supported_mime_types.insert("audio/ogg");
            }

            if is_vorbis_supported {
                self.supported_mime_types.insert("audio/ogg");
                self.supported_mime_types.insert("audio/x-vorbis+ogg");
            }

            if has_element_for_media_type(&audio_decoder_factories, "audio/x-speex") {
                self.supported_mime_types.insert("audio/ogg");
                self.supported_codecs.insert("speex");
            }

            if has_element_for_media_type(&video_decoder_factories, "video/x-theora") {
                self.supported_mime_types.insert("video/ogg");
                self.supported_codecs.insert("theora");
            }
        }

        let mut is_audio_mpeg_supported = false;
        if has_element_for_media_type(
            &audio_decoder_factories,
            "audio/mpeg, mpegversion=(int)1, layer=(int)3",
        ) {
            is_audio_mpeg_supported = true;
            self.supported_mime_types.insert("audio/mp1");
            self.supported_mime_types.insert("audio/mp3");
            self.supported_mime_types.insert("audio/x-mp3");
            self.supported_codecs.insert("audio/mp3");
        }

        if has_element_for_media_type(&audio_decoder_factories, "audio/mpeg, mpegversion=(int)2") {
            is_audio_mpeg_supported = true;
            self.supported_mime_types.insert("audio/mp2");
        }

        if is_audio_mpeg_supported {
            self.supported_mime_types.insert("audio/mpeg");
            self.supported_mime_types.insert("audio/x-mpeg");
        }
    }
}

fn has_element_for_media_type(
    factories: &glib::List<gstreamer::ElementFactory>,
    media_type: &str,
) -> bool {
    match gstreamer::caps::Caps::from_str(media_type) {
        Ok(caps) => {
            for factory in factories {
                if factory.can_sink_any_caps(&caps) {
                    return true;
                }
            }
            false
        },
        _ => false,
    }
}
