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
- The embedder can opt into a one-shot video output callback. At the first
  decoded buffer, this reports the decoder name, plugin hardware flag, pixel
  format and player type. Failed candidates that emit no frames are excluded.
  The same probe logs this data when `RUB_LOG` is set.

See [media setup and tests](../../docs/media.md) for reproducible checks.

## Peer connections

`webrtc.rs` sends the received channel's label, protocol, stream ID and
reliability parameters to the script layer. The backend does not expose
input devices to script. Servo 0.9 does not pass the requesting document
to the capture backend. Returning no devices is necessary even when the
user has elected to allow peer-to-peer data channels.

### Optional Media Source Extensions

With the `mse` feature, the player can also read coded frames from a
document-owned in-memory source. The fixed internal URI carries no network
address or identifier. The backend uses push-mode qtdemux or matroskademux,
bounded Rust queues ordered by decode time, and one seekable appsrc per track.
A shared clock and a common seek event keep audio and video synchronized.
For this path use a dedicated volume filter to avoid the lock inversion
between GstPlay's property notifications and simultaneous track selection.
This code uses the existing GStreamer Rust crates and system plugins.
See [media setup and tests](../../docs/media.md).
