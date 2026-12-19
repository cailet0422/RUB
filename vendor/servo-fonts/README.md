# Servo Fonts 0.9.0

The library here comes from the [servo-fonts 0.9.0 crate](https://crates.io/crates/servo-fonts/0.9.0),
[Servo d3c09dcb](https://github.com/servo/servo/tree/d3c09dcb1e33f1106af961a2bb2e9db953b1edf8/components/fonts),
under the [MPL 2.0](LICENSE). The original crate SHA-256 is
`c6f04078b19855639a8226ebf47d02966f39e240f6c765941f68391872794763`.
The upstream integration-test targets, test fonts and crate lockfile are omitted.

RUB uses FreeType's linear 16.16 horizontal advance for scalable Linux
outlines. This prevents the rounding error of an integer advance from
accumulating over a line of text. Bitmap strikes and synthesized bold keep
their original advance calculations. Rasterization and hinting settings are
unchanged. A zero-size face has zero glyph advance and scalable outlines
below one CSS pixel respect the requested fraction of FreeType's minimum
size. If a legacy page requests a missing Arial, Times New Roman,
Courier New or related family, the Linux font service tries the corresponding
Liberation family when installed. Explicitly installed families take
precedence and missing fonts still fall through to the next CSS family.
