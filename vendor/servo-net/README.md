# Servo Net 0.9.0

This directory contains the [servo-net 0.9.0 sources](https://crates.io/crates/servo-net/0.9.0)
from [Servo d3c09dcb](https://github.com/servo/servo/tree/d3c09dcb1e33f1106af961a2bb2e9db953b1edf8/components/net),
with RUB patches under [MPL 2.0](LICENSE). The original crate archive's SHA-256
is `4e4a81cdfd98a2462d0aa61223048c4a33cced3839b14f63034b988c8173456f`.

## SVG images

The image cache preserves the root viewBox and aspect ratio so the same
tree can be drawn into different viewports. The Canvas path makes a
natural-size raster from an existing tree after matching its identity
and request origin. It retains CORS status, releases locks before
rendering and caches one raster up to 16 MiB. SVG and decompressed SVGZ
input are each limited to 32 MiB. Raster dimensions cannot exceed 5000
pixels per axis. The [image tests](../../tests/compat/images/) include
viewports, alpha, cached draws, source changes and cross-origin checks.

## Connections

RUB uses the same proxy selection for HTTP, HTTPS and WebSockets. The proxy
transport performs TLS to HTTPS proxies before opening a tunnel. SOCKS4a and
SOCKS5 pass the destination name to the proxy. Plain HTTP can use absolute-form
requests. A denied or invalid selection and a failed proxy connection are
terminal errors. An explicit PAC resolver receives only the destination
origin on a blocking worker. Refer to [the host policy](../../src/network_policy.rs)
and [loopback checks](../../tests/platform/proxy.py).

## HTTP memory cache

The upstream URL cache uses an insertion-time weight. Its streaming bodies
can grow after insertion, and a URL can have many range or Vary responses.
RUB accounts for completed body capacities at EOF and on cache hits, with a
minimum charge of 32 KiB per response. Budgets are 8 MiB per URL and 32 MiB
across one in-memory HTTP cache. The least recently used URLs release completed
responses first. Weak references keep accounting independent of entry lifetimes.
In-flight bodies, busy entries and pending consumers can temporarily exceed a
budget. Active documents, JS memory, media and decoded images have separate
lifetimes. See the [isolated cache test](../../tests/platform/cache.py).

## Media playlists

`resource_thread.rs` routes initial same-origin HTTP(S) HTML media requests
for `.m3u8` to `hls.rs`. It fetches clear VOD playlists and segments
through the existing Fetch context, retaining policy checks and cancelling
on redirect, cross-origin references, unsupported tags or size overruns.
This is a sequential MPEG-TS/fMP4 path with a maximum of 512 KiB per
playlist, 16 MiB per segment and 4,096 segments. A segment's
`EXT-X-BYTERANGE` can omit its offset only when continuing a range at the
same resolved URL. An initial `EXT-X-MAP` range needs an explicit offset.
Each range request requires an uncompressed, exactly sized 206 with the requested
interval or an entire 200 representation of at most 16 MiB containing it.
Invalid ranges stop the stream without a retry. Delivery to the player is
paced by media duration and a byte budget of 16 MiB/s, including discarded
bytes from a 200. Script requests continue to receive the original playlist.
See the loopback request-policy tests under [tests/media](../../tests/media).

For ordinary streaming HTML audio and video range requests, `http_loader.rs`
skips the extra replay buffer when storage is forbidden or the response's
declared length exceeds the per-URL cache budget. This decision comes after
receiving HTTP headers and before cache insertion. Preloads, integrity checks,
devtools builds and script fetches retain their usual buffering. The
[stream benchmark](../../tests/media/stream_memory.py) samples process-tree
memory during playback and after removing the video element.

## Generated downloads

`filemanager_thread/download.rs` lends an immutable memory Blob to the
file worker after checking the URL claim, revocation status and creator
origin. A weak list of in-process stores lets the host locate the existing
buffer. Each memory-backed slice holds an immutable `bytes::Bytes` view
with its own URL, token and lifetime. Fetch and downloads use the same view,
even when the parent URL has expired. No disk access is added. The download
reader rejects disk-backed entries and views over 256 MiB.

## Navigation

RUB's host registers one receiver for attachments and PDF documents.
`http_loader.rs` bounds the queue to four 64 KiB chunks and prevents a second
copy in the HTTP cache. `fetch/methods.rs` hands out the response body only
after normal response checks. The receiver can decline by dropping its end.
The document stays on screen via a 204 response. Downloads retain the request
method and its credential context. Script fetches and subresources are unaffected.
History traversal will not automatically resubmit a previous form. Interception
tracks the current hop through redirects to apply the correct URL policy.
