# Servo Net 0.9.0

This directory contains the [servo-net 0.9.0 sources](https://crates.io/crates/servo-net/0.9.0)
from [Servo d3c09dcb](https://github.com/servo/servo/tree/d3c09dcb1e33f1106af961a2bb2e9db953b1edf8/components/net),
with RUB patches under [MPL 2.0](LICENSE). The original crate archive's SHA-256
is `4e4a81cdfd98a2462d0aa61223048c4a33cced3839b14f63034b988c8173456f`.

## Connections

RUB uses the same proxy selection for HTTP, HTTPS and WebSockets. The proxy
transport performs TLS to HTTPS proxies before opening a tunnel. SOCKS4a and
SOCKS5 pass the destination name to the proxy. Plain HTTP can use absolute-form
requests. A denied or invalid selection and a failed proxy connection are
terminal errors. An explicit PAC resolver receives only the destination
origin on a blocking worker. Refer to [the host policy](../../src/network_policy.rs)
and [loopback checks](../../tests/platform/proxy.py).

## Media playlists

`resource_thread.rs` routes initial same-origin HTTP(S) HTML media requests
for `.m3u8` to `hls.rs`. It fetches clear VOD playlists and segments
through the existing Fetch context, retaining policy checks and cancelling
on redirect, cross-origin references, unsupported tags or size overruns.
This is a sequential MPEG-TS/fMP4 path with a maximum of 512 KiB per
playlist, 16 MiB per segment and 4,096 segments. Script requests continue
to receive the original playlist. See the loopback request-policy tests
under [tests/media](../../tests/media).

## Navigation

RUB's host registers one receiver for attachments and PDF documents.
`http_loader.rs` bounds the queue to four 64 KiB chunks and prevents a second
copy in the HTTP cache. `fetch/methods.rs` hands out the response body only
after normal response checks. The receiver can decline by dropping its end.
The document stays on screen via a 204 response. Downloads retain the request
method and its credential context. Script fetches and subresources are unaffected.
History traversal will not automatically resubmit a previous form. Interception
tracks the current hop through redirects to apply the correct URL policy.
