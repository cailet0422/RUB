/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, Once};
use std::time;

use byte_slice_cast::AsSliceOf;
use glib;
use glib::prelude::*;
use gstreamer;
use gstreamer_app;
use gstreamer_play;
use gstreamer_play::prelude::*;
use malloc_size_of::MallocSizeOf;
use malloc_size_of_derive::MallocSizeOf;
use servo_base::generic_channel::{self, GenericCallback, GenericReceiver};
use servo_media::MediaInstanceError;
use servo_media_player::audio::AudioRenderer;
use servo_media_player::context::PlayerGLContext;
use servo_media_player::metadata::Metadata;
use servo_media_player::video::VideoFrameRenderer;
use servo_media_player::{
    PlaybackState, Player, PlayerError, PlayerEvent, SeekLock, SeekLockMsg, StreamType,
    VideoPlaybackCounters,
};
use servo_media_streams::registry::{MediaStreamId, get_stream};
use servo_media_traits::{BackendMsg, ClientContextId, MediaInstance};

use super::BACKEND_BASE_TIME;
use crate::media_stream::GStreamerMediaStream;
use crate::media_stream_source::{ServoMediaStreamSrc, register_servo_media_stream_src};
use crate::frame_cache::FrameCache;
use crate::render::GStreamerRender;
use crate::source::{ServoSrc, register_servo_src};

const DEFAULT_MUTED: bool = false;
const DEFAULT_PAUSED: bool = true;
const DEFAULT_CAN_RESUME: bool = false;
const DEFAULT_PLAYBACK_RATE: f64 = 1.0;
const DEFAULT_VOLUME: f64 = 1.0;
const DEFAULT_TIME_RANGES: Vec<Range<f64>> = vec![];

// Per-player buffering targets, not preallocations. A long time threshold can
// stall a progressive fMP4 after preroll while the next fragment is pending.
const MAX_BUFFER_SIZE: i32 = 16 * 1024 * 1024;
const BUFFER_DURATION_NS: i64 = 2_000_000_000;

fn metadata_from_media_info(media_info: &gstreamer_play::PlayMediaInfo) -> Result<Metadata, ()> {
    let dur = media_info.duration();
    let duration = if let Some(dur) = dur {
        let mut nanos = dur.nseconds();
        nanos %= 1_000_000_000;
        let seconds = dur.seconds();
        Some(time::Duration::new(seconds, nanos as u32))
    } else {
        None
    };

    let mut audio_tracks = Vec::new();
    let mut video_tracks = Vec::new();

    let format = media_info
        .container_format()
        .unwrap_or_else(|| glib::GString::from(""))
        .to_string();

    for stream_info in media_info.stream_list() {
        let stream_type = stream_info.stream_type();
        match stream_type.as_str() {
            "audio" => {
                let codec = stream_info
                    .codec()
                    .unwrap_or_else(|| glib::GString::from(""))
                    .to_string();
                audio_tracks.push(codec);
            },
            "video" => {
                let codec = stream_info
                    .codec()
                    .unwrap_or_else(|| glib::GString::from(""))
                    .to_string();
                video_tracks.push(codec);
            },
            _ => {},
        }
    }

    let mut width: u32 = 0;
    let height: u32 = if media_info.number_of_video_streams() > 0 {
        let first_video_stream = &media_info.video_streams()[0];
        width = first_video_stream.width() as u32;
        first_video_stream.height() as u32
    } else {
        0
    };

    let is_seekable = media_info.is_seekable();
    let is_live = media_info.is_live();
    let title = media_info.title().map(|s| s.as_str().to_string());

    Ok(Metadata {
        duration,
        width,
        height,
        format,
        is_seekable,
        audio_tracks,
        video_tracks,
        is_live,
        title,
    })
}

pub struct GStreamerAudioChunk(gstreamer::buffer::MappedBuffer<gstreamer::buffer::Readable>);
impl AsRef<[f32]> for GStreamerAudioChunk {
    fn as_ref(&self) -> &[f32] {
        self.0.as_ref().as_slice_of::<f32>().unwrap_or_default()
    }
}

#[derive(PartialEq)]
enum PlayerSource {
    Seekable(ServoSrc),
    Stream(ServoMediaStreamSrc),
    #[cfg(feature = "mse")]
    MediaSource(crate::mse::Source),
}

impl MallocSizeOf for PlayerSource {
    fn size_of(&self, _ops: &mut malloc_size_of::MallocSizeOfOps) -> usize {
        // Currently both are external types
        0
    }
}

/// GstBaseSink resets its cumulative stats on e.g. PLAYING -> PAUSED,
/// FLUSH_START and SEGMENT. Instead of polling a resettable counter, observe
/// the individual drop notifications at the point the stats are updated.
/// GstPlay keeps its own bus handler. The signal never consumes messages.
struct VideoDropObserver {
    bus: gstreamer::Bus,
    handler: Option<glib::SignalHandlerId>,
}

impl VideoDropObserver {
    fn new(
        pipeline: &gstreamer::Element,
        sink: &gstreamer_app::AppSink,
        counters: Arc<VideoPlaybackCounters>,
    ) -> Option<Self> {
        let bus = pipeline.bus()?;
        let sink = sink.downgrade();
        let handler = bus.connect_sync_message(Some("qos"), move |_, message| {
            let gstreamer::MessageView::Qos(qos) = message.view() else {
                return;
            };
            let Some(source) = message.src() else {
                return;
            };
            // The decoder, raw video conversion filters and sink each post
            // one message when dropping a buffer. Discarded frames cannot
            // reach later stages. Do not count audio, upstream QoS
            // events propagated upstream, or the cumulative "dropped" value.
            if !source.is::<gstreamer_video::VideoDecoder>()
                && !source.is::<gstreamer_video::VideoFilter>()
                && !sink
                    .upgrade()
                    .is_some_and(|sink| sink.upcast_ref::<gstreamer::Object>() == source)
            {
                return;
            }
            if matches!(qos.dropped(), gstreamer::GenericFormattedValue::Buffers(Some(n))
                if n != gstreamer::format::Buffers::default())
            {
                counters.record_dropped();
            }
        });
        bus.enable_sync_message_emission();
        Some(Self {
            bus,
            handler: Some(handler),
        })
    }
}

impl Drop for VideoDropObserver {
    fn drop(&mut self) {
        if let Some(handler) = self.handler.take() {
            self.bus.disconnect(handler);
            self.bus.disable_sync_message_emission();
        }
    }
}

#[derive(MallocSizeOf)]
struct PlayerInner {
    #[ignore_malloc_size_of = "External Type"]
    player: gstreamer_play::Play,
    #[ignore_malloc_size_of = "External Type"]
    signal_adapter: gstreamer_play::PlaySignalAdapter,
    #[ignore_malloc_size_of = "GLib main context supplied by GstPlay"]
    play_context: Option<mpsc::Receiver<glib::MainContext>>,
    #[cfg(feature = "mse")]
    #[ignore_malloc_size_of = "Volume filter owned by playbin"]
    mse_volume: Option<gstreamer::Element>,
    source: Option<PlayerSource>,
    #[ignore_malloc_size_of = "External Type"]
    video_sink: gstreamer_app::AppSink,
    #[ignore_malloc_size_of = "GStreamer bus signal registration"]
    _video_drops: Option<VideoDropObserver>,
    #[ignore_malloc_size_of = "Shared raw frames subject to a global byte budget"]
    frame_cache: Arc<Mutex<FrameCache>>,
    input_size: u64,
    seekable: bool,
    #[ignore_malloc_size_of = "External Type"]
    play_state: gstreamer_play::PlayState,
    paused: Cell<bool>,
    #[conditional_malloc_size_of]
    at_eos: Arc<AtomicBool>,
    can_resume: Cell<bool>,
    playback_rate: Cell<f64>,
    muted: Cell<bool>,
    volume: Cell<f64>,
    stream_type: StreamType,
    last_metadata: Option<Metadata>,
    #[ignore_malloc_size_of = "External Type"]
    cat: gstreamer::DebugCategory,
    #[conditional_malloc_size_of]
    enough_data: Arc<AtomicBool>,
    /// To allow teardown to free seek_data that is waiting for the script thread.
    seek_lock: Option<SeekLock>,
}

