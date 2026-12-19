/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Bounded, in-memory Media Source Extensions playback. A single parser
//! worker demuxes appends. Each audio/video track feeds a seekable appsrc
//! in the ordinary Servo player so the clock, sinks and decoders are shared.

mod parser;
mod source;
mod track;

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, Weak, mpsc};

use gst::prelude::*;
use gstreamer as gst;

use parser::{Batch, Format, Kind, Parser};
pub(crate) use source::Source;
use track::Track;

const NANOS: f64 = 1_000_000_000.0;
const MAX_SESSIONS: usize = 8;
const MAX_FRAMES: usize = 65_536;
const MAX_BUFFER: usize = 48 * 1024 * 1024;
pub const MAX_APPEND: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    InvalidState,
    NotSupported,
    QuotaExceeded,
    Decode,
}

#[derive(Clone, Copy)]
pub struct AppendOptions {
    pub timestamp_offset: f64,
    pub window_start: f64,
    pub window_end: f64,
    pub sequence: bool,
}

impl Default for AppendOptions {
    fn default() -> Self {
        Self {
            timestamp_offset: 0.0,
            window_start: 0.0,
            window_end: f64::INFINITY,
            sequence: false,
        }
    }
}

// Explicitly selected factories such as appsrc and volume do not participate
// in decoder autoplugging. A partial Windows runtime can omit these plugins.
fn required_elements_available() -> bool {
    static AVAILABLE: LazyLock<bool> = LazyLock::new(|| {
        ["appsrc", "appsink", "playbin3", "decodebin3", "volume"]
            .into_iter()
            .all(|name| gst::ElementFactory::find(name).is_some_and(|f| f.load().is_ok()))
    });
    *AVAILABLE
}

fn format(mime: &str) -> Result<Format, Error> {
    let media_type = mime
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    if !matches!(
        media_type.as_str(),
        "audio/mp4" | "video/mp4" | "audio/webm" | "video/webm"
    ) || !required_elements_available()
        || matches!(crate::query_media_type(mime), crate::SupportsMediaType::No)
    {
        return Err(Error::NotSupported);
    }
    // The file player also accepts MPEG-4 Part 2 and other MP4 audio tags.
    // The coded frame parser below accepts only AAC/Opus audio in MP4.
    let parsed = mime
        .parse::<crate::Mime>()
        .map_err(|_| Error::NotSupported)?;
    if parsed.get_parameter("codecs").is_some_and(|codecs| {
        codecs.split(',').map(str::trim).any(|codec| {
            codec.starts_with("mp4v")
                || (codec.starts_with("mp4a.") && !codec.starts_with("mp4a.40."))
        })
    }) {
        return Err(Error::NotSupported);
    }
    Ok(Format {
        webm: media_type.ends_with("/webm"),
        audio_only: media_type.starts_with("audio/"),
    })
}

pub fn is_type_supported(mime: &str) -> bool {
    format(mime).is_ok()
}

type Session = Arc<Mutex<State>>;
type Registry = HashMap<u64, Weak<Mutex<State>>>;
type Job = Box<dyn FnOnce() + Send>;
static REGISTRY: LazyLock<Mutex<Registry>> = LazyLock::new(Mutex::default);
static WORKER: LazyLock<Option<mpsc::SyncSender<Job>>> = LazyLock::new(|| {
    let (tx, rx) = mpsc::sync_channel::<Job>(4);
    std::thread::Builder::new()
        .name("MSE parser".into())
        .spawn(move || {
            for job in rx {
                job();
            }
        })
        .ok()
        .map(|_| tx)
});

struct BufferState {
    format: Format,
    parser: Option<Parser>,
    generation: u64,
    pending: usize,
    active: bool,
}

struct State {
    source: gst::glib::WeakRef<Source>,
    buffers: BTreeMap<u64, BufferState>,
    next_buffer: u64,
    tracks: BTreeMap<Kind, Track>,
    duration: f64,
    ended: bool,
    attached: bool,
    // Once playbin has seen no-more-pads, reusing a removed track's pad
    // name would leave the old decoder branch connected.
    tracks_started: bool,
}

impl State {
    fn end(&self) -> f64 {
        self.tracks.values().map(Track::end).fold(0.0, f64::max)
    }

