# selectors 0.43.0

The source and Cargo.toml come from the [upstream crate](https://crates.io/crates/selectors/0.43.0).
The MPL 2.0 headers from the [original commit](https://github.com/servo/stylo/tree/32359dc3f17780ee269980cb7a3a7f8597a1dc0e/selectors) remain intact. See LICENSE for the full license.

The release archive has SHA-256 hash `474a2075f58859e8482495e1a2ae9634754ee383ad09a3c4093b8d9a51910fa3`.

In `matching.rs`, when `::part()` crosses the host within the same shadow tree, RUB applies the [CSS Shadow rules for matching the host](https://drafts.csswg.org/css-shadow-1/#host-element). Selectors from outside the tree and exported parts follow the original host path.