impl PlayerInner {
    pub fn set_input_size(&mut self, size: u64) -> Result<(), PlayerError> {
        // Set input_size to proxy its value, since it
        // could be set by the user before calling .setup().
        self.input_size = size;
        if let Some(PlayerSource::Seekable(ref mut source)) = self.source {
            source.set_size(if size > 0 {
                size as i64
            } else {
                -1 // live source
            });
        }
        Ok(())
    }

    pub fn set_seekable(&mut self, seekable: bool) -> Result<(), PlayerError> {
        self.seekable = seekable;
        if let Some(PlayerSource::Seekable(ref mut source)) = self.source {
            source.set_seekable(seekable);
        }
        Ok(())
    }

    pub fn set_mute(&mut self, muted: bool) -> Result<(), PlayerError> {
        if self.muted.get() == muted {
            return Ok(());
        }

        self.muted.set(muted);
        #[cfg(feature = "mse")]
        if let Some(filter) = &self.mse_volume {
            filter.set_property("mute", muted);
            return Ok(());
        }
        self.player.set_mute(muted);
        Ok(())
    }

    pub fn muted(&self) -> bool {
        self.muted.get()
    }

    pub fn set_playback_rate(&mut self, playback_rate: f64) -> Result<(), PlayerError> {
        if self.stream_type == StreamType::Stream {
            return Err(PlayerError::NonSeekableStream);
        }

        if self.playback_rate.get() == playback_rate {
            return Ok(());
        }

        self.playback_rate.set(playback_rate);

        // The new playback rate will not be passed to the pipeline if the
        // current GstPlay state is less than GST_STATE_PAUSED, which will be
        // set immediately before the initial gstreamer_play_MESSAGE_MEDIA_INFO_UPDATED
        // message is posted to bus.
        if self.last_metadata.is_some() {
            self.player.set_rate(playback_rate);
        }
        Ok(())
    }

    pub fn playback_rate(&self) -> f64 {
        self.playback_rate.get()
    }

    pub fn play(&mut self) -> Result<(), PlayerError> {
        if !self.paused.get() {
            return Ok(());
        }

        self.paused.set(false);
        self.at_eos.store(false, Ordering::Release);
        self.can_resume.set(false);
        self.player.play();
        Ok(())
    }

    pub fn stop(&mut self) -> Result<(), PlayerError> {
        self.frame_cache.lock().unwrap().set_playing(false);
        self.player.stop();
        self.at_eos.store(false, Ordering::Release);
        self.paused.set(true);
        self.can_resume.set(false);
        self.last_metadata = None;
        self.source = None;
        Ok(())
    }

    pub fn pause(&mut self) -> Result<(), PlayerError> {
        if self.paused.get() {
            return Ok(());
        }

        self.paused.set(true);
        self.frame_cache.lock().unwrap().set_playing(false);
        // GstPlay is already stopped at EOS. gst_play_pause_internal()
        // seeks an ended pipeline back to zero, replacing the final frame
        // and starting a new fetch without a playback request.
        let ended = self.at_eos.load(Ordering::Acquire);
        self.can_resume.set(!ended);
        if !ended {
            self.player.pause();
        }
        Ok(())
    }

    pub fn paused(&self) -> bool {
        self.paused.get()
    }

    pub fn can_resume(&self) -> bool {
        self.can_resume.get()
    }

    pub fn end_of_stream(&mut self) -> Result<(), PlayerError> {
        match self.source {
            Some(ref mut source) => {
                if let PlayerSource::Seekable(source) = source {
                    source
                        .push_end_of_stream()
                        .map(|_| ())
                        .map_err(|_| PlayerError::EOSFailed)
                } else {
                    Ok(())
                }
            },
            _ => Ok(()),
        }
    }

    pub fn seek(&mut self, time: f64) -> Result<(), PlayerError> {
        if self.stream_type == StreamType::Stream {
            return Err(PlayerError::NonSeekableStream);
        }
        if let Some(ref metadata) = self.last_metadata &&
            let Some(ref duration) = metadata.duration &&
            duration < &time::Duration::new(time as u64, 0)
        {
            gstreamer::warning!(self.cat, obj = &self.player, "Trying to seek out of range");
            return Err(PlayerError::SeekOutOfRange);
        }

        // When the page explicitly seeks away from EOS, restore the
        // paused target before seeking so that a seek alone does not play.
        if self.at_eos.swap(false, Ordering::AcqRel) && self.paused.get() {
            self.player.pause();
        }
        let time = time * 1_000_000_000.;
        self.player
            .seek(gstreamer::ClockTime::from_nseconds(time as u64));
        Ok(())
    }

    pub fn set_volume(&mut self, volume: f64) -> Result<(), PlayerError> {
        if self.volume.get() == volume {
            return Ok(());
        }

        self.volume.set(volume);
        #[cfg(feature = "mse")]
        if let Some(filter) = &self.mse_volume {
            filter.set_property("volume", volume);
            return Ok(());
        }
        self.player.set_volume(volume);
        Ok(())
    }

    pub fn volume(&self) -> f64 {
        self.volume.get()
    }

    pub fn push_data(&mut self, data: Vec<u8>) -> Result<(), PlayerError> {
        if let Some(PlayerSource::Seekable(ref mut source)) = self.source {
            if self.enough_data.load(Ordering::Relaxed) {
                return Err(PlayerError::EnoughData);
            }
            return source
                .push_buffer(data)
                .map(|_| ())
                .map_err(|_| PlayerError::BufferPushFailed);
        }
        Err(PlayerError::BufferPushFailed)
    }

    pub fn set_src(&mut self, source: PlayerSource) {
        self.source = Some(source);
    }

    pub fn buffered(&self) -> Vec<Range<f64>> {
        let mut buffered_ranges = vec![];

        let Some(duration) = self
            .last_metadata
            .as_ref()
            .and_then(|metadata| metadata.duration)
        else {
            return buffered_ranges;
        };

        let pipeline = self.player.pipeline();
        let mut buffering = gstreamer::query::Buffering::new(gstreamer::Format::Percent);
        if pipeline.query(&mut buffering) {
            let ranges = buffering.ranges();
            for (start, end) in ranges {
                let start = (if let gstreamer::GenericFormattedValue::Percent(start) = start {
                    start.unwrap()
                } else {
                    gstreamer::format::Percent::from_percent(0)
                } / gstreamer::format::Percent::MAX) as f64 *
                    duration.as_secs_f64();
                let end = (if let gstreamer::GenericFormattedValue::Percent(end) = end {
                    end.unwrap()
                } else {
                    gstreamer::format::Percent::from_percent(0)
                } / gstreamer::format::Percent::MAX) as f64 *
                    duration.as_secs_f64();
                buffered_ranges.push(Range { start, end });
            }
        }

        buffered_ranges
    }