    fn check_quota(&self, bytes: usize, frames: usize) -> Result<(), Error> {
        let (bytes, frames) = self
            .tracks
            .values()
            .map(Track::cost)
            .fold((bytes, frames), |(a, b), (c, d)| (a + c, b + d));
        let pending = self.buffers.values().map(|b| b.pending).sum::<usize>();
        if bytes + pending > MAX_BUFFER || frames > MAX_FRAMES {
            Err(Error::QuotaExceeded)
        } else {
            Ok(())
        }
    }

    fn commit(&mut self, owner: u64, batch: Batch, options: AppendOptions) -> Result<f64, Error> {
        let bytes = batch.frames.iter().map(|f| f.buffer.size()).sum::<usize>();
        self.check_quota(bytes, batch.frames.len())?;
        // Validate the complete initialization segment before changing any
        // track. A second buffer may not take ownership of another's samples.
        if batch.tracks.iter().any(|(kind, _)| {
            self.tracks
                .get(kind)
                .map_or(self.tracks_started, |t| t.owner() != owner)
        }) {
            return Err(Error::NotSupported);
        }
        for (kind, caps) in batch.tracks {
            self.tracks
                .entry(kind)
                .or_insert_with(|| Track::new(owner, kind, caps));
        }
        let active = self.tracks.values().any(|t| t.owner() == owner);
        self.buffers
            .get_mut(&owner)
            .ok_or(Error::InvalidState)?
            .active = active;
        if active && self.duration.is_nan() {
            self.duration = f64::INFINITY;
        }
        let offset = (options.timestamp_offset * NANOS) as i128;
        let offset = if options.sequence {
            offset.saturating_sub(batch.frames.iter().map(|f| f.pts).min().unwrap_or(0) as i128)
        } else {
            offset
        };
        let offset = offset.clamp(-(u64::MAX as i128), u64::MAX as i128);
        for frame in batch.frames {
            self.tracks
                .get_mut(&frame.kind)
                .ok_or(Error::Decode)?
                .append(frame, offset, options);
        }
        let end = self
            .tracks
            .values()
            .filter(|t| t.owner() == owner)
            .map(Track::end)
            .fold(0.0, f64::max);
        if end > self.duration {
            self.duration = end;
        }
        Ok(if options.sequence {
            end.max(options.timestamp_offset)
        } else {
            options.timestamp_offset
        })
    }
}

#[derive(Clone)]
pub struct MediaSource {
    id: u64,
    state: Session,
}

/// A handle is created after the browser has resolved a document-local object
/// URL. GstPlay only sees a constant internal URI, never the object URL.
impl MediaSource {
    pub fn new() -> Result<Self, Error> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        if !required_elements_available() {
            return Err(Error::NotSupported);
        }
        source::register()?;
        let mut registry = REGISTRY.lock().unwrap();
        registry.retain(|_, v| v.strong_count() > 0);
        if registry.len() >= MAX_SESSIONS {
            return Err(Error::QuotaExceeded);
        }
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let state = Arc::new(Mutex::new(State {
            source: gst::glib::WeakRef::new(),
            buffers: BTreeMap::new(),
            next_buffer: 0,
            tracks: BTreeMap::new(),
            duration: f64::NAN,
            ended: false,
            attached: false,
            tracks_started: false,
        }));
        registry.insert(id, Arc::downgrade(&state));
        Ok(Self { id, state })
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    pub(crate) fn bind(id: u64, element: gst::Element) -> Result<Source, Error> {
        let source = element
            .downcast::<Source>()
            .map_err(|_| Error::NotSupported)?;
        let state = REGISTRY
            .lock()
            .unwrap()
            .get(&id)
            .and_then(Weak::upgrade)
            .ok_or(Error::InvalidState)?;
        let mut state = state.lock().unwrap();
        if state.attached {
            return Err(Error::InvalidState);
        }
        state.source.set(Some(&source));
        state.attached = true;
        Ok(source)
    }

    pub fn detach(&self) {
        REGISTRY.lock().unwrap().remove(&self.id);
        let (tracks, buffers) = {
            let mut state = self.state.lock().unwrap();
            state.attached = false;
            state.source.set(None);
            (
                std::mem::take(&mut state.tracks),
                std::mem::take(&mut state.buffers),
            )
        };
        // Drop GStreamer objects without holding the state mutex.
        drop((tracks, buffers));
    }

