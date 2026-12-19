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

See [media setup and tests](../../docs/media.md) for reproducible checks.
