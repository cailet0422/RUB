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

- Same-document SVG `use` can reference another SVG root by fragment
  ID, including nested references and XLink. References do not cross
  shadow trees or initiate external loads. Each root can collect up to
  256 distinct references with 8192 nodes and 2 MiB of added XML. Each
  source tracks up to 2048 consumers and 4 MiB of copied XML. Source
  changes invalidate linked consumers through weak references. Cyclic
  dependencies between sheets are detected before the SVG parser runs.
  Paint is based on serialized SVG markup. External page styles and
  inherited `currentColor` or `fill` can differ from the CSS computed style.
  This path does not render HTML content inside `foreignObject`.
- SVG matrix, point and rectangle factories use Servo's existing DOM
  geometry types. `getCTM()` and `getScreenCTM()` combine SVG transform
  attributes, viewBox alignment and the outer CSS content box. They are
  limited to 128 ancestors and 128 KiB of transform data. CSS scaling
  and rotation on the root or HTML ancestors can yield incorrect screen
  coordinates. The content box also cannot describe perspective and 3D
  transforms. Use the `--svg-coordinates` and
  `--svg-sprites` probes in the [image suite](../../tests/compat/images/).
- SVG `getBBox()` measures local geometry, including transformed descendants
  and same-document `use` references. Curved paths use transformed cubic
  extrema. Queries have a shared budget for subtree visits, path data,
  expanded segments and nesting depth. Basic stroke bounds are supported
  for straight segments and simple shapes. Complex strokes, markers,
  clipping, text shaping, intrinsic image sizing, complex nested viewport sizing
  and CSS geometry overrides are outside this subset.
- Rectangles, circles, ellipses, lines, images, `use` and `svg` expose live
  `SVGAnimatedLength` properties. The base value writes the attribute and
  the animation value is read-only. `createSVGLength()` creates a detached
  value. Unit conversion supports physical units, pixels and percentages
  in explicitly sized SVG viewports. Font-relative conversion and CSS
  expression evaluation are unavailable.
- `SVGGeometryElement` measures local path length and returns a DOMPoint
  at a clamped distance for paths, lines, polylines, polygons, circles,
  ellipses and rectangles. The implementation approximates curves and
  preserves complete segments before malformed commands. It reads
  geometry attributes in user and physical units, plus percentages with
  an explicit viewport. CSS overrides, font-relative units, layout-derived
  viewports and animation are outside this implementation. Budget failures
  raise `InvalidStateError`. Limits per query include 1 MiB of path data,
  16,384 commands and 65,536 flattened lines.
- SVG number and URL properties are live views of their content attributes.
  Paired filter numbers preserve the other component on write. The SVG 2
  `href` takes precedence over XLink, including an explicitly empty value.
  Without SMIL, `animVal` reflects the base value. Descendant attribute,
  child and text mutations invalidate the ancestor's cached SVG rendering.
- Images expose the `decoding` hint and raw source candidate lists.
  The image path recognizes AVIF, checks MIME types case-insensitively and
  requests an origin-checked raster for SVG sources used by Canvas and
  ImageBitmap. See the [image rendering tests](../../tests/compat/images/).
- `Document.anchors` selects named anchors, including those without a link
  target. `Document.links` continues to use `href`.
- Body `marginwidth` and `marginheight` with `leftmargin` and `topmargin`
  fallback, and image `border`, participate in the presentation hint cascade.
  Attribute changes invalidate the affected element's hints. The
  [legacy browser tests](../../tests/compat/legacy/) cover resulting layout,
  live collections, attribute removal and author CSS overrides.
- A document tracks the legacy `body link` color. It coalesces changes until
  the next restyle and updates previously resolved link hints only when the
  color changes. Ordinary links share a single declaration block, and links
  with their own language hints retain separate combined declarations.
  This code never queries history or changes `:visited`.
