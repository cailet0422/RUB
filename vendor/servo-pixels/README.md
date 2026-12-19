# Servo Pixels 0.9.0

This directory contains the [servo-pixels 0.9.0 sources](https://crates.io/crates/servo-pixels/0.9.0)
from [Servo d3c09dcb](https://github.com/servo/servo/tree/d3c09dcb1e33f1106af961a2bb2e9db953b1edf8/components/pixels)
with RUB patches under [MPL 2.0](LICENSE). The original crate archive's SHA-256
is `4de373d5b338dfb3023d69f2355e80b0545e94fcc1a9ac53f5d3830a868276d5`.

RUB recognizes static AVIF files in the shared image decoder. The Rust
`zenavif-parse` sparse parser indexes the item data, `dav1d` decodes one
AV1 frame per item, and `yuv` converts into Servo's RGBA buffers. The
original image's CORS status is carried through to the raster. The system
dependency is dav1d 1.3.0 or newer, also used by RUB's GStreamer plugin.

This path accepts an `avif` major brand, a single contiguous item per color
or alpha stream in one `mdat`, up to 64 top-level boxes, 1 MiB of metadata,
32 MiB of input and 16,777,216 decoded pixels. Container dimensions must
match the decoded frame. Each decode uses a single thread with a one-frame
delay. No data is fetched by the image decoder.

It handles 8-bit monochrome and identity RGB, 8/10/12-bit YCbCr with
4:2:0, 4:2:2 and 4:4:4 subsampling, 8-bit alpha, rotation and mirroring.
Output is 8-bit. ICC conversion, HDR tone mapping, animated AVIF, grids,
overlays, clean apertures and non-square pixels are outside this path.
Run the [image probes](../../tests/compat/images) for checks through HTML,
canvas and the display.
