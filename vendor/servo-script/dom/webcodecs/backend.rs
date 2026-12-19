/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! The worker is the only owner of the native pipeline. Nothing here accesses
//! DOM objects or JS memory. Factories come from fixed lists, never page text.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app::{AppSink, AppSrc};
use gstreamer_video as video;
use video::prelude::*;

mod audio;
mod codecs;
pub(super) use audio::{AudioConfig, AudioFrame, MAX_CHANNELS, MAX_RATE};
pub(super) use codecs::{Config, Key, MAX_DESCRIPTION, Preference};

pub(super) const MAX_CHUNK: usize = 16 * 1024 * 1024;
pub(super) const MAX_QUEUE: usize = 64 * 1024 * 1024;
pub(super) const MAX_DIMENSION: u32 = 4096;
pub(super) const MAX_PIXELS: u32 = 4096 * 2304;
pub(super) const MAX_PENDING: usize = 128;
const MAX_DECODERS: usize = 8;
const MAX_STORAGE: usize = 384 * 1024 * 1024;
static STORAGE: AtomicUsize = AtomicUsize::new(0);
static DECODERS: AtomicUsize = AtomicUsize::new(0);

/// Account for buffers both in flight and held by script, including clones.
pub(super) struct Storage(Vec<u8>);

// Keep compatibility with Servo's Rust 1.88 minimum (fetch_update was
// renamed in later releases).
#[allow(deprecated)]
fn reserve(counter: &AtomicUsize, amount: usize, maximum: usize) -> bool {
    counter
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
            n.checked_add(amount).filter(|&n| n <= maximum)
        })
        .is_ok()
}

