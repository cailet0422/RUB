# Servo Paint API 0.9.0

This directory contains the published Rust sources, tests and normalized manifest from
[servo-paint-api 0.9.0](https://crates.io/crates/servo-paint-api/0.9.0), under the
[Mozilla Public License 2.0](LICENSE). The upstream source is
[components/shared/paint](https://github.com/servo/servo/tree/d3c09dcb1e33f1106af961a2bb2e9db953b1edf8/components/shared/paint).
The SHA-256 digest of the crate archive is
`a28fc8cde8cb0e5fab88cda84bdc0b94ab0d3127decf91af9ecd6b8755dfbbf5`.

RUB adds `PaintMessage::ScrollStateApplied` and its sender. Layout acknowledges
a compositor scroll over the existing script-to-paint channel. This orders the
acknowledgement relative to display lists from the same script thread without
a synchronous round trip. See [the renderer](../servo-paint/README.md).
