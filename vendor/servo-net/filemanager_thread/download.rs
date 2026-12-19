/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Read a memory-only Blob for a trusted hyperlink without another Fetch.
//! Keep only a weak index of the in-process stores. Each request must present
//! the correct store's live claim and the creator's actual origin.

use std::io::{self, Read};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Weak};

use bytes::{Buf, Bytes};
use net_traits::blob_url_store::{UrlWithBlobClaim, parse_blob_url};
use parking_lot::Mutex;

use super::{FileImpl, FileManagerStore};

const MAX_BLOB: usize = 256 * 1024 * 1024;

static STORES: Mutex<Vec<Weak<FileManagerStore>>> = Mutex::new(Vec::new());

pub(super) fn register(store: &Arc<FileManagerStore>) {
    let mut stores = STORES.lock();
    stores.retain(|store| store.strong_count() != 0);
    stores.push(Arc::downgrade(store));
}

pub struct MemoryDownload(Bytes);

impl MemoryDownload {
    /// Snapshot an immutable reference during activation. Revocation before
    /// the click denies the download. Revocation after the click cannot
    /// interrupt the worker. No filesystem paths can cross this boundary.
    pub fn open(url: &UrlWithBlobClaim) -> Option<Self> {
        let claim = url.token()?;
        if url.scheme() != "blob"
            || parse_blob_url(url).ok()? != claim.file_id
            || url.url().origin() != claim.origin
            || !matches!(claim.origin.scheme(), Some("http" | "https"))
        {
            return None;
        }
        for store in STORES.lock().iter().filter_map(Weak::upgrade) {
            let entries = store.entries.read();
            let Some(entry) = entries.get(&claim.file_id) else {
                continue;
            };
            if entry.origin != claim.origin || !entry.is_valid_url.load(Ordering::Acquire) {
                return None;
            }
            if !entry.outstanding_tokens.contains(&claim.token) {
                return None;
            }
            let FileImpl::Memory { bytes, .. } = &entry.file_impl else {
                return None;
            };
            return (bytes.len() <= MAX_BLOB).then(|| Self(bytes.clone()));
        }
        None
    }

    pub fn remaining(&self) -> usize {
        self.0.len()
    }
}

impl Read for MemoryDownload {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let n = out.len().min(self.remaining());
        self.0.copy_to_slice(&mut out[..n]);
        Ok(n)
    }
}
