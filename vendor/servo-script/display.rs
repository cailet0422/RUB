/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Reflect native window state in a single-process embedder's media queries.
//! Never share a DOM object or a native window across threads.

use std::sync::LazyLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use parking_lot::Mutex;
use rustc_hash::FxHashMap;
use servo_base::id::WebViewId;
pub use style::servo::media_features::DisplayState;

static STATES: LazyLock<Mutex<FxHashMap<WebViewId, DisplayState>>> =
    LazyLock::new(Default::default);
static GENERATION: AtomicUsize = AtomicUsize::new(1);

/// Record only states that differ from the default. Pass Normal on detach.
pub fn update(view: WebViewId, state: DisplayState) {
    let mut states = STATES.lock();
    let previous = if state == DisplayState::Normal {
        states.remove(&view)
    } else {
        states.insert(view, state)
    };
    if previous.unwrap_or_default() != state {
        GENERATION.fetch_add(1, Ordering::Release);
    }
}

/// In a steady state the rendering loop only pays for one atomic load.
pub(crate) fn generation() -> usize {
    GENERATION.load(Ordering::Acquire)
}

pub(crate) fn current(view: WebViewId) -> DisplayState {
    STATES.lock().get(&view).copied().unwrap_or_default()
}
