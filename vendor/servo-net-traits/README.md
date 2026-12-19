# Servo Net Traits 0.9.0

This directory contains the [servo-net-traits 0.9.0 sources](https://crates.io/crates/servo-net-traits/0.9.0)
from [Servo d3c09dcb](https://github.com/servo/servo/tree/d3c09dcb1e33f1106af961a2bb2e9db953b1edf8/components/shared/net)
with RUB patches under [MPL 2.0](LICENSE). The original crate archive's SHA-256
is `834bd68f32a2e2e0f1469062b6e9470056309fa0d8ab7b0ee9e92e40d514ebb7`.
The upstream standalone tests, binary test data and crate lockfile are omitted.

RUB adds `ImageCache::snapshot_vector_image` for synchronous Canvas reads of
an already-loaded SVG. The caller supplies the original URL, requesting
origin, CORS mode and vector image identity. A failed lookup yields no pixels.
Rendering and memory limits are implemented by [servo-net](../servo-net).