    pub fn add_source_buffer(&self, mime: &str) -> Result<SourceBuffer, Error> {
        let format = format(mime)?;
        let mut state = self.state.lock().unwrap();
        if !state.attached || state.ended {
            return Err(Error::InvalidState);
        }
        if state.buffers.len() >= 2 || state.tracks_started {
            return Err(Error::QuotaExceeded);
        }
        state.next_buffer += 1;
        let id = state.next_buffer;
        state.buffers.insert(
            id,
            BufferState {
                format,
                parser: None,
                generation: 0,
                pending: 0,
                active: false,
            },
        );
        Ok(SourceBuffer {
            owner: id,
            media: self.clone(),
        })
    }

    pub fn remove_source_buffer(&self, buffer: &SourceBuffer) -> Result<(), Error> {
        if buffer.media.id != self.id {
            return Err(Error::InvalidState);
        }
        let mut state = self.state.lock().unwrap();
        let removed = state
            .buffers
            .remove(&buffer.owner)
            .ok_or(Error::InvalidState)?;
        let mut tracks = Vec::new();
        for kind in [Kind::Video, Kind::Audio] {
            if state
                .tracks
                .get(&kind)
                .is_some_and(|t| t.owner() == buffer.owner)
                && let Some(track) = state.tracks.remove(&kind)
            {
                tracks.push(track);
            }
        }
        drop(state);
        drop(removed);
        for track in tracks {
            if let Some(app) = track.app {
                let _ = app.end_of_stream();
            }
        }
        self.refresh()
    }

    pub fn buffered(&self) -> Vec<Range<f64>> {
        track::intersect(self.state.lock().unwrap().tracks.values())
    }

    pub fn duration(&self) -> f64 {
        self.state.lock().unwrap().duration
    }

    pub fn set_duration(&self, duration: f64) -> Result<(), Error> {
        let mut state = self.state.lock().unwrap();
        if !state.attached
            || state.ended
            || duration.is_nan()
            || duration < state.end()
            || state.buffers.values().any(|b| b.pending > 0)
        {
            return Err(Error::InvalidState);
        }
        state.duration = duration;
        drop(state);
        self.refresh()
    }

    pub fn end_of_stream(&self) -> Result<(), Error> {
        let mut state = self.state.lock().unwrap();
        if !state.attached || state.ended || state.buffers.values().any(|b| b.pending > 0) {
            return Err(Error::InvalidState);
        }
        state.ended = true;
        state.duration = state.end();
        drop(state);
        self.refresh()
    }

    fn refresh(&self) -> Result<(), Error> {
        let (source, apps, duration) = {
            let mut state = self.state.lock().unwrap();
            if !state.attached {
                return Err(Error::InvalidState);
            }
            if state.tracks.is_empty() || !state.buffers.values().all(|buf| buf.active) {
                return Ok(());
            }
            let source = state.source.upgrade().ok_or(Error::InvalidState)?;
            state.tracks_started = true;
            let apps = state
                .tracks
                .iter_mut()
                .map(|(kind, track)| {
                    let fresh = track.app.is_none();
                    let app = track
                        .app
                        .clone()
                        .unwrap_or_else(|| track.create_app(&self.state));
                    (*kind, app, fresh)
                })
                .collect::<Vec<_>>();
            let nanos = (state.duration * NANOS) as u64;
            (
                source,
                apps,
                (nanos < u64::MAX).then(|| gst::ClockTime::from_nseconds(nanos)),
            )
        };
        // Install all pads before the first one starts producing buffers.
        let group = gst::GroupId::next();
        for (i, (_, app, fresh)) in apps.iter().enumerate() {
            app.set_duration(duration);
            if *fresh {
                source.add_track(i, app, group)?;
            }
        }
        if apps.iter().any(|(_, _, fresh)| *fresh) {
            source.no_more_pads();
        }
        for (kind, app, fresh) in apps {
            if fresh {
                app.sync_state_with_parent().map_err(|_| Error::Decode)?;
            }
            track::feed(&Arc::downgrade(&self.state), kind, false);
        }
        Ok(())
    }
}

#[derive(Clone)]
pub struct SourceBuffer {
    owner: u64,
    media: MediaSource,
}

