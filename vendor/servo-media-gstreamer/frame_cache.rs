/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Reuse packed BGRA storage only after all consumers have released it.
//! Each player reserves both slots together. A single UHD stream fits in
//! the process budget, or four 1080p streams. No decoder surfaces are kept.
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

const BUDGET: usize = 64 * 1024 * 1024;
static RESERVED: AtomicUsize = AtomicUsize::new(0);

// Keep fetch_update for the crate's Rust 1.88 minimum.
#[allow(deprecated)]
fn reserve(total: &AtomicUsize, needed: usize) -> bool {
    needed <= BUDGET
        && total
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |used| {
                used.checked_add(needed).filter(|next| *next <= BUDGET)
            })
            .is_ok()
}

#[derive(Default)]
pub(super) struct FrameCache {
    playing: bool,
    reserved: usize,
    previous: Option<Arc<Vec<u8>>>,
    current: Option<Arc<Vec<u8>>>,
}

impl FrameCache {
    pub(super) fn set_playing(&mut self, playing: bool) {
        self.playing = playing;
        if !playing {
            self.clear();
        }
    }

    pub(super) fn clear(&mut self) {
        self.previous = None;
        self.current = None;
        if self.reserved != 0 {
            RESERVED.fetch_sub(self.reserved, Ordering::Relaxed);
            self.reserved = 0;
        }
    }

    // The latest frame is usually still held by the element and WebRender.
    // An older frame can also be live, e.g. in drawImage or WebGPU. In that
    // case, drop only our reference and allocate normally.
    pub(super) fn take(&mut self) -> Option<Vec<u8>> {
        self.previous.take().and_then(Arc::into_inner)
    }

    pub(super) fn remember(&mut self, bytes: &Arc<Vec<u8>>) {
        if !self.playing {
            return;
        }
        let needed = bytes.capacity().saturating_mul(2);
        if self.reserved != needed {
            self.clear();
            if !reserve(&RESERVED, needed) {
                return;
            }
            self.reserved = needed;
        }
        self.previous = self.current.replace(bytes.clone());
    }
}

impl Drop for FrameCache {
    fn drop(&mut self) {
        self.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn players_share_a_fixed_budget() {
        // A private counter keeps this independent of other tests using playback.
        let total = AtomicUsize::new(0);
        let pair = 2 * 1920 * 1080 * 4;
        for _ in 0..4 {
            assert!(reserve(&total, pair));
        }
        assert!(!reserve(&total, pair));
        assert_eq!(total.load(Ordering::Relaxed), 4 * pair);
        total.fetch_sub(pair, Ordering::Relaxed);
        assert!(reserve(&total, pair));
        assert!(!reserve(&total, usize::MAX));
    }

    #[test]
    fn only_unshared_playing_frames_are_recycled() {
        let mut frames = FrameCache::default();
        let first = Arc::new(vec![1; 64]);
        frames.remember(&first);
        assert_eq!(Arc::strong_count(&first), 1);
        frames.set_playing(true);
        frames.remember(&first);
        frames.remember(&Arc::new(vec![2; 64]));
        assert!(frames.take().is_none());
        assert_eq!(first.as_slice(), &[1; 64]);
        frames.remember(&Arc::new(vec![3; 64]));
        let in_flight = frames.take().unwrap();
        assert_eq!(in_flight, vec![2; 64]);
        let current = frames.current.as_ref().map(Arc::downgrade).unwrap();
        frames.set_playing(false);
        assert!(current.upgrade().is_none());
        // A conversion started before pause must not refill the cache.
        let late = Arc::new(in_flight);
        frames.remember(&late);
        assert_eq!(Arc::strong_count(&late), 1);
        assert_eq!(frames.reserved, 0);
        assert_eq!(first.as_slice(), &[1; 64]);
    }
}
