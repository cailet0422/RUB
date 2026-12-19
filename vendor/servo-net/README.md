# Servo Net 0.9.0

This directory contains the production sources from
[servo-net 0.9.0](https://crates.io/crates/servo-net/0.9.0), licensed under
[Mozilla Public License 2.0](LICENSE).
[Upstream at d3c09dcb](https://github.com/servo/servo/tree/d3c09dcb1e33f1106af961a2bb2e9db953b1edf8/components/net).

The original crate archive has SHA-256 digest
`4e4a81cdfd98a2462d0aa61223048c4a33cced3839b14f63034b988c8173456f`.
Omitted the upstream test suite, test-only TLS material and its `test_util`
module, along with the corresponding test target and dev dependencies from
the normalized manifest. The browser does not use that test harness.

## Streaming media

`http_loader.rs` avoids retaining a second complete response in the network
thread for asynchronous HTML audio/video GET requests with a Range header
when the request or response explicitly forbids storage. This applies only
to 200/206 responses in a document pipeline, with DevTools disabled, no
preload ID and no integrity metadata. Cacheable responses and requests
requiring replay or integrity checks keep the original body accumulator.

The usual Fetch channel still carries each chunk and completion signal.
This leaves HTTP requests, CORS and CSP enforcement, response headers,
byte ranges, seeking, cache policy and cancellation logic in the normal
Servo path. See [media checks](../../docs/media.md).