    pub fn seekable(&self) -> Vec<Range<f64>> {
        // if the servosrc is seekable, we should return the duration of the media
        if let Some(metadata) = self.last_metadata.as_ref() &&
            metadata.is_seekable &&
            let Some(duration) = metadata.duration
        {
            return vec![Range {
                start: 0.0,
                end: duration.as_secs_f64(),
            }];
        }

        // if the servosrc is not seekable, we should return the buffered range
        self.buffered()
    }

    fn set_stream(&mut self, stream: &MediaStreamId, only_stream: bool) -> Result<(), PlayerError> {
        debug_assert!(self.stream_type == StreamType::Stream);
        let Some(PlayerSource::Stream(ref source)) = self.source else {
            return Err(PlayerError::SetStreamFailed);
        };

        let stream = get_stream(stream).expect("Media streams registry does not contain such ID");
        let mut stream = stream.lock().unwrap();
        let Some(stream) = stream.as_mut_any().downcast_mut::<GStreamerMediaStream>() else {
            return Err(PlayerError::SetStreamFailed);
        };

        let playbin = self
            .player
            .pipeline()
            .dynamic_cast::<gstreamer::Pipeline>()
            .unwrap();
        let clock = gstreamer::SystemClock::obtain();
        playbin.set_base_time(*BACKEND_BASE_TIME);
        playbin.set_start_time(gstreamer::ClockTime::NONE);
        playbin.use_clock(Some(&clock));
        source
            .set_stream(stream, only_stream)
            .map_err(|_| PlayerError::SetStreamFailed)
    }

    fn set_audio_track(&mut self, stream_index: i32, enabled: bool) -> Result<(), PlayerError> {
        self.player
            .set_audio_track(stream_index)
            .map_err(|_| PlayerError::SetTrackFailed)?;
        self.player.set_audio_track_enabled(enabled);
        Ok(())
    }

    fn set_video_track(&mut self, stream_index: i32, enabled: bool) -> Result<(), PlayerError> {
        self.player
            .set_video_track(stream_index)
            .map_err(|_| PlayerError::SetTrackFailed)?;
        self.player.set_video_track_enabled(enabled);
        Ok(())
    }
}

macro_rules! notify(
    ($observer:expr_2021, $event:expr_2021) => {
        $observer.lock().unwrap().send($event)
    };
);

struct SeekChannel {
    sender: SeekLock,
    recv: GenericReceiver<SeekLockMsg>,
}

impl SeekChannel {
    fn new() -> Self {
        let (sender, recv) =
            generic_channel::channel::<SeekLockMsg>().expect("Couldn't create IPC channel");
        Self {
            sender: SeekLock {
                lock_channel: sender,
            },
            recv,
        }
    }

    fn sender(&self) -> SeekLock {
        self.sender.clone()
    }

    fn _await(&self) -> SeekLockMsg {
        self.recv.recv().unwrap()
    }
}

#[derive(MallocSizeOf)]
pub struct GStreamerPlayer {
    /// The player unique ID.
    id: usize,
    /// The ID of the client context this player belongs to.
    context_id: ClientContextId,
    /// Channel to communicate with the owner GStreamerBackend instance.
    #[conditional_malloc_size_of]
    backend_chan: Arc<Mutex<Sender<BackendMsg>>>,
    #[conditional_malloc_size_of]
    inner: RefCell<Option<Arc<Mutex<PlayerInner>>>>,
    #[conditional_malloc_size_of]
    observer: Arc<Mutex<GenericCallback<PlayerEvent>>>,
    #[ignore_malloc_size_of = "External Type"]
    audio_renderer: Option<Arc<Mutex<dyn AudioRenderer>>>,
    #[ignore_malloc_size_of = "External Type"]
    video_renderer: Option<Arc<Mutex<dyn VideoFrameRenderer>>>,
    #[ignore_malloc_size_of = "Shared media element playback counters"]
    video_counters: Option<Arc<VideoPlaybackCounters>>,
    /// Indicates whether the setup was succesfully performed and
    /// we are ready to consume a/v data.
    #[conditional_malloc_size_of]
    is_ready: Arc<Once>,
    /// Indicates whether the type of media stream to be played is a live stream.
    stream_type: StreamType,
    /// Decorator used to setup the video sink and process the produced frames.
    #[conditional_malloc_size_of]
    render: Arc<Mutex<GStreamerRender>>,
    /// Whether to enable download buffering. This is only enabled heuristically for some media,
    /// because it causes issues in certain situations. See <https://github.com/servo/servo/issues/23241>.
    download_buffering_enabled: AtomicBool,
}

/// downloadbuffer keeps the download in the user cache directory and it will
/// make the whole pipeline fail if it can't be accessed.
fn ensure_download_directory() -> bool {
    let cache_dir = glib::user_cache_dir();
    match std::fs::create_dir_all(&cache_dir) {
        Ok(()) => true,
        Err(error) => {
            gstreamer::warning!(
                gstreamer::DebugCategory::get("servoplayer").unwrap(),
                "Can't use cache dir {:?} ({}), won't be able to use progressive download",
                cache_dir,
                error
            );
            false
        },
    }
}

type VideoOutputObserver = fn(&str, bool, &str, &'static str);
static VIDEO_OUTPUT_OBSERVER: std::sync::OnceLock<VideoOutputObserver> = std::sync::OnceLock::new();

/// Observe the decoder name, hardware flag, output format and player type
/// once per decoder. No URL, frame or player reference escapes the pipeline.
pub fn observe_video_output(observer: VideoOutputObserver) {
    let _ = VIDEO_OUTPUT_OBSERVER.set(observer);
}

// GStreamer 1.26 decodebin3 can unblock the inputs of one stream collection
// concurrently from the first audio and video buffers. If one of those inputs
// has already seen EOS when its sibling finishes unblocking, decodebin3 drops
// the first stream's slot. That output never receives another flush on seek.
// Only defer that early EOS, never the buffers used for preroll.
#[derive(Default)]
struct InitialBuffers {
    in_flight: Mutex<usize>,
    delivered: std::sync::Condvar,
}

impl InitialBuffers {
    fn watch(self: &Arc<Self>, sink: &gstreamer::Pad) {
        use gstreamer::{EventType, PadProbeReturn, PadProbeType};

        let pending = self.clone();
        sink.add_probe(PadProbeType::BUFFER | PadProbeType::BUFFER_LIST, move |pad, _| {
            // The upstream pad is in push() now. Its IDLE probe fires when
            // the first buffer has cleared decodebin3, even on flow errors.
            if let Some(upstream) = pad.peer() {
                *pending.in_flight.lock().unwrap() += 1;
                let pending = pending.clone();
                upstream.add_probe(PadProbeType::IDLE, move |_, _| {
                    *pending.in_flight.lock().unwrap() -= 1;
                    pending.delivered.notify_all();
                    PadProbeReturn::Remove
                });
            }
            PadProbeReturn::Remove
        });

        let pending = self.clone();
        sink.add_probe(PadProbeType::EVENT_DOWNSTREAM, move |_, info| {
            if !info.event().is_some_and(|event| event.type_() == EventType::Eos) {
                return PadProbeReturn::Ok;
            }
            // Keep unusual decoders or teardown from stalling a streaming
            // thread indefinitely. No player state is accessed here.
            let _result = pending.delivered.wait_timeout_while(
                pending.in_flight.lock().unwrap(),
                time::Duration::from_millis(250),
                |count| *count != 0,
            );
            PadProbeReturn::Remove
        });
    }
}

fn preserve_seekable_inputs(pipeline: &gstreamer::Element) {
    let Some(bin) = pipeline.downcast_ref::<gstreamer::Bin>() else {
        return;
    };
    bin.connect_deep_element_added(|_, _, element| {
        if !element.factory().is_some_and(|f| f.name() == "urisourcebin") {
            return;
        }
        let pending = Arc::new(InitialBuffers::default());
        element.connect_pad_added(move |_, src| {
            if src.direction() == gstreamer::PadDirection::Src {
                // uridecodebin3 can link this pad in its own pad-added
                // handler before ours runs.
                if let Some(sink) = src.peer() {
                    pending.watch(&sink);
                } else {
                    let pending = pending.clone();
                    src.connect_linked(move |_, sink| pending.watch(sink));
                }
            }
        });
    });
}

/// VVdeC normally uses every logical CPU for *each* decoder. A separate
/// worker pool per video can otherwise dominate both thread count and memory
/// on workstations. Keep a caller's explicit thread count, including zero.
pub fn limit_vvc_workers(element: &gstreamer::Element) {
    let Some(property) = element.find_property("n-threads") else { return; };
    if property.value_type() != i32::static_type() ||
        !property.flags().contains(glib::ParamFlags::READWRITE) ||
        property.flags().contains(glib::ParamFlags::CONSTRUCT_ONLY) ||
        element.property::<i32>("n-threads") != -1
    {
        return;
    }
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get().min(8)) as i32;
    element.set_property("n-threads", threads);
}

