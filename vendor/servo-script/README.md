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

- `dom/webrtc/rtcdatachannel.rs` creates an outgoing data channel only for a
  local request. The original eager `unwrap_or` would also create one while
  accepting a peer's channel, causing both peers to create further channels.
- Form controls dismiss the select popup on blur, commit color changes through
  the native input and change events, and leave programmatic updates alone
  when the embedder dismisses either picker.
