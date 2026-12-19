# RUB HTML parser changes

This directory vendors the library from [html5ever 0.40.1](https://crates.io/crates/html5ever/0.40.1)
at [d7232d746d3112f08926d169591576bd12fe2fdf](https://github.com/servo/html5ever/tree/d7232d746d3112f08926d169591576bd12fe2fdf/html5ever).
The original crate SHA-256 is `456a1a377e608e555d22ddab27ac0114bc7a7b4199078108e34c2aeae6c9b130`.
The upstream MIT and Apache 2.0 licenses are included. Only library sources,
their dependencies, the licenses and the README are retained.

The [HTML tokenizer](https://html.spec.whatwg.org/multipage/parsing.html#processing-instruction-open-state)
recognizes processing instructions across input chunks, including rule-based
fallback to bogus comments. Tree construction shares comment insertion
positions and uses `TreeSink::create_pi`. HTML fragment serialization closes
these nodes with `?>`. Tests live in `tests/compat/legacy_dom`.
