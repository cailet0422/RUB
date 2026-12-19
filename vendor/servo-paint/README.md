# Servo Paint 0.9.0

This directory contains the published Rust sources and normalized manifest from
[servo-paint 0.9.0](https://crates.io/crates/servo-paint/0.9.0), under the
[Mozilla Public License 2.0](LICENSE). The upstream source is
[components/paint at d3c09dcb](https://github.com/servo/servo/tree/d3c09dcb1e33f1106af961a2bb2e9db953b1edf8/components/paint).

The SHA-256 digest of the original crate archive is
`3064ec11d6b5f140d12acfc96b5eee186ec23a1c59b8b3c13a23df59354c11d8`.

## Local change

RUB shares a WebRender document between tabs in each window. Upstream submits
visibility changes asynchronously. A pending frame notification can therefore
cause the new tab to paint, capture or hit-test its predecessor's scene.
In `painter.rs`, `Painter::set_webview_hidden` calls
`RenderApi::flush_scene_builder` on show to ensure that the backend processed
the visibility changes. This also covers newly attached views that already
start visible. Regular frame updates remain asynchronous.

RUB also sizes texture pages, tiles and shared intermediate render targets
according to the initial viewport. A small blur in a 100-pixel toolbar no
longer needs a 2048 × 2048 render target. WebRender allocates extra pages
or dedicated targets when necessary. Image resolution and hardware texture
limits are unchanged.

A layout query during DOM mutation can reduce a scroller's range, and layout
can clamp its position before generating the next display list. Restoring all
prior compositor offsets onto that list moved the picture without moving DOM
hit targets. RUB preserves compositor offsets only for nodes with native input
that layout has yet to acknowledge. Ordinary display lists keep their layout
offsets and no longer allocate two temporary maps of scroll positions.
[The regression test](../../tests/platform/scroll.html) changes both axes,
resets a scroller to zero and exercises wheel input during repeated reflows.

On Mesa llvmpipe and softpipe the upload path can use system memory
directly. Avoid copying each CPU-backed video frame through a second
pixel buffer on those software adapters. Retain the normal PBO path for
hardware OpenGL.