impl Storage {
    pub(super) fn zeroed(len: usize) -> Option<Self> {
        if !reserve(&STORAGE, len, MAX_STORAGE) {
            return None;
        }
        let mut bytes = vec![];
        if bytes.try_reserve_exact(len).is_err() {
            STORAGE.fetch_sub(len, Ordering::Relaxed);
            return None;
        }
        bytes.resize(len, 0);
        Some(Self(bytes))
    }
    pub(super) fn bytes_mut(&mut self) -> &mut [u8] {
        &mut self.0
    }
}
impl AsRef<[u8]> for Storage {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}
impl Drop for Storage {
    fn drop(&mut self) {
        STORAGE.fetch_sub(self.0.len(), Ordering::Relaxed);
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Timing {
    pub timestamp: i64,
    pub duration: Option<u64>,
}
#[derive(Clone)]
pub(super) struct Chunk {
    pub key: bool,
    pub timing: Timing,
    pub data: Arc<Storage>,
}
impl AsRef<[u8]> for Chunk {
    fn as_ref(&self) -> &[u8] {
        self.data.as_ref().as_ref()
    }
}

pub(super) struct Frame {
    pub width: u32,
    pub height: u32,
    pub timing: Timing,
    pub data: Arc<Storage>,
}

#[derive(Debug, Clone, Copy)]
pub(super) enum Failure {
    Unsupported,
    Limit,
    Encoding,
}

pub(super) enum Settings {
    Video(Config),
    Audio(AudioConfig),
}
pub(super) enum Command {
    Configure(Option<Settings>),
    Decode(Chunk),
    Flush,
}

pub(super) enum Reply {
    Dequeued(usize),
    Frame(Frame),
    Audio(AudioFrame),
    Flushed,
    Failed(Failure),
}

type Notify = Box<dyn Fn(Reply) + Send>;
type Job = (Command, Notify);

pub(super) struct Worker {
    tx: mpsc::SyncSender<Job>,
    state: Arc<WorkerState>,
}

#[derive(Default)]
struct WorkerState {
    cancelled: AtomicBool,
    failed: AtomicBool,
}

impl WorkerState {
    fn fail(&self, notify: &Notify, error: Failure) {
        if !self.cancelled.load(Ordering::Acquire) {
            self.failed.store(true, Ordering::Release);
            notify(Reply::Failed(error));
        }
    }
}

struct WorkerSlot;
impl Drop for WorkerSlot {
    fn drop(&mut self) {
        DECODERS.fetch_sub(1, Ordering::Relaxed);
    }
}

impl Worker {
    pub(super) fn start() -> Result<Self, Failure> {
        if !reserve(&DECODERS, 1, MAX_DECODERS) {
            return Err(Failure::Limit);
        }
        let slot = WorkerSlot;
        let (tx, rx) = mpsc::sync_channel(MAX_PENDING);
        let state = Arc::new(WorkerState::default());
        let token = state.clone();
        std::thread::Builder::new()
            .name("WebCodecs decoder".into())
            .spawn(move || {
                let _slot = slot;
                run(rx, token);
            })
            .map_err(|_| Failure::Limit)?;
        Ok(Self { tx, state })
    }

    pub(super) fn send(&self, command: Command, notify: Notify) -> Result<(), Failure> {
        match self.tx.try_send((command, notify)) {
            Ok(()) => Ok(()),
            // A failure closes the decoder on its script thread. It can
            // race subsequent synchronous decode/flush calls. Those calls
            // must observe that same queued error, not a spurious quota
            // failure caused by the receiver going away.
            Err(_) if self.state.failed.load(Ordering::Acquire) => Ok(()),
            Err(mpsc::TrySendError::Full(_)) => Err(Failure::Limit),
            Err(mpsc::TrySendError::Disconnected(_)) => Err(Failure::Encoding),
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.state.cancelled.store(true, Ordering::Release);
    }
}

fn run(rx: mpsc::Receiver<Job>, state: Arc<WorkerState>) {
    let cancelled = &state.cancelled;
    let mut config = None;
    let mut pipeline: Option<Pipeline> = None;
    let mut observer: Option<Notify> = None;
    let mut last_job = Instant::now();
    while !cancelled.load(Ordering::Acquire) {
        // Don't permanently root a decoder that has been abandoned. Decoders
        // with frame reordering may retain a few pictures until the next job.
        if !pipeline.as_ref().is_some_and(|p| !p.pending.is_empty())
            || last_job.elapsed() > Duration::from_secs(5)
        {
            observer = None;
        }
        let job = if let Some(notify) = &observer {
            let idle = last_job.elapsed() > Duration::from_millis(250);
            match rx.recv_timeout(Duration::from_millis(if idle { 50 } else { 4 })) {
                Ok(job) => job,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if let Some(p) = &mut pipeline
                        && let Err(e) = p.poll(notify, cancelled)
                    {
                        state.fail(notify, e);
                        break;
                    }
                    continue;
                }
                Err(_) => break,
            }
        } else {
            let Ok(job) = rx.recv() else { break };
            job
        };
        let (command, notify) = job;
        if cancelled.load(Ordering::Acquire) {
            break;
        }
        let result = (|| {
            match command {
                Command::Configure(next) => {
                    if let Some(mut old) = pipeline.take() {
                        old.finish(&notify, cancelled)?;
                    }
                    config = Some(next.ok_or(Failure::Unsupported)?);
                }
                Command::Decode(chunk) => {
                    if pipeline.is_none() {
                        pipeline = Some(Pipeline::open(config.as_ref().ok_or(Failure::Encoding)?)?);
                    }
                    let stream = pipeline.as_mut().ok_or(Failure::Encoding)?;
                    let size = chunk.as_ref().len();
                    stream.push(chunk, &notify, cancelled)?;
                    notify(Reply::Dequeued(size));
                    stream.poll(&notify, cancelled)?;
                }
                Command::Flush => {
                    if let Some(mut stream) = pipeline.take() {
                        stream.finish(&notify, cancelled)?;
                    }
                    notify(Reply::Flushed);
                }
            }
            Ok(())
        })();
        if let Err(e) = result {
            state.fail(&notify, e);
            break;
        }
        last_job = Instant::now();
        observer = Some(notify);
    }
}

// Hardware can report an unsupported profile asynchronously, after a successful
// state change. Keep a bounded reference to the initial access units, only
// until the first picture. The payload is already charged to STORAGE.
struct StartupRetry {
    software: Config,
    units: Vec<Chunk>,
    bytes: usize,
}

struct Pipeline {
    retry: Option<StartupRetry>,
    decoder: &'static str,
    gst: gst::Pipeline,
    src: AppSrc,
    sink: AppSink,
    bus: gst::Bus,
    pending: VecDeque<(gst::ClockTime, Timing)>,
    produced: bool,
    audio: bool,
}
impl Drop for Pipeline {
    fn drop(&mut self) {
        let _ = self.gst.set_state(gst::State::Null);
    }
}

impl Pipeline {
    fn open(config: &Settings) -> Result<Self, Failure> {
        let backup = match config {
            Settings::Video(v) => v.fallback(),
            Settings::Audio(_) => None,
        };
        let Some(software) = backup else {
            return Self::build(config);
        };
        match Self::build(config) {
            Ok(mut pipeline) => {
                pipeline.retry = Some(StartupRetry {
                    software,
                    units: Vec::new(),
                    bytes: 0,
                });
                Ok(pipeline)
            }
            Err(_) => Self::build(&Settings::Video(software)),
        }
    }

    fn build(config: &Settings) -> Result<Self, Failure> {
        let pipeline = gst::Pipeline::new();
        let (parser, decoder, convert, caps) = match config {
            Settings::Video(v) => (v.parser, v.decoder, "videoconvert", v.caps()),
            Settings::Audio(a) => (a.parser, a.decoder, "audioconvert", a.caps()),
        };
        let audio = matches!(config, Settings::Audio(_));
        let src = AppSrc::builder()
            .format(gst::Format::Time)
            .caps(&caps)
            .max_bytes(MAX_CHUNK as u64)
            .block(false)
            .build();
        let raw_caps = if audio {
            audio::raw_caps()
        } else {
            gst::Caps::builder("video/x-raw")
                .field("format", "RGBA")
                .field("width", gst::IntRange::<i32>::new(1, MAX_DIMENSION as i32))
                .field("height", gst::IntRange::<i32>::new(1, MAX_DIMENSION as i32))
                .build()
        };
        let sink = AppSink::builder()
            .caps(&raw_caps)
            .sync(false)
            .max_buffers(2)
            .wait_on_eos(false)
            .build();
        let mut chain = vec![src.clone().upcast::<gst::Element>()];
        for name in [parser, Some(decoder), Some(convert)].into_iter().flatten() {
            let element = gst::ElementFactory::make(name)
                .build()
                .map_err(|_| Failure::Unsupported)?;
            if name == "vvdec" {
                servo_media_gstreamer::player::limit_vvc_workers(&element);
            }
            chain.push(element);
        }
        chain.push(sink.clone().upcast());
        pipeline
            .add_many(&chain)
            .map_err(|_| Failure::Unsupported)?;
        gst::Element::link_many(&chain).map_err(|_| Failure::Unsupported)?;
        let bus = pipeline.bus().ok_or(Failure::Encoding)?;
        let result = Self {
            gst: pipeline,
            decoder,
            retry: None,
            src,
            sink,
            bus,
            pending: VecDeque::new(),
            produced: false,
            audio,
        };
        result
            .gst
            .set_state(gst::State::Playing)
            .map_err(|_| Failure::Encoding)?;
        Ok(result)
    }

    // Never retry after a frame was delivered, on quota/cancellation, or when
    // script explicitly requested a particular acceleration mode. Replaying
    // internally must not emit a second Dequeued event to the script thread.
    fn retry_startup(
        &mut self,
        error: Failure,
        notify: &Notify,
        cancelled: &AtomicBool,
    ) -> Result<(), Failure> {
        if self.produced || !matches!(error, Failure::Encoding) || cancelled.load(Ordering::Acquire)
        {
            return Err(error);
        }
        let retry = self.retry.take().ok_or(error)?;
        let _ = self.gst.set_state(gst::State::Null);
        *self = Self::build(&Settings::Video(retry.software))?;
        for unit in retry.units {
            if cancelled.load(Ordering::Acquire) {
                return Err(error);
            }
            self.push_unit(unit, notify, cancelled)?;
        }
        Ok(())
    }

    fn poll(&mut self, notify: &Notify, cancelled: &AtomicBool) -> Result<(), Failure> {
        if let Err(e) = self.drain(notify, cancelled, false) {
            self.retry_startup(e, notify, cancelled)?;
        }
        Ok(())
    }

    fn push(
        &mut self,
        chunk: Chunk,
        notify: &Notify,
        cancelled: &AtomicBool,
    ) -> Result<(), Failure> {
        if let Some(retry) = self.retry.as_mut() {
            if retry.units.len() < 16 && chunk.as_ref().len() <= MAX_CHUNK - retry.bytes {
                retry.bytes += chunk.as_ref().len();
                retry.units.push(chunk.clone());
            } else {
                self.retry = None;
            }
        }
        if let Err(e) = self.push_unit(chunk, notify, cancelled) {
            self.retry_startup(e, notify, cancelled)?;
        }
        Ok(())
    }

    fn push_unit(
        &mut self,
        chunk: Chunk,
        notify: &Notify,
        cancelled: &AtomicBool,
    ) -> Result<(), Failure> {
        let start = Instant::now();
        while self.src.current_level_bytes() >= self.src.max_bytes()
            || self.pending.len() >= MAX_PENDING
        {
            self.drain(notify, cancelled, false)?;
            if start.elapsed() > Duration::from_secs(5) {
                return Err(Failure::Limit);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        // GStreamer clock values are unsigned nanoseconds. Use a common offset
        // for negative timestamps, retaining the exact input values separately.
        let time = chunk.timing;
        let ns = (i128::from(time.timestamp) + (1i128 << 53)) * 1000;
        let pts = gst::ClockTime::from_nseconds(ns.clamp(0, i128::from(u64::MAX - 1)) as u64);
        let key = chunk.key;
        let mut buffer = gst::Buffer::from_slice(chunk);
        let header = buffer.get_mut().ok_or(Failure::Encoding)?;
        header.set_pts(pts);
        if let Some(ns) = time.duration.and_then(|n| n.checked_mul(1000)) {
            header.set_duration(gst::ClockTime::from_nseconds(ns));
        }
        if !key {
            header.set_flags(gst::BufferFlags::DELTA_UNIT);
        }
        self.src
            .push_buffer(buffer)
            .map_err(|_| Failure::Encoding)?;
        self.pending.push_back((pts, time));
        Ok(())
    }

    fn finish(&mut self, notify: &Notify, cancelled: &AtomicBool) -> Result<(), Failure> {
        if let Err(e) = self.flush(notify, cancelled) {
            self.retry_startup(e, notify, cancelled)?;
            self.flush(notify, cancelled)?;
        }
        Ok(())
    }

    fn flush(&mut self, notify: &Notify, cancelled: &AtomicBool) -> Result<(), Failure> {
        self.src.end_of_stream().map_err(|_| Failure::Encoding)?;
        self.drain(notify, cancelled, true)?;
        if !self.produced {
            return Err(Failure::Encoding);
        }
        Ok(())
    }

    fn drain(&mut self, notify: &Notify, cancelled: &AtomicBool, eos: bool) -> Result<(), Failure> {
        let start = Instant::now();
        let wait = if eos {
            gst::ClockTime::from_mseconds(10)
        } else {
            gst::ClockTime::ZERO
        };
        loop {
            if cancelled.load(Ordering::Acquire) || start.elapsed() > Duration::from_secs(10) {
                return Err(Failure::Encoding);
            }
            while let Some(message) = self.bus.pop() {
                if matches!(message.view(), gst::MessageView::Error(_)) {
                    return Err(Failure::Encoding);
                }
            }
            if let Some(sample) = self.sink.try_pull_sample(wait) {
                let buffer = sample.buffer().ok_or(Failure::Encoding)?;
                let index = self
                    .pending
                    .iter()
                    .position(|(pts, _)| Some(*pts) == buffer.pts())
                    .unwrap_or(0);
                let (_, timing) = self.pending.remove(index).ok_or(Failure::Encoding)?;
                if self.audio {
                    notify(Reply::Audio(audio::copy_audio(&sample, timing)?));
                } else {
                    notify(Reply::Frame(Self::copy_frame(sample, timing)?));
                }
                if !self.produced && std::env::var_os("RUB_LOG").is_some() {
                    eprintln!("RUB WebCodecs first sample decoder={}", self.decoder);
                }
                self.produced = true;
                self.retry = None;
            } else if !eos || self.sink.is_eos() {
                return Ok(());
            }
        }
    }

    fn copy_frame(sample: gst::Sample, timing: Timing) -> Result<Frame, Failure> {
        let info = video::VideoInfo::from_caps(sample.caps().ok_or(Failure::Encoding)?)
            .map_err(|_| Failure::Encoding)?;
        let (width, height) = (info.width(), info.height());
        if info.format() != video::VideoFormat::Rgba || !valid_size(width, height) {
            return Err(Failure::Encoding);
        }
        let buffer = sample.buffer().ok_or(Failure::Encoding)?;
        let frame = video::VideoFrameRef::from_buffer_ref_readable(buffer, &info)
            .map_err(|_| Failure::Encoding)?;
        let stride = usize::try_from(*frame.plane_stride().first().ok_or(Failure::Encoding)?)
            .map_err(|_| Failure::Encoding)?;
        let row = width as usize * 4;
        if stride < row {
            return Err(Failure::Encoding);
        }
        let input = frame.plane_data(0).map_err(|_| Failure::Encoding)?;
        let mut storage = Storage::zeroed(row * height as usize).ok_or(Failure::Limit)?;
        for (i, dst) in storage.bytes_mut().chunks_exact_mut(row).enumerate() {
            let start = i.checked_mul(stride).ok_or(Failure::Encoding)?;
            dst.copy_from_slice(
                input
                    .get(start..)
                    .and_then(|s| s.get(..row))
                    .ok_or(Failure::Encoding)?,
            );
        }
        Ok(Frame {
            width,
            height,
            timing,
            data: Arc::new(storage),
        })
    }
}

pub(super) fn valid_size(width: u32, height: u32) -> bool {
    (1..=MAX_DIMENSION).contains(&width)
        && (1..=MAX_DIMENSION).contains(&height)
        && width * height <= MAX_PIXELS
}
