# Servo Script Bindings 0.9.0

This directory contains the normalized source distribution of
[servo-script-bindings 0.9.0](https://crates.io/crates/servo-script-bindings/0.9.0),
from [Servo components/script_bindings](https://github.com/servo/servo/tree/d3c09dcb1e33f1106af961a2bb2e9db953b1edf8/components/script_bindings)
under the [Mozilla Public License 2.0](LICENSE). The crate archive has SHA-256
`09ad82fec7474c9eb617084276fa3e85ea10bbe33cd50e76b7c57f11b37eb423`.
The unpublished manifest, build cache marker and nested lockfile are excluded.
Third-party sources and WebIDL files retain their original license notices.
Servo generates both its DOM interface map and Rust bindings from this crate.
RUB uses it together with the corresponding local `servo-script` source.

## Local changes

- Anchor and area elements reflect the `download` attribute for generated files.
- WebCodecs audio and video interfaces, WebIDL generation settings and CanvasImageSource
  support for VideoFrame.
- MediaCapabilities.decodingInfo and the Navigator and WorkerNavigator getters.

The optional `mse` feature adds the three MediaSource, SourceBuffer and
SourceBufferList interfaces, a URL.createObjectURL overload and a MediaSource
option for HTMLMediaElement.srcObject. Their WebIDL and DOM implementations
are excluded together when the feature is disabled.