// Report the decoder which actually emitted a frame. A factory added by
// decodebin may fail negotiation, so logging the element alone is misleading.
// The probe drops itself after one buffer and never logs media URLs or bytes.
fn configure_video_decoders(pipeline: &gstreamer::Element, source: &'static str) {
    let log = std::env::var_os("RUB_LOG").is_some();
    let observer = VIDEO_OUTPUT_OBSERVER.get().copied();
    let Some(bin) = pipeline.downcast_ref::<gstreamer::Bin>() else {
        return;
    };
    bin.connect_deep_element_added(move |_, _, element| {
        use gstreamer::ElementFactoryType as Kind;
        let Some(factory) = element.factory() else { return; };
        if !factory.has_type(Kind::DECODER | Kind::MEDIA_VIDEO) {
            return;
        }
        let decoder = factory.name();
        if decoder == "vvdec" {
            limit_vvc_workers(element);
        }
        if !log && observer.is_none() {
            return;
        }
        let Some(pad) = element.static_pad("src") else { return; };
        let hardware = factory.has_type(Kind::HARDWARE);
        pad.add_probe(gstreamer::PadProbeType::BUFFER, move |pad, _| {
            let caps = pad.current_caps();
            let format = caps.as_ref()
                .and_then(|caps| caps.structure(0))
                .and_then(|s| s.get::<&str>("format").ok())
                .unwrap_or("unknown");
            if let Some(observe) = observer {
                observe(decoder.as_str(), hardware, format, source);
            }
            if log {
                eprintln!(
                    "RUB media first frame pid={} source={source} decoder={decoder} hardware={hardware} format={format}",
                    std::process::id()
                );
            }
            gstreamer::PadProbeReturn::Remove
        });
    });
}

