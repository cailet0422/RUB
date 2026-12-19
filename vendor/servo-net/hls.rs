/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Same-origin, clear VOD playlists for HTML media. Each child is a
//! separate Servo Fetch with the original document's security policies.
use std::time::{Duration, Instant};

use crate::fetch::methods::{CancellationListener, FetchContext, Target, fetch};
use bytes::Bytes;
use content_security_policy::Violation;
use http::{HeaderValue, Method, StatusCode, header};
use net_traits::blob_url_store::UrlWithBlobClaim;
use net_traits::http_status::HttpStatus;
use net_traits::request::{CacheMode, Destination, Origin, RedirectMode, Request, RequestMode};
use net_traits::response::{Response, ResponseType};
use net_traits::{FetchTaskTarget, NetworkError, ResourceFetchTiming};
use servo_url::ServoUrl;

const MAX_MANIFEST: usize = 512 * 1024;
const MAX_SEGMENT: usize = 16 * 1024 * 1024;
const MAX_SEGMENTS: usize = 4096;

pub(crate) fn is_playlist(request: &Request) -> bool {
    if !matches!(request.destination, Destination::Audio | Destination::Video) {
        return false;
    }
    let Some(client) = request.client.as_ref() else {
        return false;
    };
    let url = request.current_url();
    // HTMLMediaElement issues open-ended byte ranges. A seek may restart the
    // stream at a nonzero offset. The synthetic 200 response remains sequential:
    // HTMLMediaElementFetchListener discards bytes up to the requested offset.
    let Some(offset) = request
        .headers
        .get(header::RANGE)
        .and_then(|value| value.to_str().ok())
        .and_then(|range| range.strip_prefix("bytes="))
        .and_then(|range| range.strip_suffix('-'))
    else {
        return false;
    };
    offset.parse::<u64>().is_ok()
        && request.headers.len() == 1
        && matches!(
            request.mode,
            RequestMode::SameOrigin | RequestMode::NoCors | RequestMode::CorsMode
        )
        && (request.origin == Origin::Client || request.origin == client.origin)
        && client.origin == Origin::Origin(url.origin())
        && request.pipeline_id.is_some()
        && request.target_webview_id.is_some()
        && request.method == Method::GET
        && request.body.is_none()
        && !request.synchronous
        && !request.keep_alive
        && request.preload_id.is_none()
        && request.integrity_metadata.is_empty()
        && request.cache_mode != CacheMode::OnlyIfCached
        && request.url_list.len() == 1
        && url
            .path()
            .rsplit_once('.')
            .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("m3u8"))
        && allowed(&url, &url)
}

fn allowed(base: &ServoUrl, child: &ServoUrl) -> bool {
    matches!(child.scheme(), "https" | "http")
        && child.as_str().len() <= 8192
        && child.origin() == base.origin()
        && child.username().is_empty()
        && child.password().is_none()
        && child
            .host_str()
            .is_some_and(|host| !host.trim_end_matches('.').ends_with(".invalid"))
}

enum Playlist {
    Master(ServoUrl),
    Media {
        init: Option<ServoUrl>,
        segments: Vec<(ServoUrl, f64)>,
    },
}

