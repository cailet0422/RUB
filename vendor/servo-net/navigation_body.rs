/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Transfer top-level binary navigation bodies to a registered browser host.
//! Only hand out the consumer *after* Fetch's response checks. The sender
//! stops polling Hyper when the reader pauses, declines, or closes the tab.
//! No URL is fetched twice and the page never receives attachment contents.

use std::io::{self, Read};
use std::sync::OnceLock;
use std::time::Duration;

use bytes::{Buf, Bytes};
use content_security_policy::Destination;
use futures::TryStreamExt;
use http::{Method, StatusCode, header};
use net_traits::http_status::HttpStatus;
use net_traits::request::{Request, RequestMode};
use net_traits::response::Response;
use servo_base::id::WebViewId;
use tokio::sync::mpsc;

type Receiver = Box<dyn Fn(NavigationBody) + Send + Sync>;
static RECEIVE: OnceLock<Receiver> = OnceLock::new();

/// Install once on the browser's network process. Drop the offered reader to
/// reject a navigation. Read on a dedicated file worker, never on an async task.
pub fn set_receiver(callback: impl Fn(NavigationBody) + Send + Sync + 'static) {
    assert!(
        RECEIVE.set(Box::new(callback)).is_ok(),
        "duplicate navigation receiver"
    );
}

pub struct NavigationBody {
    pub view: WebViewId,
    pub url: String,
    pub content_type: String,
    pub disposition: String,
    pub content_length: Option<u64>,
    pub user_activation: bool,
    pub inline_pdf: bool,
    stream: mpsc::Receiver<Chunk>,
    available: Bytes,
    finished: bool,
}

pub(crate) enum Chunk {
    Data(Bytes),
    Finished,
}

impl Read for NavigationBody {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() || self.finished {
            return Ok(0);
        }
        while self.available.is_empty() {
            match self.stream.blocking_recv() {
                Some(Chunk::Data(bytes)) => self.available = bytes,
                Some(Chunk::Finished) => {
                    self.finished = true;
                    return Ok(0);
                }
                // An interrupted response must never become a completed file.
                None => {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "Incomplete response",
                    ));
                }
            }
        }
        let count = self.available.len().min(out.len());
        out[..count].copy_from_slice(&self.available[..count]);
        self.available.advance(count);
        Ok(count)
    }
}

impl NavigationBody {
    pub(crate) fn prepare(
        request: &Request,
        response: &mut Response,
    ) -> Option<(Self, mpsc::Sender<Chunk>)> {
        if RECEIVE.get().is_none()
            || request.destination != Destination::Document
            || request.mode != RequestMode::Navigate
            || !matches!(request.method, Method::GET | Method::POST)
            || request.synchronous
            || !request.integrity_metadata.is_empty()
            || request.history_navigation
            || request.preload_id.is_some()
            || response.status != StatusCode::OK
            || response.is_network_error()
            || !matches!(request.current_url().scheme(), "http" | "https")
        {
            return None;
        }
        let view = request.target_webview_id?;
        let disposition = response
            .headers
            .get(header::CONTENT_DISPOSITION)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default();
        let attachment = disposition
            .split(';')
            .next()?
            .trim()
            .eq_ignore_ascii_case("attachment");
        let content_type = response
            .headers
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .split(';')
            .next()?
            .trim()
            .to_ascii_lowercase();
        let inline_pdf = !attachment && content_type == "application/pdf";
        if !attachment && !inline_pdf && content_type != "application/octet-stream" {
            return None;
        }
        let content_length = if response.headers.contains_key(header::CONTENT_ENCODING) {
            None
        } else {
            response
                .headers
                .get(header::CONTENT_LENGTH)
                .and_then(|value| value.to_str().ok()?.parse().ok())
        };
        let (sender, stream) = mpsc::channel(4);
        let body = Self {
            view,
            url: request.current_url().to_string(),
            content_type,
            disposition: disposition.to_owned(),
            content_length,
            user_activation: request.user_activation,
            inline_pdf,
            stream,
            available: Bytes::new(),
            finished: false,
        };
        // A streamed attachment has no reusable buffered representation.
        response.headers.insert(
            header::CACHE_CONTROL,
            header::HeaderValue::from_static("no-store"),
        );
        Some((body, sender))
    }

    pub(crate) fn deliver(self, response: &mut Response) {
        if response.is_network_error()
            || response.actual_response().status != StatusCode::OK
            || response.termination_reason.is_some()
            || response.aborted.load(std::sync::atomic::Ordering::Acquire)
        {
            return;
        }
        // Preserve the active page for attachment downloads (HTML navigation
        // step 2). The host opens a separate viewer for inline PDFs.
        fn no_content(response: &mut Response) {
            response.status = HttpStatus::new(StatusCode::NO_CONTENT, b"No Content".to_vec());
            response.headers.remove(header::CONTENT_TYPE);
            response.headers.remove(header::CONTENT_LENGTH);
            response.headers.remove(header::CONTENT_DISPOSITION);
        }
        no_content(response.actual_response_mut());
        no_content(response);
        if let Some(receive) = RECEIVE.get() {
            receive(self);
        }
    }
}

pub(crate) async fn pump<S>(mut body: S, sender: mpsc::Sender<Chunk>)
where
    S: futures::TryStream<Ok = Bytes> + Unpin,
{
    loop {
        tokio::select! {
            _ = sender.closed() => return,
            next = tokio::time::timeout(Duration::from_secs(90), body.try_next()) => match next {
                Ok(Ok(Some(mut chunk))) => {
                    while !chunk.is_empty() {
                        let data = chunk.split_to(chunk.len().min(64 * 1024));
                        if sender.send(Chunk::Data(data)).await.is_err() { return; }
                    }
                }
                Ok(Ok(None)) => {
                    let _ = sender.send(Chunk::Finished).await;
                    return;
                }
                _ => return,
            },
        }
    }
}