impl GStreamerPlayer {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: usize,
        context_id: &ClientContextId,
        backend_chan: Arc<Mutex<Sender<BackendMsg>>>,
        stream_type: StreamType,
        observer: GenericCallback<PlayerEvent>,
        video_renderer: Option<Arc<Mutex<dyn VideoFrameRenderer>>>,
        audio_renderer: Option<Arc<Mutex<dyn AudioRenderer>>>,
        gl_context: Box<dyn PlayerGLContext>,
    ) -> GStreamerPlayer {
        let _ = gstreamer::DebugCategory::new(
            "servoplayer",
            gstreamer::DebugColorFlags::empty(),
            Some("Servo player"),
        );

        Self {
            id,
            context_id: *context_id,
            backend_chan,
            inner: RefCell::new(None),
            observer: Arc::new(Mutex::new(observer)),
            audio_renderer,
            video_counters: video_renderer.as_ref().map(|_| Arc::default()),
            video_renderer,
            is_ready: Arc::new(Once::new()),
            stream_type,
            render: Arc::new(Mutex::new(GStreamerRender::new(gl_context))),
            download_buffering_enabled: AtomicBool::new(false),
        }
    }

    fn setup(&self) -> Result<(), PlayerError> {
        if self.inner.borrow().is_some() {
            return Ok(());
        }

        // Check that we actually have and can load the elements that we need to
        // make this work.
        for element in ["playbin3", "decodebin3", "queue"] {
            let is_loadable = gstreamer::ElementFactory::find(element)
                .is_some_and(|factory| factory.load().is_ok());
            if !is_loadable {
                return Err(PlayerError::Backend(format!(
                    "Missing dependency: {}",
                    element
                )));
            }
        }

        let player = gstreamer_play::Play::default();
        let signal_adapter = gstreamer_play::PlaySignalAdapter::new_sync_emit(&player);
        // The sync adapter delivers URI-loaded on GstPlay's private main
        // context. Remember that context, without keeping the player alive.
        let (context_tx, play_context) = mpsc::sync_channel(1);
        signal_adapter.connect_uri_loaded(move |_, _| {
            if let Some(context) = glib::MainContext::thread_default() {
                let _ = context_tx.try_send(context);
            }
        });
        let pipeline = player.pipeline();
        let source_kind = match self.stream_type {
            #[cfg(feature = "mse")]
            StreamType::MediaSource(_) => "mse",
            StreamType::Stream => "mediastream",
            StreamType::Seekable => "media",
        };
        configure_video_decoders(&pipeline, source_kind);
        if matches!(self.stream_type, StreamType::Seekable) {
            preserve_seekable_inputs(&pipeline);
        }

        // FIXME(#43421): The progressive downloading breaks playback on Android.
        if !cfg!(target_os = "android") &&
            self.download_buffering_enabled.load(Ordering::Relaxed) &&
            ensure_download_directory()
        {
            // Set player to perform progressive downloading. This will make the
            // player store the downloaded media in a local temporary file for
            // faster playback of already-downloaded chunks.
            let flags = pipeline.property_value("flags");
            let flags_class = match glib::FlagsClass::with_type(flags.type_()) {
                Some(flags) => flags,
                None => {
                    return Err(PlayerError::Backend(
                        "FlagsClass creation failed".to_owned(),
                    ));
                },
            };
            let flags_class = match flags_class.builder_with_value(flags) {
                Some(class) => class,
                None => {
                    return Err(PlayerError::Backend(
                        "FlagsClass creation failed".to_owned(),
                    ));
                },
            };
            let Some(flags) = flags_class.set_by_nick("download").build() else {
                return Err(PlayerError::Backend(
                    "FlagsClass creation failed".to_owned(),
                ));
            };
            pipeline.set_property_from_value("flags", &flags);
        }

        // The two appsrc streaming threads can negotiate independently.
        // With playbin's built-in soft volume, its playsink notification
        // and GstPlay's stream selection can lock playsink and playbin in
        // opposite order during initial preroll. Use a dedicated volume
        // element and the existing MSE queues for these streams.
        #[cfg(feature = "mse")]
        let mse_volume = if matches!(self.stream_type, StreamType::MediaSource(_)) {
            let flags = pipeline.property_value("flags");
            if let Some(class) = glib::FlagsClass::with_type(flags.type_())
                && let Ok(flags) = class.unset_by_nick(flags, "soft-volume")
                && let Ok(flags) = class.unset_by_nick(flags, "buffering")
            {
                pipeline.set_property_from_value("flags", &flags);
            } else {
                return Err(PlayerError::Backend("Cannot configure MediaSource playback".into()));
            }
            let filter = gstreamer::ElementFactory::make("volume")
                .build().map_err(|e| PlayerError::Backend(e.to_string()))?;
            pipeline.set_property("audio-filter", &filter);
            Some(filter)
        } else {
            None
        };

        // Set max size for the player buffer.
        pipeline.set_property("buffer-size", MAX_BUFFER_SIZE);
        pipeline.set_property("buffer-duration", BUFFER_DURATION_NS);

        // Set player position interval update to 0.5 seconds.
        let mut config = player.config();
        config.set_position_update_interval(500u32);
        player
            .set_config(config)
            .map_err(|e| PlayerError::Backend(e.to_string()))?;

        if let Some(ref audio_renderer) = self.audio_renderer {
            let audio_sink =
                gstreamer::ElementFactory::make("appsink")
                    .build()
                    .map_err(|error| {
                        PlayerError::Backend(format!("appsink creation failed: {error:?}"))
                    })?;

            pipeline.set_property("audio-sink", &audio_sink);

            let audio_sink = audio_sink.dynamic_cast::<gstreamer_app::AppSink>().unwrap();

            let weak_audio_renderer = Arc::downgrade(audio_renderer);

            audio_sink.set_callbacks(
                gstreamer_app::AppSinkCallbacks::builder()
                    .new_preroll(|_| Ok(gstreamer::FlowSuccess::Ok))
                    .new_sample(move |audio_sink| {
                        let sample = audio_sink
                            .pull_sample()
                            .map_err(|_| gstreamer::FlowError::Eos)?;
                        let buffer = sample.buffer_owned().ok_or(gstreamer::FlowError::Error)?;
                        let audio_info = sample
                            .caps()
                            .and_then(|caps| gstreamer_audio::AudioInfo::from_caps(caps).ok())
                            .ok_or(gstreamer::FlowError::Error)?;
                        let positions =
                            audio_info.positions().ok_or(gstreamer::FlowError::Error)?;

                        let Some(audio_renderer) = weak_audio_renderer.upgrade() else {
                            return Err(gstreamer::FlowError::Flushing);
                        };

                        for position in positions.iter() {
                            let buffer = buffer.clone();
                            let map = match buffer.into_mapped_buffer_readable() {
                                Ok(map) => map,
                                _ => {
                                    return Err(gstreamer::FlowError::Error);
                                },
                            };
                            let chunk = Box::new(GStreamerAudioChunk(map));
                            let channel = position.to_mask() as u32;

                            audio_renderer.lock().unwrap().render(chunk, channel);
                        }
                        Ok(gstreamer::FlowSuccess::Ok)
                    })
                    .build(),
            );
        }

        let video_sink = self.render.lock().unwrap().setup_video_sink(&pipeline)?;
        let video_drops = self.video_counters.as_ref().and_then(|counters| {
            VideoDropObserver::new(&pipeline, &video_sink, counters.clone())
        });

        // There's a known bug in gstreamer that may cause a wrong transition
        // to the ready state while setting the uri property:
        // https://cgit.freedesktop.org/gstreamer/gst-plugins-bad/commit/?id=afbbc3a97ec391c6a582f3c746965fdc3eb3e1f3
        // This may affect things like setting the config, so until the bug is
        // fixed, make sure that state dependent code happens before this line.
        // The estimated version for the fix is 1.14.5 / 1.15.1.
        // https://github.com/servo/servo/issues/22010#issuecomment-432599657
        let uri = match self.stream_type {
            #[cfg(feature = "mse")]
            StreamType::MediaSource(_) => "rubmse://stream".to_value(),
            StreamType::Stream => {
                register_servo_media_stream_src().map_err(|error| {
                    PlayerError::Backend(format!(
                        "servomediastreamsrc registration error: {error:?}"
                    ))
                })?;
                "mediastream://".to_value()
            },
            StreamType::Seekable => {
                register_servo_src().map_err(|error| {
                    PlayerError::Backend(format!("servosrc registration error: {error:?}"))
                })?;
                "servosrc://".to_value()
            },
        };
        player.set_property("uri", &uri);

        // No video_renderers no video
        if self.video_renderer.is_none() {
            player.set_video_track_enabled(false);
        }

        let frame_cache = Arc::new(Mutex::new(FrameCache::default()));
        let at_eos = Arc::new(AtomicBool::new(false));
        *self.inner.borrow_mut() = Some(Arc::new(Mutex::new(PlayerInner {
            player,
            signal_adapter: signal_adapter.clone(),
            play_context: Some(play_context),
            #[cfg(feature = "mse")]
            mse_volume,
            source: None,
            video_sink,
            _video_drops: video_drops,
            frame_cache: frame_cache.clone(),
            input_size: 0,
            seekable: true,
            play_state: gstreamer_play::PlayState::Stopped,
            paused: Cell::new(DEFAULT_PAUSED),
            at_eos: at_eos.clone(),
            can_resume: Cell::new(DEFAULT_CAN_RESUME),
            playback_rate: Cell::new(DEFAULT_PLAYBACK_RATE),
            muted: Cell::new(DEFAULT_MUTED),
            volume: Cell::new(DEFAULT_VOLUME),
            stream_type: self.stream_type,
            last_metadata: None,
            cat: gstreamer::DebugCategory::get("servoplayer").unwrap(),
            enough_data: Arc::new(AtomicBool::new(false)),
            seek_lock: None,
        })));

        let inner = self.inner.borrow();
        let inner = inner.as_ref().unwrap();
        let observer = self.observer.clone();
        // Handle `end-of-stream` signal.
        let cache = frame_cache.clone();
        signal_adapter.connect_end_of_stream(move |_| {
            cache.lock().unwrap().set_playing(false);
            at_eos.store(true, Ordering::Release);
            let _ = notify!(observer, PlayerEvent::EndOfStream);
        });

        let observer = self.observer.clone();
        // Handle `error` signal
        let cache = frame_cache.clone();
        signal_adapter.connect_error(move |_self, error, _details| {
            cache.lock().unwrap().set_playing(false);
            let _ = notify!(observer, PlayerEvent::Error(error.to_string()));
        });

        let weak_inner = Arc::downgrade(inner);
        let observer = self.observer.clone();
        // Handle `state-changed` signal.
        signal_adapter.connect_state_changed(move |_, play_state| {
            let Some(inner_clone) = weak_inner.upgrade() else {
                return;
            };
            {
                let mut player = inner_clone.lock().unwrap();
                player.play_state = play_state;
                let playing = play_state == gstreamer_play::PlayState::Playing && !player.paused.get();
                player.frame_cache.lock().unwrap().set_playing(playing);
            }

            let state = match play_state {
                gstreamer_play::PlayState::Buffering => Some(PlaybackState::Buffering),
                gstreamer_play::PlayState::Stopped => Some(PlaybackState::Stopped),
                gstreamer_play::PlayState::Paused => Some(PlaybackState::Paused),
                gstreamer_play::PlayState::Playing => Some(PlaybackState::Playing),
                _ => None,
            };
            if let Some(v) = state {
                let _ = notify!(observer, PlayerEvent::StateChanged(v));
            }
        });

        let observer = self.observer.clone();
        // Handle `position-update` signal.
        signal_adapter.connect_position_updated(move |_, position| {
            if let Some(seconds) = position.map(|p| p.seconds_f64()) {
                let _ = notify!(observer, PlayerEvent::PositionChanged(seconds));
            }
        });

        let observer = self.observer.clone();
        // Handle `seek-done` signal.
        signal_adapter.connect_seek_done(move |_, position| {
            let _ = notify!(observer, PlayerEvent::SeekDone(position.seconds_f64()));
        });

        // Handle `media-info-updated` signal.
        let weak_inner = Arc::downgrade(inner);
        let observer = self.observer.clone();
        signal_adapter.connect_media_info_updated(move |_, info| {
            let Ok(metadata) = metadata_from_media_info(info) else {
                return;
            };

            let Some(inner_clone) = weak_inner.upgrade() else {
                return;
            };
            let mut inner = inner_clone.lock().unwrap();

            if inner.last_metadata.as_ref() == Some(&metadata) {
                return;
            }

            // TODO: Workaround to generate expected `paused` state change event.
            // <https://github.com/servo/servo/issues/40740>
            let mut send_pause_event = false;

            if inner.last_metadata.is_none() {
                if metadata.is_seekable && inner.playback_rate.get() != DEFAULT_PLAYBACK_RATE {
                    // The `paused` state change event will be fired after the
                    // seek initiated by the playback rate change has
                    // completed.
                    inner.player.set_rate(inner.playback_rate.get());
                } else if inner.play_state == gstreamer_play::PlayState::Paused {
                    // We need to send the paused event for non seekable push streams.
                    send_pause_event = true;
                }
            }

            let new_duration = metadata.duration;
            let duration_changed = new_duration.is_some() &&
                inner
                    .last_metadata
                    .as_ref()
                    .is_some_and(|last_metadata| last_metadata.duration != new_duration);

            inner.last_metadata = Some(metadata.clone());
            gstreamer::info!(
                inner.cat,
                obj = &inner.player,
                "Metadata updated: {:?}",
                metadata
            );
            let _ = notify!(observer, PlayerEvent::MetadataUpdated(metadata));

            // We need to check this here because there is no guarantee that
            // duration-changed and media-info-updated come in the same order.
            // If the latter arrives before the former, it will look like the
            // new duration was the old one.
            if duration_changed {
                gstreamer::info!(
                    inner.cat,
                    obj = &inner.player,
                    "Duration changed with metadata: {:?}",
                    new_duration
                );
                let _ = notify!(observer, PlayerEvent::DurationChanged(new_duration));
            }

            if send_pause_event {
                let _ = notify!(observer, PlayerEvent::StateChanged(PlaybackState::Paused));
            }
        });

        // Handle `duration-changed` signal.
        let weak_inner = Arc::downgrade(inner);
        let observer = self.observer.clone();
        signal_adapter.connect_duration_changed(move |_, duration| {
            let duration = duration.map(|duration| {
                time::Duration::new(
                    duration.seconds(),
                    (duration.nseconds() % 1_000_000_000) as u32,
                )
            });

            let Some(inner_clone) = weak_inner.upgrade() else {
                return;
            };
            let mut inner = inner_clone.lock().unwrap();
            if let Some(ref mut metadata) = inner.last_metadata &&
                metadata.duration != duration
            {
                metadata.duration = duration;
                gstreamer::info!(
                    inner.cat,
                    obj = &inner.player,
                    "Duration changed: {:?}",
                    duration
                );
                let _ = notify!(observer, PlayerEvent::DurationChanged(duration));
            }
        });

        if let (Some(video_renderer), Some(counters)) =
            (self.video_renderer.clone(), self.video_counters.clone())
        {
            // Creates a closure that renders a frame using the video_renderer
            // Used in the preroll and sample callbacks
            let render_sample = {
                let render = self.render.clone();
                let observer = self.observer.clone();
                let weak_video_renderer = Arc::downgrade(&video_renderer);

                move |sample: gstreamer::Sample| {
                    let Some(frame) = render.lock().unwrap().get_frame_from_sample(sample, &frame_cache) else {
                        return Err(gstreamer::FlowError::Error);
                    };

                    match weak_video_renderer.upgrade() {
                        Some(video_renderer) => {
                            video_renderer.lock().unwrap().render(frame);
                        },
                        _ => {
                            return Err(gstreamer::FlowError::Flushing);
                        },
                    };

                    let _ = notify!(observer, PlayerEvent::VideoFrameUpdated);
                    Ok(gstreamer::FlowSuccess::Ok)
                }
            };

            // Set video_sink callbacks.
            inner.lock().unwrap().video_sink.set_callbacks(
                gstreamer_app::AppSinkCallbacks::builder()
                    .new_preroll({
                        let render_sample = render_sample.clone();
                        move |video_sink| {
                            render_sample(
                                video_sink
                                    .pull_preroll()
                                    .map_err(|_| gstreamer::FlowError::Eos)?,
                            )
                        }
                    })
                    .new_sample(move |video_sink| {
                        let result = render_sample(
                            video_sink
                                .pull_sample()
                                .map_err(|_| gstreamer::FlowError::Eos)?,
                        )?;
                        // Preroll is also delivered as the first playing sample.
                        // Count only a successful sample delivered to Servo.
                        counters.record_rendered();
                        Ok(result)
                    })
                    .build(),
            );
        };

        let (receiver, error_handler_id) = {
            let weak_inner = Arc::downgrade(inner);
            let inner = inner.lock().unwrap();
            let pipeline = inner.player.pipeline();

            let (sender, receiver) = mpsc::channel();

            let sender = Arc::new(Mutex::new(sender));
            let sender_clone = sender.clone();
            let is_ready_clone = self.is_ready.clone();
            let observer = self.observer.clone();
            pipeline.connect("source-setup", false, move |args| {
                let source = args[1].get::<gstreamer::Element>().unwrap();

                let inner_clone = weak_inner.upgrade()?;
                let mut inner = inner_clone.lock().unwrap();
                let source = match inner.stream_type {
                    #[cfg(feature = "mse")]
                    StreamType::MediaSource(id) => {
                        let sender = sender.clone();
                        let bound = crate::mse::MediaSource::bind(id, source);
                        is_ready_clone.call_once(|| {
                            let result = bound.as_ref().map(|_| ()).map_err(|e| {
                                PlayerError::Backend(format!("Media source setup failed: {e:?}"))
                            });
                            let _ = notify!(sender, result);
                        });
                        PlayerSource::MediaSource(bound.ok()?)
                    },
                    StreamType::Seekable => {
                        let servosrc = source
                            .dynamic_cast::<ServoSrc>()
                            .expect("Source element is expected to be a ServoSrc!");

                        if inner.input_size > 0 {
                            servosrc.set_size(inner.input_size as i64);
                        }
                        servosrc.set_seekable(inner.seekable);

                        let sender_clone = sender.clone();
                        let is_ready = is_ready_clone.clone();
                        let observer_ = observer.clone();
                        let observer__ = observer.clone();
                        let observer___ = observer.clone();
                        let weak_servosrc = servosrc.downgrade();
                        let enough_data_ = inner.enough_data.clone();
                        let enough_data__ = inner.enough_data.clone();
                        let seek_channel = Arc::new(Mutex::new(SeekChannel::new()));
                        inner.seek_lock = Some(seek_channel.lock().unwrap().sender());
                        servosrc.set_callbacks(
                            gstreamer_app::AppSrcCallbacks::builder()
                                .need_data(move |_, _| {
                                    // We block the caller of the setup method until we get
                                    // the first need-data signal, so we ensure that we
                                    // don't miss any data between the moment the client
                                    // calls setup and the player is actually ready to
                                    // get any data.
                                    is_ready.call_once(|| {
                                        let _ = sender_clone.lock().unwrap().send(Ok(()));
                                    });

                                    enough_data_.store(false, Ordering::Relaxed);
                                    let _ = notify!(observer_, PlayerEvent::NeedData);
                                })
                                .enough_data(move |_| {
                                    enough_data__.store(true, Ordering::Relaxed);
                                    let _ = notify!(observer__, PlayerEvent::EnoughData);
                                })
                                .seek_data(move |_, offset| {
                                    let Some(servosrc_) = weak_servosrc.upgrade() else {
                                        return false;
                                    };
                                    let (ret, ack_channel) = if servosrc_.set_seek_offset(offset) {
                                        let _ = notify!(
                                            observer___,
                                            PlayerEvent::SeekData(
                                                offset,
                                                seek_channel.lock().unwrap().sender()
                                            )
                                        );
                                        let (ret, ack_channel) =
                                            seek_channel.lock().unwrap()._await();
                                        (ret, Some(ack_channel))
                                    } else {
                                        (true, None)
                                    };

                                    if let Some(ack_channel) = ack_channel {
                                        servosrc_.set_seek_done();
                                        ack_channel.send(()).unwrap();
                                    }
                                    ret
                                })
                                .build(),
                        );

                        PlayerSource::Seekable(servosrc)
                    },
                    StreamType::Stream => {
                        let media_stream_src = source
                            .dynamic_cast::<ServoMediaStreamSrc>()
                            .expect("Source element is expected to be a ServoMediaStreamSrc!");
                        let sender_clone = sender.clone();
                        is_ready_clone.call_once(|| {
                            let _ = notify!(sender_clone, Ok(()));
                        });
                        PlayerSource::Stream(media_stream_src)
                    },
                };

                inner.set_src(source);

                None
            });

            let error_handler_id =
                signal_adapter.connect_error(move |signal_adapter, error, _details| {
                    let _ = notify!(sender_clone, Err(PlayerError::Backend(error.to_string())));
                    signal_adapter.play().stop();
                });

            inner.player.pause();

            (receiver, error_handler_id)
        };

        let result = receiver.recv().unwrap();
        glib::signal::signal_handler_disconnect(
            &inner.lock().unwrap().signal_adapter,
            error_handler_id,
        );
        result
    }
}

