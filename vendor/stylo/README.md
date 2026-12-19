# Stylo 0.25.0

This directory contains the published Rust sources, build helpers and normalized
manifest of [stylo 0.25.0](https://crates.io/crates/stylo/0.25.0). The original
archive has SHA-256 `3b42955722cdfe8a394830450cb4087403e9e2fa00ec6148f8de599d56499fb3`.
The upstream revision is [aa6c7fb3](https://github.com/servo/stylo/tree/aa6c7fb3609149a26d6f9064efbb0355e9d33f92/style).
Stylo and the local changes are distributed under [MPL 2.0](LICENSE).
Third-party build helpers retain their own license notices.

RUB enables the existing parser for `@container`, the container shorthand
and six container-relative length units in Servo builds behind the
`layout.css.container-queries.enabled` preference. The corresponding CSSOM
and measurement code is in `servo-script` and `servo-layout`. Gecko-only
bindings and browser-specific initialization remain disabled.

Additional changes cover container and anchor queries, CSS shapes and
corner styles, orthogonal flow guards, and Typed OM declarations. The
numeric type exponent accessor exposes existing dimension data. Fallback
tokens keep whitespace after the comma, with a recursion limit for nested
references. Shorthands expose a single variable stream only while the
longhands represent the same pending substitution. The flag used for
synchronous geometry inside skipped content is local to Servo layout.
