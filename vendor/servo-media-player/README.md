# Servo Media Player 0.9.0

Published Rust sources and normalized manifest from
[servo-media-player 0.9.0](https://crates.io/crates/servo-media-player/0.9.0)
under [Mozilla Public License 2.0](LICENSE).
[Upstream source at d3c09dcb](https://github.com/servo/servo/tree/d3c09dcb1e33f1106af961a2bb2e9db953b1edf8/components/media/player).

The original crate archive has SHA-256 digest
`7a645a44f425f52dd413b03bb051f373fe31da5b66f51af215a4bfa071ddfa2f`.

The optional Player.video_playback_counters method gives the script thread a
shared pair of atomic counters independent of the pipeline lifetime. Reading
the totals does not acquire a player lock or instantiate a backend.
Implementations without playback telemetry return None.

The optional `mse` feature adds one `StreamType` variant for the internal
handle of a MediaSource attachment. The default interface is unchanged.

For a raw frame the returned Arc owns the copied or converted pixels.
Returning the original decoder buffer to its pool immediately avoids pinning
both representations. Texture frames still own their source until the final
consumer releases the frame. See the `frame_ownership` unit tests.
