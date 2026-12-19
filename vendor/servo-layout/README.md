# Servo Layout 0.9.0

This is the published source and normalized manifest of
[servo-layout 0.9.0](https://crates.io/crates/servo-layout/0.9.0).
The original archive has SHA-256
`14cae69b05fe40c703915e9ae7634e44979af661dcfe33df8ae0f82a0c1b04d1`.
See [upstream components/layout](https://github.com/servo/servo/tree/d3c09dcb1e33f1106af961a2bb2e9db953b1edf8/components/layout)
and the [MPL 2.0 license](LICENSE).

Local changes include CSSOM zoom and box-sizing measurements, containment
and CSS size queries. After layout and before building the display list,
the engine measures the eligible content boxes in a document that has
queried a size. Only changed axes invalidate the affected subtrees.
Intermediate layouts share the image resolver, trigger no DOM callbacks,
and do not submit frames. A bounded loop handles nested queries.

### CSS image masks

A single URL image mask adds a WebRender image clip to the element's
stacking context. The mask samples alpha from a PNG or rasterized SVG.
Sizing shares the background-size algorithm. Position, border/padding/content
origin and clipping are applied in local CSS coordinates. At high device
pixel ratios the vector raster is limited to 2048 pixels per axis.

Requests use the document's CSS image loader, its CSP and redirect checks
and anonymous CORS. They use a separate image-cache key from unqualified
background images and anonymous HTML images. The decoder extracts the
first frame’s alpha as an R8 texture before taking the cache lock. This
uses the existing asynchronous key pool. Per pipeline, mask textures
are limited to 1024 entries and 16 MiB of raw samples. Each vector mask
can keep up to eight raster sizes, reusing an existing aspect ratio when
possible. Pending, over-budget or rejected masks are transparent.
SVG fragment references are excluded from this URL-image path.

Linear and radial CSS gradients reuse background gradient geometry and
stop positions, including repeating gradients. Alpha is sampled on a
worker with a separate cache of up to 128 keys and 4 MiB of samples per
pipeline. Two-dimensional textures are bounded at 512 pixels per axis.
The gradient path accepts up to 64 items and ignores transition hints.

This implementation paints a single tile. It does not implement true
tiling, luminance conversion, multi-layer compositing, conic gradients or SVG
mask resources. The [image suite](../../tests/compat/images/) includes
cross-origin, error and visible pixel checks under `--css-masks`.

### Sizing and synchronous geometry

- Orthogonal blocks in normal flow can use their own intrinsic inline
  contributions and the measured block extent to resolve automatic sizes.
  The parent and child must satisfy the sizing guards in Stylo. Tables,
  floats, replaced elements and more complex intrinsic sizing cases still
  use the restricted path.
- For a skipped subtree, keep the principal box and its placeholder size.
  An explicit geometry read can request descendant layout with the
  FORCE_SKIPPED_GEOMETRY flag on a layout-only style. Build the spatial
  tree for coordinate queries but omit descendants from the shared paint
  and hit-test traversal.
- [Responsive layout tests](../../tests/compat/render/) exercise container
  sizing, scroll state, multi-column fragments, anchor fallback rules,
  dynamic placement, placeholder restoration and hit testing.
