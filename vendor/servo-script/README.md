# Servo Script 0.9.0

This directory contains the normalized source distribution of
[servo-script 0.9.0](https://crates.io/crates/servo-script/0.9.0), from
[Servo components/script](https://github.com/servo/servo/tree/d3c09dcb1e33f1106af961a2bb2e9db953b1edf8/components/script)
under the [Mozilla Public License 2.0](LICENSE). The crate archive has SHA-256
`3fc8f877264cb7ff9371003223bbca36fee826d06a0c5937c930af57f3c95208`.
The unpublished manifest, build cache marker and nested lockfile are excluded.
RUB keeps this code as a Cargo path override so offline builds apply the
same changes without patching a developer's Cargo cache.

## Local changes

- `link_download.rs` handles generated `download` hyperlinks during the
  default action of a trusted primary click in an active HTTP(S) document.
  A native receiver verifies the active tab and consumes the pointer release.
  The browser decodes bounded data URLs on a worker and opens live same-origin
  Blob claims through the memory-only net reader. Denied actions leave the
  document open. See [the Linux test](../../tests/platform/generated_downloads.py).
- `dom/webrtc/rtcdatachannel.rs` creates an outgoing data channel only for a
  local request. The original eager `unwrap_or` would also create one while
  accepting a peer's channel, causing both peers to create further channels.
- Form controls dismiss the select popup on blur, commit color changes through
  the native input and change events, and leave programmatic updates alone
  when the embedder dismisses either picker.
- `dom/clipboard/clipboard.rs` limits `navigator.clipboard.writeText` to one
  nonempty plain-text value of at most 1 MiB in UTF-8, without embedded NULs.
  Only a secure, visible, focused top-level HTTP(S) document can write while
  handling a trusted primary click or unmodified Enter or Space keydown.
  The write consumes transient user activation. Completion means the existing
  one-way embedder channel accepted the request. `readText` always rejects
  with `NotAllowedError` because there is no per-site OS consent prompt.
  The isolated Linux test in `tests/platform/clipboard.py` covers these checks
  and native Ctrl+C and Ctrl+V.
- The `webcodecs` feature connects Servo's generated WebIDL to native
  EncodedVideoChunk, VideoDecoder, VideoFrame, VideoColorSpace,
  EncodedAudioChunk, AudioDecoder and AudioData objects.
  The Rust implementation in `dom/webcodecs` sends complete elementary
  audio and video chunks through GStreamer and exposes decoded RGB frames to
  Canvas 2D, createImageBitmap and copyTo. The codec worker never receives
  raw JavaScript heap pointers.
- MediaCapabilities.decodingInfo queries the registered playback backend
  for files and, when enabled, the MediaSource type validator. It does not
  claim power efficiency or smooth playback from MIME support alone.

### WebCodecs scope

Enable the feature on `servo-script` so Cargo also enables the matching
`servo-script-bindings` feature. It only exposes these interfaces to a secure
Window or dedicated worker. The decoder probes installed plugins, honors
disabled factory ranks and consumes elementary streams. It does not demux
MP4 or WebM files. A caller must supply access units, the applicable codec
description and timestamps in microseconds.

Video decoder selection includes Direct3D 12, Direct3D 11 and NVDEC where
the plugin advertises system-memory video output. In automatic mode only,
a failed hardware startup can retry once on a software decoder before
delivering the first frame. Keep at most 16 references to compressed inputs
totalling up to 16 MiB for this retry. See the ignored `startup_failure_replays_once`
test in `dom/webcodecs/backend/codecs.rs` for missing-factory and late
negotiation failure coverage.

Supported families depend on local plugins. The initial video subset covers
VP8, 8-bit profile 0 VP9, 8/10-bit AV1 Main, AVC, HEVC Main/Main 10 and
VVC. AVC, HEVC and VVC accept Annex B and length-prefixed samples with
avcC, hvcC or vvcC. VVC requires SPS and PPS in the configuration record
for packetized streams. AV1 key chunks must include a sequence header,
including when an av1C record accompanies the data. This follows the
[AV1 registration](https://w3c.github.io/webcodecs/av1_codec_registration.html)
which leaves description unused. The implementation does not
implement encoding, DRM, frame serialization across
realms, YUV copy-out or direct GPU texture interop. A decoded frame is
copied into a bounded packed RGBA buffer. VideoFrame construction currently
accepts packed RGB buffer sources only. Audio decoders cover mono/stereo
Opus, AAC-LC (ADTS or raw with an AudioSpecificConfig) and MP3. They output
interleaved 32-bit floats. AudioData.copyTo supports interleaved and planar
U8, S16, S32 and F32 conversions.

Use per-configuration probing
rather than checking only the presence of VideoDecoder.

From RUB's root, run the isolated offline test with GStreamer VP8, Opus and GL
installed. It checks both the document and worker, ordering, cancellation,
buffer lifetimes, pixel readback and rendering.

```sh
cargo test --features webcodecs webcodecs_decodes_in_window_and_worker -- --ignored
```

### Media Source Extensions

The optional `mse` feature enables Window-only MediaSource, SourceBuffer and
SourceBufferList. Object URLs are held by the creating global. The media
element checks the document's CSP before attaching to a player, and detaches
on reset or unload. Appended bytes are copied before returning to JavaScript.
Parser replies and update events run on the media element task source.
See [the media tests and scope](../../docs/media.md) for supported containers,
limits and the isolated `inline_media_source` test.

- After applying compositor scroll positions to layout, acknowledge the input
  on the display list channel. This allows [Paint](../servo-paint/README.md)
  to distinguish pending input from an authoritative layout change.