impl SourceBuffer {
    pub fn is_active(&self) -> bool {
        self.media
            .state
            .lock()
            .unwrap()
            .buffers
            .get(&self.owner)
            .is_some_and(|b| b.active)
    }

    pub fn buffered(&self) -> Vec<Range<f64>> {
        let state = self.media.state.lock().unwrap();
        track::intersect(state.tracks.values().filter(|t| t.owner() == self.owner))
    }

    pub fn change_type(&self, mime: &str) -> Result<(), Error> {
        let format = format(mime)?;
        let mut state = self.media.state.lock().unwrap();
        let buffer = state
            .buffers
            .get_mut(&self.owner)
            .ok_or(Error::InvalidState)?;
        if buffer.pending > 0 {
            return Err(Error::InvalidState);
        }
        if buffer.format.audio_only != format.audio_only {
            return Err(Error::NotSupported);
        }
        buffer.format = format;
        let parser = buffer.parser.take();
        state.ended = false;
        for track in state
            .tracks
            .values_mut()
            .filter(|t| t.owner() == self.owner)
        {
            track.reset_decoder();
        }
        drop(state);
        drop(parser);
        Ok(())
    }

    pub fn abort(&self) {
        let mut state = self.media.state.lock().unwrap();
        if let Some(buffer) = state.buffers.get_mut(&self.owner) {
            buffer.generation = buffer.generation.wrapping_add(1);
            buffer.pending = 0;
            // A demuxer may still hold the first bytes of an incomplete
            // box or block. A subsequent initialization must start clean.
            let parser = buffer.parser.take();
            for track in state
                .tracks
                .values_mut()
                .filter(|t| t.owner() == self.owner)
            {
                track.reset_decoder();
            }
            drop(state);
            drop(parser);
        }
    }

    pub fn remove(&self, start: f64, end: f64) -> Result<(), Error> {
        let mut state = self.media.state.lock().unwrap();
        let buffer = state.buffers.get(&self.owner).ok_or(Error::InvalidState)?;
        if buffer.pending > 0 {
            return Err(Error::InvalidState);
        }
        state.ended = false;
        for track in state
            .tracks
            .values_mut()
            .filter(|t| t.owner() == self.owner)
        {
            track.remove(start, end);
        }
        Ok(())
    }

    pub fn append(
        &self,
        data: Vec<u8>,
        options: AppendOptions,
        callback: impl FnOnce(Result<f64, Error>) + Send + 'static,
    ) -> Result<(), Error> {
        if data.len() > MAX_APPEND {
            return Err(Error::QuotaExceeded);
        }
        let sender = WORKER.as_ref().ok_or(Error::InvalidState)?;
        let mut state = self.media.state.lock().unwrap();
        state.check_quota(data.len(), 0)?;
        let buffer = state
            .buffers
            .get_mut(&self.owner)
            .ok_or(Error::InvalidState)?;
        if buffer.pending > 0 {
            return Err(Error::InvalidState);
        }
        buffer.pending = data.len().max(1);
        let generation = buffer.generation;
        let this = self.clone();
        if sender
            .try_send(Box::new(move || {
                let result = this.parse(generation, data, options);
                callback(result);
            }))
            .is_err()
        {
            buffer.pending = 0;
            return Err(Error::QuotaExceeded);
        }
        state.ended = false;
        Ok(())
    }

    fn parse(&self, generation: u64, data: Vec<u8>, options: AppendOptions) -> Result<f64, Error> {
        let (parser, format) = {
            let mut state = self.media.state.lock().unwrap();
            let buffer = state
                .buffers
                .get_mut(&self.owner)
                .filter(|b| b.generation == generation)
                .ok_or(Error::InvalidState)?;
            (buffer.parser.take(), buffer.format)
        };
        let result = (|| {
            let mut parser = match parser {
                Some(parser) => parser,
                None => Parser::new(format)?,
            };
            let batch = parser.append(data)?;
            Ok((parser, batch))
        })();
        let offset = {
            let mut state = self.media.state.lock().unwrap();
            let buffer = state
                .buffers
                .get_mut(&self.owner)
                .filter(|b| b.generation == generation)
                .ok_or(Error::InvalidState)?;
            buffer.pending = 0;
            let (parser, batch) = result?;
            buffer.parser = Some(parser);
            state.commit(self.owner, batch, options)?
        };
        self.media.refresh()?;
        Ok(offset)
    }
}