macro_rules! inner_player_proxy_getter {
    ($fn_name:ident, $return_type:ty, $default_value:expr_2021) => {
        fn $fn_name(&self) -> $return_type {
            if self.setup().is_err() {
                return $default_value;
            }

            let inner = self.inner.borrow();
            let inner = inner.as_ref().unwrap().lock().unwrap();
            inner.$fn_name()
        }
    };
}

macro_rules! inner_player_proxy {
    ($fn_name:ident, $return_type:ty) => {
        fn $fn_name(&self) -> Result<$return_type, PlayerError> {
            self.setup()?;
            let inner = self.inner.borrow();
            let mut inner = inner.as_ref().unwrap().lock().unwrap();
            inner.$fn_name()
        }
    };

    ($fn_name:ident, $arg1:ident, $arg1_type:ty) => {
        fn $fn_name(&self, $arg1: $arg1_type) -> Result<(), PlayerError> {
            self.setup()?;
            let inner = self.inner.borrow();
            let mut inner = inner.as_ref().unwrap().lock().unwrap();
            inner.$fn_name($arg1)
        }
    };

    ($fn_name:ident, $arg1:ident, $arg1_type:ty, $arg2:ident, $arg2_type:ty) => {
        fn $fn_name(&self, $arg1: $arg1_type, $arg2: $arg2_type) -> Result<(), PlayerError> {
            self.setup()?;
            let inner = self.inner.borrow();
            let mut inner = inner.as_ref().unwrap().lock().unwrap();
            inner.$fn_name($arg1, $arg2)
        }
    };
}