// A single multivariant playlist may select the first listed rendition.
// Only VOD with self-contained tracks can be fed to a single player.
fn parse(text: &[u8], base: &ServoUrl) -> Option<Playlist> {
    let mut lines = std::str::from_utf8(text).ok()?.lines().map(str::trim);
    if lines.next() != Some("#EXTM3U") {
        return None;
    }
    let resolve = |s: &str| {
        if s.is_empty() || s.len() > 8192 || s.chars().any(char::is_control) {
            return None;
        }
        if s.contains("{$") {
            return None;
        }
        let child = base.join(s).ok()?;
        allowed(base, &child).then_some(child)
    };
    let mut init = None;
    let mut segments = Vec::new();
    let mut duration = None;
    let mut master = None;
    let mut variant = false;
    let mut ended = false;
    for line in lines.filter(|s| !s.is_empty()) {
        if let Some(value) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            if value.contains("AUDIO=") || value.contains("VIDEO=") || variant || ended {
                return None;
            }
            variant = true;
        } else if let Some(value) = line.strip_prefix("#EXT-X-MAP:URI=\"") {
            if init.is_some() || !segments.is_empty() || ended {
                return None;
            }
            init = Some(resolve(value.strip_suffix('"')?)?);
        } else if let Some(value) = line.strip_prefix("#EXTINF:") {
            if duration.is_some() || ended {
                return None;
            }
            let seconds: f64 = value.split(',').next()?.parse().ok()?;
            if !(0.1..=120.0).contains(&seconds) {
                return None;
            }
            duration = Some(seconds);
        } else if line == "#EXT-X-ENDLIST" {
            ended = true;
        } else if line.starts_with("#EXT-X-")
            && ![
                "#EXT-X-TARGETDURATION:",
                "#EXT-X-MEDIA-SEQUENCE:",
                "#EXT-X-VERSION:",
                "#EXT-X-INDEPENDENT-SEGMENTS",
                "#EXT-X-PLAYLIST-TYPE:VOD",
                "#EXT-X-PROGRAM-DATE-TIME:",
                "#EXT-X-ALLOW-CACHE:",
            ]
            .iter()
            .any(|s| line.starts_with(s))
        {
            // Encryption, alternate tracks, byte ranges, discontinuities,
            // variable substitution and low-latency extensions are unsupported.
            return None;
        } else if !line.starts_with('#') {
            if variant {
                let url = resolve(line)?;
                master.get_or_insert(url);
                variant = false;
            } else {
                if segments.len() >= MAX_SEGMENTS || ended {
                    return None;
                }
                segments.push((resolve(line)?, duration.take()?));
            }
        }
    }
    if duration.is_some() || variant {
        return None;
    }
    if let Some(url) = master {
        return (segments.is_empty() && init.is_none()).then_some(Playlist::Master(url));
    }
    (ended && !segments.is_empty()).then_some(Playlist::Media { init, segments })
}

struct Collector<'a> {
    parent: &'a Request,
    target: Target<'a>,
    cancel: &'a CancellationListener,
    limit: usize,
    data: Vec<u8>,
}

impl FetchTaskTarget for Collector<'_> {
    fn process_request_body(&mut self, _: &Request) {}
    fn process_response(&mut self, _: &Request, response: &Response) {
        if response
            .headers
            .get(header::CONTENT_LENGTH)
            .and_then(|value| value.to_str().ok())
            .and_then(|length| length.parse::<u64>().ok())
            .is_some_and(|length| length > self.limit as u64)
        {
            self.cancel.cancel();
        }
    }
    fn process_response_length_hint(&mut self, _: &Request, _: usize) {}
    fn process_response_eof(&mut self, _: &Request, _: &Response) {}
    fn process_csp_violations(&mut self, _: &Request, violations: Vec<Violation>) {
        self.target.process_csp_violations(self.parent, violations);
    }
    fn process_response_chunk(&mut self, _: &Request, chunk: Bytes) {
        if self.cancel.cancelled() || chunk.len() > self.limit - self.data.len() {
            self.cancel.cancel();
        } else {
            self.data.extend_from_slice(&chunk);
        }
    }
}

enum Part {
    Manifest,
    Segment,
}

async fn download(
    parent: &Request,
    url: &ServoUrl,
    target: Target<'_>,
    ctx: &FetchContext,
    part: Part,
) -> Option<Bytes> {
    let limit = match part {
        Part::Manifest => MAX_MANIFEST,
        Part::Segment => MAX_SEGMENT,
    };
    if ctx.cancellation_listener.cancelled() || !allowed(&parent.current_url(), url) {
        return None;
    }
    // Clone the pre-Fetch request so the policy container, client, destination,
    // referrer policy, credentials mode and private context remain in force.
    // Never copy response headers or cookies across resource paths. Servo
    // computes those for this URL. Redirects stop at the first response.
    let mut child = parent.clone();
    child.id = Default::default();
    child.url_list = vec![UrlWithBlobClaim::from_url_without_having_claimed_blob(
        url.clone(),
    )];
    child.mode = RequestMode::SameOrigin;
    child.redirect_mode = RedirectMode::Error;
    child.cache_mode = CacheMode::NoStore;
    child.headers.clear();
    child
        .headers
        .insert(header::RANGE, HeaderValue::from_static("bytes=0-"));
    let mut collector = Collector {
        parent,
        target,
        cancel: &ctx.cancellation_listener,
        limit,
        data: Vec::new(),
    };
    let response = fetch(child, &mut collector, ctx).await;
    if ctx.cancellation_listener.cancelled()
        || response.url() != Some(url)
        || !matches!(response.response_type, ResponseType::Basic)
        || response.termination_reason.is_some()
        || response.aborted.load(std::sync::atomic::Ordering::Acquire)
    {
        return None;
    }
    let size = collector.data.len();
    if size == 0 {
        return None;
    }
    if !response.headers.contains_key(header::CONTENT_ENCODING)
        && let Some(length) = response.headers.get(header::CONTENT_LENGTH)
        && length.to_str().ok()?.parse::<usize>().ok()? != size
    {
        return None;
    }
    if matches!(part, Part::Manifest) {
        let mime = response
            .headers
            .get(header::CONTENT_TYPE)?
            .to_str()
            .ok()?
            .split(';')
            .next()?
            .trim();
        if ![
            "application/vnd.apple.mpegurl",
            "application/x-mpegurl",
            "audio/mpegurl",
            "audio/x-mpegurl",
        ]
        .iter()
        .any(|valid| mime.eq_ignore_ascii_case(valid))
        {
            return None;
        }
    }
    if response.status == StatusCode::PARTIAL_CONTENT {
        if response.headers.get(header::CONTENT_RANGE)?.to_str().ok()?
            != format!("bytes 0-{}/{size}", size - 1)
        {
            return None;
        }
    } else if response.status != StatusCode::OK {
        return None;
    }
    Some(Bytes::from(collector.data))
}

