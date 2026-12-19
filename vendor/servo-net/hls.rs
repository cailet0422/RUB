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

// Byte offsets refer to the identity representation. Keep the end exclusive
// for slicing and convert to the HTTP inclusive end only on the wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ByteRange {
    start: u64,
    end: u64,
}

fn decimal(value: &str) -> Option<u64> {
    (value.len() <= 20 && value.bytes().all(|b| b.is_ascii_digit())).then(|| value.parse().ok())?
}

impl ByteRange {
    fn parse(value: &str, previous_end: Option<u64>) -> Option<Self> {
        let (length, start) = match value.split_once('@') {
            Some((length, offset)) => (length, decimal(offset)?),
            None => (value, previous_end?),
        };
        let length = decimal(length)?;
        if !(1..=MAX_SEGMENT as u64).contains(&length) {
            return None;
        }
        Some(Self {
            start,
            end: start.checked_add(length)?,
        })
    }

    // The server may ignore Range. Only accept an entire, exactly sized
    // representation within our normal per-response limit in that case.
    // Never issue a second request to obtain missing bytes.
    fn window(self, status: StatusCode, headers: &http::HeaderMap) -> Option<Window> {
        if headers.contains_key(header::TRANSFER_ENCODING)
            || headers
                .get_all(header::CONTENT_ENCODING)
                .iter()
                .any(|v| !v.as_bytes().eq_ignore_ascii_case(b"identity"))
        {
            return None;
        }
        let mut lengths = headers.get_all(header::CONTENT_LENGTH).iter();
        let size = decimal(lengths.next()?.to_str().ok()?)?;
        if lengths.next().is_some() || size == 0 || size > MAX_SEGMENT as u64 {
            return None;
        }
        let mut ranges = headers.get_all(header::CONTENT_RANGE).iter();
        let (start, end) = match status {
            StatusCode::PARTIAL_CONTENT => {
                let value = ranges.next()?.to_str().ok()?;
                let (unit, value) = value.split_once(' ')?;
                let (range, total) = value.split_once('/')?;
                let (start, last) = range.split_once('-')?;
                if !unit.eq_ignore_ascii_case("bytes")
                    || ranges.next().is_some()
                    || decimal(start)? != self.start
                    || decimal(last)? != self.end - 1
                    || decimal(total)? < self.end
                    || size != self.end - self.start
                {
                    return None;
                }
                (0, size)
            }
            StatusCode::OK if ranges.next().is_none() && self.end <= size => (self.start, self.end),
            _ => return None,
        };
        Some(Window {
            start: start as usize,
            end: end as usize,
            size: size as usize,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Window {
    start: usize,
    end: usize,
    size: usize,
}

struct Resource {
    url: ServoUrl,
    range: Option<ByteRange>,
}

// RFC 8216 §4.3.2.5. Parse the two quoted attributes in either order.
// A URI can itself contain commas. No previous media segment exists for
// the initial MAP, so its range must supply an explicit offset.
fn map_attributes(mut input: &str) -> Option<(&str, Option<ByteRange>)> {
    let (mut uri, mut range) = (None, None);
    loop {
        let (key, value) = input.split_once("=\"")?;
        let (value, rest) = value.split_once('"')?;
        match key {
            "URI" if uri.is_none() => uri = Some(value),
            "BYTERANGE" if range.is_none() => range = Some(ByteRange::parse(value, None)?),
            _ => return None,
        }
        if rest.is_empty() {
            return Some((uri?, range));
        }
        input = rest.strip_prefix(',')?;
    }
}

enum Playlist {
    Master(ServoUrl),
    Media {
        init: Option<Resource>,
        segments: Vec<(Resource, f64)>,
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
    let mut segments: Vec<(Resource, f64)> = Vec::new();
    let mut pending_range = None;
    let mut duration = None;
    let mut master = None;
    let mut variant = false;
    let mut ended = false;
    for line in lines.filter(|s| !s.is_empty()) {
        if let Some(value) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            if value.contains("AUDIO=")
                || value.contains("VIDEO=")
                || variant
                || ended
                || pending_range.is_some()
                || duration.is_some()
                || !segments.is_empty()
                || init.is_some()
            {
                return None;
            }
            variant = true;
        } else if let Some(value) = line.strip_prefix("#EXT-X-MAP:") {
            if init.is_some()
                || !segments.is_empty()
                || ended
                || variant
                || master.is_some()
                || pending_range.is_some()
                || duration.is_some()
            {
                return None;
            }
            let (uri, range) = map_attributes(value)?;
            init = Some(Resource {
                url: resolve(uri)?,
                range,
            });
        } else if let Some(value) = line.strip_prefix("#EXT-X-BYTERANGE:") {
            if pending_range.is_some() || variant || master.is_some() || ended {
                return None;
            }
            pending_range = Some(value);
        } else if let Some(value) = line.strip_prefix("#EXTINF:") {
            if duration.is_some() || ended || variant || master.is_some() {
                return None;
            }
            let seconds: f64 = value.split(',').next()?.parse().ok()?;
            if !(0.1..=120.0).contains(&seconds) {
                return None;
            }
            duration = Some(seconds);
        } else if line == "#EXT-X-ENDLIST" {
            if ended || duration.is_some() || pending_range.is_some() || variant || master.is_some()
            {
                return None;
            }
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
            // Encryption, alternate tracks, discontinuities,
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
                let url = resolve(line)?;
                let range = if let Some(value) = pending_range.take() {
                    // An omitted offset continues the immediately preceding
                    // byte range, only on the exact same resolved resource.
                    let previous = segments
                        .last()
                        .filter(|(last, _)| last.url == url)
                        .and_then(|(last, _)| last.range)
                        .map(|r| r.end);
                    Some(ByteRange::parse(value, previous)?)
                } else {
                    None
                };
                segments.push((Resource { url, range }, duration.take()?));
            }
        }
    }
    if duration.is_some() || pending_range.is_some() || variant {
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
    range: Option<ByteRange>,
    window: Option<Window>,
    seen: usize,
    data: Vec<u8>,
}

impl FetchTaskTarget for Collector<'_> {
    fn process_request_body(&mut self, _: &Request) {}
    fn process_response(&mut self, _: &Request, response: &Response) {
        if let Some(range) = self.range {
            self.window = response
                .status
                .try_code()
                .and_then(|status| range.window(status, &response.headers));
            if self.window.is_none() {
                self.cancel.cancel();
            }
            return;
        }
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
        let window = self.window.unwrap_or(Window {
            start: 0,
            end: self.limit,
            size: self.limit,
        });
        if self.cancel.cancelled() || chunk.len() > window.size.saturating_sub(self.seen) {
            self.cancel.cancel();
            return;
        }
        // A 200 fallback may have an unrelated prefix or suffix. Count
        // every received byte but only retain the requested intersection.
        let next = self.seen + chunk.len();
        let start = self.seen.max(window.start);
        let end = next.min(window.end);
        if start < end {
            self.data
                .extend_from_slice(&chunk[start - self.seen..end - self.seen]);
        }
        self.seen = next;
    }
}

enum Part {
    Manifest,
    Segment(Option<ByteRange>),
}

async fn download(
    parent: &Request,
    url: &ServoUrl,
    target: Target<'_>,
    ctx: &FetchContext,
    part: Part,
) -> Option<(Bytes, usize)> {
    let (limit, range) = match part {
        Part::Manifest => (MAX_MANIFEST, None),
        Part::Segment(range) => (MAX_SEGMENT, range),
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
    let request_range = match range {
        Some(r) => HeaderValue::from_str(&format!("bytes={}-{}", r.start, r.end - 1)).ok()?,
        None => HeaderValue::from_static("bytes=0-"),
    };
    child.headers.insert(header::RANGE, request_range);
    let mut collector = Collector {
        parent,
        target,
        cancel: &ctx.cancellation_listener,
        limit,
        range,
        window: None,
        seen: 0,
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
    if range.is_some() {
        let window = collector.window?;
        if collector.seen != window.size || size != window.end - window.start {
            return None;
        }
        return Some((Bytes::from(collector.data), window.size - size));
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
    Some((Bytes::from(collector.data), 0))
}

async fn wait(ctx: &FetchContext, start: Instant, due: f64) -> Option<()> {
    loop {
        if ctx.cancellation_listener.cancelled() {
            return None;
        }
        let remaining = due - start.elapsed().as_secs_f64();
        if remaining <= 0.0 {
            return Some(());
        }
        tokio::time::sleep(Duration::from_secs_f64(remaining.min(0.04))).await;
    }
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
        &download(parent, &base, target, ctx, Part::Manifest)
            .await?
            .0,
        &base,
    )?;
    if let Playlist::Master(url) = playlist {
        base = url;
        playlist = parse(
            &download(parent, &base, target, ctx, Part::Manifest)
                .await?
                .0,
            &base,
        )?;
    }
    let Playlist::Media { init, segments } = playlist else {
        return None;
    };
    let mp4 = init.is_some();
    let mut init = if let Some(map) = init {
        let bytes = download(parent, &map.url, target, ctx, Part::Segment(map.range)).await?;
        if !matches!(bytes.0.get(4..8), Some(b"ftyp" | b"moov")) {
            return None;
        }
        Some(bytes)
    } else {
        None
    };
    let start = Instant::now();
    // A duration tag is untrusted. Limit the burst to four MiB and charge
    // discarded bytes from a range-ignoring server against the same budget.
    const BYTES_PER_SECOND: f64 = (16 * 1024 * 1024) as f64;
    let (mut media_time, mut byte_time) = (0f64, 0f64);
    for (segment, duration) in segments {
        wait(ctx, start, (media_time - 3.0).max(byte_time - 0.25)).await?;
        let (data, skipped) = download(
            parent,
            &segment.url,
            target,
            ctx,
            Part::Segment(segment.range),
        )
        .await?;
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
        }
        let map = init.take().map(|(data, skipped)| (data, skipped, 0.0));
        for (data, skipped, span) in map
            .into_iter()
            .chain(std::iter::once((data, skipped, duration)))
        {
            media_time = media_time.max(start.elapsed().as_secs_f64());
            byte_time =
                byte_time.max(start.elapsed().as_secs_f64()) + skipped as f64 / BYTES_PER_SECOND;
            for offset in (0..data.len()).step_by(65536) {
                let due = media_time + span * offset as f64 / data.len() as f64 - 3.0;
                wait(ctx, start, due.max(byte_time - 0.25)).await?;
                let end = (offset + 65536).min(data.len());
                // A queued 64 KiB message must not retain an entire segment.
                target.process_response_chunk(parent, Bytes::copy_from_slice(&data[offset..end]));
                byte_time = byte_time.max(start.elapsed().as_secs_f64())
                    + (end - offset) as f64 / BYTES_PER_SECOND;
            }
            media_time += span;
        }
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
#[cfg(test)]
mod range_tests {
    use super::*;

    #[test]
    fn continuation_is_per_resource() {
        let base = ServoUrl::parse("https://example.org/path/list.m3u8").unwrap();
        let media = "#EXTM3U\n#EXT-X-MAP:BYTERANGE=\"10@0\",URI=\"a,b.mp4\"\n#EXTINF:2,\n#EXT-X-BYTERANGE:9@10\na,b.mp4\n#EXTINF:1,\n#EXT-X-BYTERANGE:7\n./a,b.mp4\n#EXT-X-ENDLIST\n";
        let Some(Playlist::Media { init, segments }) = parse(media.as_bytes(), &base) else {
            panic!("range playlist");
        };
        assert_eq!(init.unwrap().range, Some(ByteRange { start: 0, end: 10 }));
        assert_eq!(segments[1].0.range, Some(ByteRange { start: 19, end: 26 }));
        for bad in [
            media.replace("9@10", "9"),
            media.replace("./a,b.mp4", "other.mp4"),
            media.replace("a,b.mp4\"", "a,b.mp4\",URI=\"c.mp4\""),
            media.replace("10@0", "10"),
            media.replace("9@10", "16777217@0"),
            media.replace("9@10", "0@2"),
            media.replace("9@10", "9@18446744073709551615"),
            media.replace("9@10", "9@+1"),
            media.replace("9@10", "9@1\n#EXT-X-BYTERANGE:3@2"),
            media.replace("#EXT-X-ENDLIST", "#EXT-X-BYTERANGE:5\n#EXT-X-ENDLIST"),
        ] {
            assert!(parse(bad.as_bytes(), &base).is_none(), "{bad}");
        }
    }

    #[test]
    fn responses_must_match_the_requested_window() {
        let wanted = ByteRange::parse("10@10", None).unwrap();
        let status = StatusCode::PARTIAL_CONTENT;
        let mut headers = http::HeaderMap::new();
        headers.insert(header::CONTENT_LENGTH, HeaderValue::from_static("10"));
        for bad in [
            "bytes 10-19/*",
            "bytes 10-19/19",
            "bytes 9-18/20",
            "bytes 10-20/21",
            "bytes 10-19/20,21-22/24",
        ] {
            headers.insert(header::CONTENT_RANGE, HeaderValue::from_static(bad));
            assert!(wanted.window(status, &headers).is_none());
        }
        headers.insert(
            header::CONTENT_RANGE,
            HeaderValue::from_static("bytes 10-19/20"),
        );
        assert_eq!(
            wanted.window(status, &headers),
            Some(Window {
                start: 0,
                end: 10,
                size: 10
            })
        );
        headers.append(
            header::CONTENT_RANGE,
            HeaderValue::from_static("bytes 10-19/20"),
        );
        assert!(wanted.window(status, &headers).is_none());
        headers.remove(header::CONTENT_RANGE);
        assert!(wanted.window(StatusCode::OK, &headers).is_none());
        headers.insert(header::CONTENT_LENGTH, HeaderValue::from_static("40"));
        assert_eq!(
            wanted.window(StatusCode::OK, &headers),
            Some(Window {
                start: 10,
                end: 20,
                size: 40
            })
        );
        headers.insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
        assert!(wanted.window(StatusCode::OK, &headers).is_none());
    }
}
