/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Coded frames remain in decode order. DOM time ranges and removal use
//! presentation time, which can differ for video with reordered frames.

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::{Arc, Mutex, Weak};

use gstreamer as gst;
use gstreamer_app as app;

use super::parser::{CodedFrame, Kind};
use super::{AppendOptions, NANOS, State};

#[derive(Clone)]
struct Frame {
    start: u64,
    end: u64,
    random_access: bool,
    caps: gst::Caps,
    data: gst::Buffer,
}

pub(super) struct Track {
    owner: u64,
    kind: Kind,
    caps: gst::Caps,
    frames: BTreeMap<u64, Frame>,
    cursor: u64,
    waiting: bool,
    needs_key_frame: bool,
    bytes: usize,
    pub app: Option<app::AppSrc>,
}

impl Track {
    pub fn new(owner: u64, kind: Kind, caps: gst::Caps) -> Self {
        Self {
            owner,
            kind,
            caps,
            frames: BTreeMap::new(),
            cursor: 0,
            waiting: false,
            needs_key_frame: true,
            bytes: 0,
            app: None,
        }
    }

    pub fn owner(&self) -> u64 {
        self.owner
    }
    pub fn cost(&self) -> (usize, usize) {
        (self.bytes, self.frames.len())
    }

    pub fn append(&mut self, mut frame: CodedFrame, offset: i128, options: AppendOptions) {
        let start = frame.pts as i128 + offset;
        let end = start + frame.duration as i128;
        let key = self.kind == Kind::Audio
            || !frame.buffer.flags().contains(gst::BufferFlags::DELTA_UNIT);
        if start < 0
            || end >= u64::MAX as i128
            || start as f64 / NANOS < options.window_start
            || end as f64 / NANOS > options.window_end
        {
            self.needs_key_frame = true;
            return;
        }
        if self.needs_key_frame && !key {
            return;
        }
        self.needs_key_frame = false;
        let (start, end) = (start as u64, end as u64);
        let dts = frame
            .dts
            .map(|v| v as i128 + offset)
            .filter(|v| (0..u64::MAX as i128).contains(v))
            .map(|v| v as u64);
        let data = frame.buffer.make_mut();
        data.set_pts(gst::ClockTime::from_nseconds(start));
        data.set_dts(dts.map(gst::ClockTime::from_nseconds));
        data.set_duration(gst::ClockTime::from_nseconds(frame.duration));
        self.bytes += frame.buffer.size();
        let frame = Frame {
            start,
            end,
            random_access: key,
            caps: frame.caps,
            data: frame.buffer,
        };
        if let Some(old) = self.frames.insert(dts.unwrap_or(start), frame) {
            self.bytes -= old.data.size();
        }
    }

    pub fn reset_decoder(&mut self) {
        self.needs_key_frame = true;
    }

    pub fn remove(&mut self, start: f64, end: f64) {
        // Keep dependent samples out until the next random access point.
        let mut dependent = false;
        self.frames.retain(|_, frame| {
            if frame.random_access {
                dependent = false;
            }
            if (start..end).contains(&(frame.start as f64 / NANOS)) {
                dependent = true;
            }
            if dependent {
                self.bytes -= frame.data.size();
            }
            !dependent
        });
    }

    pub fn end(&self) -> f64 {
        self.frames.values().map(|f| f.end).max().unwrap_or(0) as f64 / NANOS
    }

    pub fn ranges(&self) -> Vec<Range<f64>> {
        let mut sorted = self
            .frames
            .values()
            .map(|f| f.start..f.end)
            .collect::<Vec<_>>();
        sorted.sort_unstable_by_key(|r| r.start);
        let mut ranges: Vec<Range<f64>> = Vec::new();
        for range in sorted {
            let (start, end) = (range.start as f64 / NANOS, range.end as f64 / NANOS);
            if let Some(prev) = ranges.last_mut()
                && start <= prev.end + 0.001
            {
                prev.end = prev.end.max(end);
            } else {
                ranges.push(start..end);
            }
        }
        ranges
    }

    fn seek(&mut self, time: u64) {
        self.cursor = self
            .frames
            .iter()
            .rev()
            .find(|(_, frame)| frame.random_access && frame.start <= time)
            .map(|(dts, _)| *dts)
            .unwrap_or_default();
        self.waiting = false;
    }

    pub fn create_app(&mut self, session: &Arc<Mutex<State>>) -> app::AppSrc {
        let src = app::AppSrc::builder()
            .caps(&self.caps)
            .format(gst::Format::Time)
            .stream_type(app::AppStreamType::Seekable)
            .max_bytes(1)
            .build();
        let kind = self.kind;
        let state = Arc::downgrade(session);
        let seek_state = state.clone();
        src.set_callbacks(
            app::AppSrcCallbacks::builder()
                .need_data(move |_, _| feed(&state, kind, true))
                .seek_data(move |_, time| {
                    let Some(state) = seek_state.upgrade() else {
                        return false;
                    };
                    let mut state = state.lock().unwrap();
                    let Some(track) = state.tracks.get_mut(&kind) else {
                        return false;
                    };
                    track.seek(time);
                    true
                })
                .build(),
        );
        self.app = Some(src.clone());
        src
    }
}

pub(super) fn feed(state: &Weak<Mutex<State>>, kind: Kind, requested: bool) {
    let Some(state) = state.upgrade() else {
        return;
    };
    let (src, next) = {
        let mut state = state.lock().unwrap();
        let ended = state.ended;
        let Some(track) = state.tracks.get_mut(&kind) else {
            return;
        };
        if !requested && !track.waiting {
            return;
        }
        let Some(src) = track.app.clone() else {
            return;
        };
        let next = track.frames.range(track.cursor..).next();
        track.waiting = next.is_none() && !ended;
        if track.waiting {
            return;
        }
        let frame = next.map(|(dts, frame)| {
            track.cursor = dts.saturating_add(1);
            frame.clone()
        });
        (src, frame)
    };
    // Never call into GStreamer while holding the state mutex. A synchronous
    // state transition or a flushing seek can re-enter the callbacks above.
    if let Some(frame) = next {
        if src.caps().as_ref() != Some(&frame.caps) {
            src.set_caps(Some(&frame.caps));
        }
        let _ = src.push_buffer(frame.data);
    } else {
        let _ = src.end_of_stream();
    }
}

pub(super) fn intersect<'a>(tracks: impl Iterator<Item = &'a Track>) -> Vec<Range<f64>> {
    tracks
        .map(Track::ranges)
        .reduce(|left, right| {
            let mut result = Vec::new();
            let (mut i, mut j) = (0, 0);
            while let (Some(a), Some(b)) = (left.get(i), right.get(j)) {
                let range = a.start.max(b.start)..a.end.min(b.end);
                if !range.is_empty() {
                    result.push(range);
                }
                if a.end <= b.end { i += 1 } else { j += 1 }
            }
            result
        })
        .unwrap_or_default()
}
