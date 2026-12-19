# Servo Canvas 0.9.0

This directory contains the [servo-canvas 0.9.0 sources](https://crates.io/crates/servo-canvas/0.9.0)
from [Servo d3c09dcb](https://github.com/servo/servo/tree/d3c09dcb1e33f1106af961a2bb2e9db953b1edf8/components/canvas)
with RUB patches under [MPL 2.0](LICENSE). The original crate archive's SHA-256
is `be975c7ab3c4ffa64e5209bdf1689e91eb3b5e1c92c8136b3eb25b889fd7c2f4`.

The CPU backend delays allocating pixels and workers for transparent
or solid-color canvases. Large targets can reuse one idle Vello context
on the canvas thread between flushes. Open clips and pending scenes remain
exclusive to their own target.

A presented CPU canvas shares its immutable RGBA buffer with WebRender
in single-process mode. Reads can use the same storage. A partial update
gets a private copy only while another reader still needs the old image.
A full replacement can discard the old image without copying it.

The original Vello backends discarded shadowed rectangle and image draws.
RUB sends the source through the regular drawing code in every case.
When a shadow is visible, it paints the shadow with the same composition
operation at a device-space offset before painting the source. A shadow
outside the canvas still acts as a transparent source for Porter-Duff
operations that clear the destination beyond source coverage.

Solid unblurred shapes reuse the original geometry. Other unblurred
shadows recolor the temporary pixels in place. Blur uses a one-channel
alpha mask and the `image` crate's three-pass Gaussian approximation.
The CPU backend shares image pixels between the shadow and source
passes. Global alpha is applied once on output. The DOM's canvas
origin checks remain in place.

Temporary shadow layers are limited to 2048 pixels on either axis,
1,048,576 padded pixels and blur up to 64. The solid vector path
needs no layer and supports bounds up to 65,535 on either axis.
Limits also include 4096 gradient stops or dash values and image
inputs of up to 4 MiB. Unsupported and over-budget cases still draw the
source. Filled and undashed stroked paths support up to 4096 elements.
Image patterns must repeat along both axes and fit the image limits.
Text, dashed paths and partially repeating patterns still lack shadows.