async fn stream(
    parent: &Request,
    target: Target<'_>,
    ctx: &FetchContext,
    response: &mut Response,
    started: &mut bool,
) -> Option<()> {
    let mut base = parent.current_url();
    let mut playlist = parse(
        &download(parent, &base, target, ctx, Part::Manifest).await?,
        &base,
    )?;
    if let Playlist::Master(url) = playlist {
        base = url;
        playlist = parse(
            &download(parent, &base, target, ctx, Part::Manifest).await?,
            &base,
        )?;
    }
    let Playlist::Media { init, segments } = playlist else {
        return None;
    };
    let mp4 = init.is_some();
    let mut init = if let Some(url) = init {
        let bytes = download(parent, &url, target, ctx, Part::Segment).await?;
        if !matches!(bytes.get(4..8), Some(b"ftyp" | b"moov")) {
            return None;
        }
        Some(bytes)
    } else {
        None
    };
    let start = Instant::now();
    // Keep about three seconds queued. A slow server must not cause a long
    // burst of catch-up data. Check cancellation during waits and between
    // chunks so changing sources stops further requests.
    let mut time: f64 = 0.0;
    for (url, duration) in segments {
        let data = download(parent, &url, target, ctx, Part::Segment).await?;
        if mp4 {
            if !matches!(data.get(4..8), Some(b"moof" | b"styp" | b"sidx" | b"emsg")) {
                return None;
            }
        } else if data.is_empty()
            || !data.len().is_multiple_of(188)
            || !data.chunks_exact(188).all(|p| p[0] == 0x47)
        {
            return None;
        }
        if !*started {
            response.headers.insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static(match (mp4, parent.destination) {
                    (true, Destination::Audio) => "audio/mp4",
                    (true, _) => "video/mp4",
                    (false, _) => "video/mp2t",
                }),
            );
            target.process_response(parent, response);
            *started = true;
            if let Some(bytes) = init.take() {
                target.process_response_chunk(parent, bytes);
            }
        }
        time = time.max(start.elapsed().as_secs_f64());
        for offset in (0..data.len()).step_by(65536) {
            let due = time + duration * offset as f64 / data.len() as f64 - 3.0;
            while start.elapsed().as_secs_f64() < due {
                if ctx.cancellation_listener.cancelled() {
                    return None;
                }
                tokio::time::sleep(Duration::from_millis(40)).await;
            }
            if ctx.cancellation_listener.cancelled() {
                return None;
            }
            target.process_response_chunk(
                parent,
                data.slice(offset..(offset + 65536).min(data.len())),
            );
        }
        time += duration;
    }
    Some(())
}

pub(crate) async fn play(parent: Request, target: Target<'_>, ctx: &FetchContext) -> Response {
    // Only the HTML media listener receives the derived sequential stream.
    // Script fetches, preloads and cache entries always retain the real files.
    let mut response = Response::new(
        parent.current_url(),
        ResourceFetchTiming::new(parent.timing_type()),
    );
    response.status = HttpStatus::new(StatusCode::OK, b"OK".to_vec());
    response.url_list.push(parent.current_url());
    let mut started = false;
    if stream(&parent, target, ctx, &mut response, &mut started)
        .await
        .is_none()
    {
        response = Response::network_error(NetworkError::ResourceLoadError(
            "Unsupported HLS playlist".into(),
        ));
        if !started {
            target.process_response(&parent, &response);
        }
    }
    target.process_response_eof(&parent, &response);
    response
}
