# servo-xpath 0.9.0

This directory contains the library source and Cargo.toml from [servo-xpath 0.9.0](https://crates.io/crates/servo-xpath/0.9.0) on crates.io.
The original MPL 2.0 headers remain intact. See LICENSE for the full license.

- Upstream repository — [servo/servo](https://github.com/servo/servo/tree/d3c09dcb1e33f1106af961a2bb2e9db953b1edf8/components/xpath)
- Release archive SHA-256 — `78fbf1e1e1ef5229f421d07ed2b33eb4a4aa9ae384f26f7c5f510f666fb2dc41`

RUB modifies `src/eval.rs` and `src/parser.rs`.
For a prefixed test such as `d:*`, the parser resolves the namespace and treats only the local name as a wildcard.
Under [XPath 1.0 section 2.3](https://www.w3.org/TR/1999/REC-xpath-19991116/#node-tests), names and wildcards match attribute nodes only on the attribute axis. On other supported axes, they match elements.
The DOM iterators for `following` and `preceding` already exclude the context node, so traversal keeps the first neighbor.
See `../servo-script/xpath.rs` for the DOM iterators and attribute owner handling.
Run the regression tests in `tests/compat/legacy_dom/xpath-axes.html`.
