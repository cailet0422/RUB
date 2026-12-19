# Servo Media GStreamer 0.9.0

Published Rust sources and normalized manifest from
[servo-media-gstreamer 0.9.0](https://crates.io/crates/servo-media-gstreamer/0.9.0),
under the [Mozilla Public License 2.0](LICENSE).
[Upstream source at d3c09dcb](https://github.com/servo/servo/tree/d3c09dcb1e33f1106af961a2bb2e9db953b1edf8/components/media/backends/gstreamer).

The original crate archive has SHA-256 digest
`582b954d15a032e9d06595c6d4d18de3a32e94cddb5abe52c316eae3c5fcf55f`.

## RUB changes

- `lib.rs` exposes the same registry workaround and MIME check used by the
  backend to RUB's startup code and diagnostics. Preserve the upstream Linux
  exclusion of the VA and VA-API plugins due to driver teardown crashes.
- `registry_scanner.rs` checks available demuxers, parsers and decoders against
  the container and codec family. Recognize AV1 independently of AVC and VPx,
  HEVC (`hvc1`, `hev1`), VVC (`vvc1`, `vvi1`) and common AVC and VP9 variants.
  Require a GStreamer 1.26 or newer demuxer for VVC. Ignore factories below
  autoplug rank for video and avoid mistaking VPx alpha wrappers for decoders.
- `player.rs` sets a 16 MiB, 2-second buffering target. `source.rs` signals
  backpressure at 8 MiB. This reduces per-player buffering and lets playback
  start with just the first three seconds of fragmented MP4 in the loopback
  test. Neither setting is a hard limit on total browser memory.
- `lib.rs` disables native adaptive demuxers that would issue secondary
  network requests outside Servo Fetch. The supported HLS VOD subset
  is fetched inside `servo-net`.
- `player.rs` waits for GstPlay's asynchronous stop on its own main context.
  After pipeline shutdown and an ownership check, the final reference is
  released from the caller to avoid a double dispose on GStreamer 1.26.
  Retain Servo's forced join when a clean shutdown cannot be verified.

See [media setup and tests](../../docs/media.md) for reproducible checks.

`resource_thread.rs` routes initial same-origin HTTP(S) HTML media requests
for `.m3u8` to `hls.rs`. It fetches clear VOD playlists and segments
through the existing Fetch context, retaining policy checks and cancelling
on redirect, cross-origin references, unsupported tags or size overruns.
This is a sequential MPEG-TS/fMP4 path with a maximum of 512 KiB per
playlist, 16 MiB per segment and 4,096 segments. Script requests continue
to receive the original playlist. See the loopback request-policy tests
under [tests/media](../../tests/media).

## Navigation

RUB's host registers one receiver for attachments and PDF documents.
`http_loader.rs` bounds the queue to four 64 KiB chunks and prevents a second
copy in the HTTP cache. `fetch/methods.rs` hands out the response body only
after normal response checks. The receiver can decline by dropping its end.
The document stays on screen via a 204 response. Downloads retain the request
method and its credential context. Script fetches and subresources are unaffected.
History traversal will not automatically resubmit a previous form. Interception
tracks the current hop through redirects to apply the correct URL policy.
