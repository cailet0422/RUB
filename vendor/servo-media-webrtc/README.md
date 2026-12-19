# Servo Media WebRTC 0.9.0

The normalized [servo-media-webrtc 0.9.0](https://crates.io/crates/servo-media-webrtc/0.9.0)
crate is from [Servo](https://github.com/servo/servo/tree/d3c09dcb1e33f1106af961a2bb2e9db953b1edf8/components/media/webrtc)
under the [Mozilla Public License 2.0](LICENSE). SHA-256 of the published archive
is `9eebff1fc2c8b1682b78cd47f992ebceaa1bae876805e84f3f2b93f0d98d9a12`.
Omitted the redundant unnormalized manifest and nested lockfile. The local
`NewChannel` event passes negotiated data channel metadata to the DOM instead
of discarding the remote label, ID, ordering and protocol.
