# Servo Canvas 0.9.0

This directory contains the [servo-canvas 0.9.0 sources](https://crates.io/crates/servo-canvas/0.9.0)
from [Servo d3c09dcb](https://github.com/servo/servo/tree/d3c09dcb1e33f1106af961a2bb2e9db953b1edf8/components/canvas)
with RUB patches under [MPL 2.0](LICENSE). The original crate archive's SHA-256
is `be975c7ab3c4ffa64e5209bdf1689e91eb3b5e1c92c8136b3eb25b889fd7c2f4`.

The original Vello backends discarded shadowed rectangle and image draws.
RUB sends the source through the regular drawing code in every case. For
source-over, it first paints a shadow at a device-space offset through the
destination clip. Solid unblurred shapes reuse the vector geometry.
Blur and image draws use a temporary alpha mask and the `image` crate's
three-pass Gaussian approximation. Global alpha is applied once on output.
The DOM's canvas origin checks remain in place.

Shadow work is limited to 2048 pixels on either axis, 1,048,576 padded
pixels, blur up to 64, up to 4096 gradient stops or dash values and image
inputs of up to 4 MiB. Unsupported and over-budget cases still draw the
source. Filled and undashed stroked paths support up to 4096 elements.
Image patterns must repeat along both axes and fit the image limits.
Text, dashed paths and partially repeating patterns still lack shadows.