impl Player for GStreamerPlayer {
    fn video_playback_counters(&self) -> Option<Arc<VideoPlaybackCounters>> {
        self.video_counters.clone()
    }

    inner_player_proxy!(play, ());
    inner_player_proxy!(pause, ());
    inner_player_proxy_getter!(paused, bool, DEFAULT_PAUSED);
    inner_player_proxy_getter!(can_resume, bool, DEFAULT_CAN_RESUME);
    inner_player_proxy!(stop, ());
    inner_player_proxy!(end_of_stream, ());
    inner_player_proxy!(set_input_size, size, u64);
    inner_player_proxy!(set_seekable, seekable, bool);
    inner_player_proxy!(set_mute, muted, bool);
    inner_player_proxy_getter!(muted, bool, DEFAULT_MUTED);
    inner_player_proxy!(set_playback_rate, playback_rate, f64);
    inner_player_proxy_getter!(playback_rate, f64, DEFAULT_PLAYBACK_RATE);
    inner_player_proxy!(push_data, data, Vec<u8>);
    inner_player_proxy!(seek, time, f64);
    inner_player_proxy!(set_volume, volume, f64);
    inner_player_proxy_getter!(volume, f64, DEFAULT_VOLUME);
    inner_player_proxy_getter!(buffered, Vec<Range<f64>>, DEFAULT_TIME_RANGES);
    inner_player_proxy_getter!(seekable, Vec<Range<f64>>, DEFAULT_TIME_RANGES);
    inner_player_proxy!(set_stream, stream, &MediaStreamId, only_stream, bool);
    inner_player_proxy!(set_audio_track, stream_index, i32, enabled, bool);
    inner_player_proxy!(set_video_track, stream_index, i32, enabled, bool);

    fn set_download_buffering_enabled(&self, enable: bool) -> Result<(), PlayerError> {
        // We can't use the default implementation because we need to set the
        // download_buffering_enabled flag before calling setup, which is where
        // the "download" flag is set on the pipeline. That has to happen before
        // the URI is set.
        self.download_buffering_enabled
            .store(enable, Ordering::Relaxed);
        self.setup()?;
        Ok(())
    }

    fn render_use_gl(&self) -> bool {
        self.render.lock().unwrap().is_gl()
    }
}

impl MediaInstance for GStreamerPlayer {
    fn get_id(&self) -> usize {
        self.id
    }

    fn mute(&self, val: bool) -> Result<(), MediaInstanceError> {
        self.set_mute(val).map_err(|_| MediaInstanceError)
    }

    fn suspend(&self) -> Result<(), MediaInstanceError> {
        self.pause().map_err(|_| MediaInstanceError)
    }

    fn resume(&self) -> Result<(), MediaInstanceError> {
        if !self.can_resume() {
            return Ok(());
        }

        self.play().map_err(|_| MediaInstanceError)
    }
}

/// GstPlay.stop() is asynchronous. Drain the stop request on its own GLib
/// context and quiesce the pipeline before dropping the last reference.
/// GstPlay through 1.28.7 can try to flush a cleared API bus on a second
/// dispose. The fallback below still forces a join if teardown races a seek.
fn stop_pipeline(inner: &Mutex<PlayerInner>) -> bool {
    let (context, pipeline) = {
        let mut inner = inner.lock().unwrap();
        let Some(context) = inner.play_context.take() else {
            return false;
        };
        (context, inner.player.pipeline())
    };
    // Do not hold the inner lock while GstPlay processes pending signals.
    let Ok(context) = context.recv_timeout(time::Duration::from_millis(50)) else {
        return false;
    };
    if context.is_owner() {
        return false;
    }
    let (tx, rx) = mpsc::sync_channel(1);
    let idle = glib::idle_source_new(
        Some("RUB media shutdown"),
        glib::Priority::DEFAULT_IDLE,
        move || {
            let stopped = pipeline.set_state(gstreamer::State::Null).is_ok()
                && pipeline.current_state() == gstreamer::State::Null;
            let _ = tx.try_send(stopped);
            glib::ControlFlow::Break
        },
    );
    idle.attach(Some(&context));
    let stopped = rx
        .recv_timeout(time::Duration::from_millis(250))
        .unwrap_or(false);
    idle.destroy();
    stopped
}