- Script-created Web Animations use the document timeline and Stylo
  animation values. The effect stack lives on the target. A weak list in
  the document schedules ticking effects and leaves paused ones idle.
  The layout bridge merges the sample at the animation cascade level,
  preserving author `!important` and transition precedence. The
  [animation tests](../../tests/compat/animations/) check computed values,
  X11 pixels, promises, cancellation, tab disposal and restoration.
  Pseudo-element effects, CSSAnimation handles and scroll timelines are
  outside this implementation. The first frame establishes the play
  start time. Each completed play retains its own promise recipients.
  Observed finish, cancel and removal events use clock snapshots and
  are dispatched after the frame's promise checkpoint. Sorting these
  together with CSS animation and transition events is incomplete.
  Keyframes containing container units keep the source declarations
  for layout to evaluate against the target's current query container.
  Other relative values are resolved when keyframes are supplied.
- Document timelines share the current frame sample and apply their
  individual origin offsets when queried. Changes in view throttling
  update visibility for fully active documents without suspending media.
  The [timeline test](../../tests/compat/animations/timeline.py) exercises
  tab changes, iframe navigation and background playback.
- `CSSStartingStyleRule` exposes Stylo's existing grouping rule to CSSOM.
  Newly rendered elements can transition from `@starting-style` using
  their matched rules. Existing rendered elements retain the ordinary
  before-change style. This path does not cover pseudo-elements.
- The stylesheet loader uses the link's charset or the document encoding as
  the environment for external CSS. The cssparser and encoding_rs decoding
  path matches Stylo 0.25 and retains the decoder's selected encoding for
  nested `@import` loads. HTTP charset, BOM and CSS `@charset` inputs are
  covered by the [byte fixtures](../../tests/compat/legacy/fixtures.py).
- HTMLVideoElement.getVideoPlaybackQuality creates an immutable snapshot of
  media output counters and the document's performance.now() timestamp.
  Each media load owns new counters. Late callbacks from a detached player
  cannot change its replacement's results. See the
  [browser test](../../tests/media/quality.html) and
  [counter scope](../servo-media-gstreamer/README.md#video-playback-quality).
- At finite forward end of stream the media element publishes the exact
  duration before dispatching pause and ended. A completed seek away from
  the end makes playback possible again without resetting the counters.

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

Raw video snapshots share their immutable backing vector. Releasing a media
source also releases the retained readback frame. Same-size replacements of
a raw image key wait in the renderer's existing frame holder. The document
tracks weak references and flushes only the latest image at the next render
opportunity. A tab may defer this while throttled. Detached video remains
available to drawImage, and reinsertion schedules an outstanding repaint.
Keep the immediate path for external textures, new image keys and changes
of dimensions. [Desktop pixel checks](../../tests/media/check-frames.py)
compare canvas readback and visible playback through seek, hiding, DOM
reinsertion, a blocked main thread, end of playback and a new source.

### Style and geometry

- CSS Typed OM reifies unit, keyword, unparsed, variable, image and transform
  values. StylePropertyMapReadOnly and StylePropertyMap read snapshots from
  Stylo without entering JS under a style lock. Math and transformation objects
  retain their operands. Mutable CSSUnitValue fields are read at conversion or
  serialization time. Numeric math limits depth to 64 and expanded graph size
  to 8192 nodes. Conversion limits term expansion and variable fallback depth.
  Tests are in [render](../../tests/compat/render/) and the
  [Typed OM list](../../tests/compat/wpt/typed.txt).
- The auto visibility observer tracks connected elements that requested
  content-visibility:auto. The observer releases its records on unbind. It
  uses a one-viewport look-ahead, remembers the visible content size and
  handles synchronous geometry reads before the next rendering update.
  Layout-only computed style copies keep query-time changes out of CSSOM.
- The directionality update handles first strong characters, text changes,
  shadow trees, bdi and telephone inputs. See the linked compatibility
  suites for limitations in legacy and presentational DOM behavior.
