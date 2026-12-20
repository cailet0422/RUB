# servo-fonts-traits 0.9.0

This directory contains the library source and Cargo.toml from [servo-fonts-traits 0.9.0](https://crates.io/crates/servo-fonts-traits/0.9.0) on crates.io.
The original MPL 2.0 headers remain intact. See LICENSE for the full license.

- Upstream repository — [servo/servo](https://github.com/servo/servo/tree/d3c09dcb1e33f1106af961a2bb2e9db953b1edf8/components/shared/fonts)
- Release archive SHA-256 — `3f8a7c001c743744f7a25f81cafbf0dea8848bb4fdbb6c4101ac8c30a0d87495`

In `font_template.rs`, RUB extracts the width, style, and weight comparisons from the font selection function into a separate method.
This lets CSS fonts awaiting download use the same matching rules as registered fonts.
Comparing distances in order of width, slope, and weight avoids rounding errors from a weighted floating-point sum.
Following the [CSS Fonts 4 matching algorithm](https://drafts.csswg.org/css-fonts-4/#font-style-matching),
the slope comparison uses an 11-degree threshold and handles ranges that include zero. The default angle for `oblique` remains 14 degrees.