impl Drop for GStreamerPlayer {
    fn drop(&mut self) {
        let _ = self.stop();
        let (tx_ack, rx_ack) = mpsc::channel();
        let _ = self
            .backend_chan
            .lock()
            .unwrap()
            .send(BackendMsg::Shutdown {
                context: self.context_id,
                id: self.id,
                tx_ack,
            });
        let _ = rx_ack.recv();
        // We dispose the GstPlay from this thread while we still have a
        // reference, so that the GstPlay thread join happens here. Otherwise,
        // if the last reference was held by a GstPlay message being posted, the
        // GstPlay dispose would be done from its own thread and it would be
        // freed while still in use. Besides, the seek_data can be blocked
        // waiting for the script thread, which is this one, busy disposing the
        // player. We release it first so that the join does not wait forever.
        if let Some(inner) = self.inner.borrow_mut().take() {
            let seek_lock = inner.lock().unwrap().seek_lock.take();
            let (ack_sender, _ack_receiver) =
                generic_channel::channel::<()>().expect("Couldn't create IPC channel");
            if let Some(seek_lock) = seek_lock {
                let _ = seek_lock.lock_channel.send((false, ack_sender));
            }
            let inner = if stop_pipeline(&inner) {
                match Arc::try_unwrap(inner) {
                    Ok(mutex) => {
                        let state = mutex.into_inner().unwrap();
                        if state.play_state == gstreamer_play::PlayState::Stopped
                            && state.player.ref_count() == 1
                        {
                            // Drop the last player reference here on the script
                            // thread, before the signal adapter and video sink.
                            drop(state);
                            return;
                        }
                        Arc::new(Mutex::new(state))
                    }
                    Err(inner) => inner,
                }
            } else {
                inner
            };
            let player = inner.lock().unwrap().player.clone();
            // This code below can be reverted once we ensure we are using the
            // code at
            // https://gitlab.freedesktop.org/gstreamer/gstreamer/-/merge_requests/13022
            // SAFETY: nobody uses the player after this moment. Handlers keep weak refs.
            unsafe {
                player.run_dispose();
            }
            // Let's ensure the safety we claim above.
            let unique = Arc::try_unwrap(inner).is_ok();
            let play_refs = player.ref_count();
            if !unique || play_refs > 1 {
                gstreamer::error!(
                    gstreamer::DebugCategory::get("servoplayer").unwrap(),
                    "GStreamerPlayer drop: inner is not unique or player has other references, there be dragons!"
                );
                debug_assert!(
                    false,
                    "GStreamerPlayer drop: inner is not unique or player has other references"
                );
            }
        }
    }
}

#[cfg(test)]
mod quality_tests {
    use super::*;
    use gstreamer::{ClockTime, MessageType, State};

    #[test]
    fn first_buffer_is_in_flight_until_the_downstream_chain_returns() {
        use gstreamer::{Buffer, FlowSuccess, Pad, PadDirection};

        gstreamer::init().unwrap();
        let pending = Arc::new(InitialBuffers::default());
        let counts = Arc::new(Mutex::new(Vec::new()));
        let seen = counts.clone();
        let probe = pending.clone();
        let sink = Pad::builder(PadDirection::Sink)
            .chain_function(move |_, _, _| {
                seen.lock().unwrap().push(*probe.in_flight.lock().unwrap());
                Ok(FlowSuccess::Ok)
            })
            .build();
        let src = Pad::builder(PadDirection::Src).build();
        src.set_active(true).unwrap();
        sink.set_active(true).unwrap();
        src.link(&sink).unwrap();
        pending.watch(&sink);
        src.push_event(gstreamer::event::StreamStart::new("test"));
        let segment = gstreamer::FormattedSegment::<ClockTime>::new();
        src.push_event(gstreamer::event::Segment::new(&segment));
        for _ in 0..2 {
            src.push(Buffer::new()).unwrap();
            assert_eq!(*pending.in_flight.lock().unwrap(), 0);
        }
        src.push_event(gstreamer::event::Eos::new());
        assert_eq!(*counts.lock().unwrap(), vec![1, 0]);
        src.set_active(false).unwrap();
        sink.set_active(false).unwrap();
    }

    #[test]
    fn counts_real_sink_drops_once_and_survives_pause() {
        gstreamer::init().unwrap();
        let pipeline = gstreamer::parse::launch(
            "appsrc name=input format=time caps=video/x-raw,format=GRAY8,width=16,height=16,framerate=100/1 \
             ! appsink name=output sync=true qos=true max-lateness=1000000",
        )
        .unwrap()
        .downcast::<gstreamer::Pipeline>()
        .unwrap();
        let source = pipeline
            .by_name("input")
            .unwrap()
            .downcast::<gstreamer_app::AppSrc>()
            .unwrap();
        let sink = pipeline
            .by_name("output")
            .unwrap()
            .downcast::<gstreamer_app::AppSink>()
            .unwrap();
        let counters = Arc::new(VideoPlaybackCounters::default());
        let _subscription =
            VideoDropObserver::new(pipeline.upcast_ref(), &sink, counters.clone()).unwrap();
        let rendered = counters.clone();
        sink.set_callbacks(
            gstreamer_app::AppSinkCallbacks::builder()
                .new_sample(move |sink| {
                    sink.pull_sample().map_err(|_| gstreamer::FlowError::Eos)?;
                    // A slow consumer causes the following buffers to miss
                    // real display deadlines without simulating QoS messages.
                    std::thread::sleep(time::Duration::from_millis(80));
                    rendered.record_rendered();
                    Ok(gstreamer::FlowSuccess::Ok)
                })
                .build(),
        );
        pipeline.set_state(State::Playing).unwrap();
        for i in 0..16 {
            let mut buffer = gstreamer::Buffer::with_size(256).unwrap();
            let frame = buffer.get_mut().unwrap();
            frame.set_pts(ClockTime::from_mseconds(10 * i));
            frame.set_duration(ClockTime::from_mseconds(10));
            source.push_buffer(buffer).unwrap();
        }
        source.end_of_stream().unwrap();
        let message = pipeline.bus().unwrap().timed_pop_filtered(
            ClockTime::from_seconds(5),
            &[MessageType::Eos, MessageType::Error],
        );
        let stats = sink.property::<gstreamer::Structure>("stats");
        let playing = counters.snapshot();
        let _ = pipeline.set_state(State::Paused);
        let _ = pipeline.set_state(State::Null);
        assert_eq!(message.map(|msg| msg.type_()), Some(MessageType::Eos));
        let rendered = stats.get::<u64>("rendered").unwrap();
        let dropped = stats.get::<u64>("dropped").unwrap();
        assert!(rendered > 0 && dropped > 0, "{stats}");
        assert_eq!(rendered + dropped, 16);
        assert_eq!(playing, (16, dropped as u32));
        assert_eq!(counters.snapshot(), playing);
    }
}
