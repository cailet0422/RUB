# Image rendering probes

Run from the repository root on Linux with Python 3.10+, Xvfb, xauth,
xdotool and Pillow 11.3+ built with XCB, AVIF and animated WebP support.
The shared [harness](../harness.py) starts each browser in a fresh profile
and virtual display. Chromium uses its normal sandbox.

Debian 13 ships an older Pillow without AVIF support. In the x86-64
test environment created by `packaging/linux/dependencies.sh --tests`,
use the same isolated environment as the Linux package build.

```sh
python3 -m venv /tmp/rub-tests
. /tmp/rub-tests/bin/activate
python3 -m pip install --require-hashes --only-binary=:all: -r tests/compat/images/requirements-linux.txt
```

```sh
python3 -B tests/compat/images/run.py target/release/rub --json /tmp/rub-images.json
python3 -B tests/compat/images/run.py /usr/bin/chromium --chromium --json /tmp/chromium-images.json
```

To run all optional checks together, install FFmpeg with libaom-av1 and
the AVIF muxer, then run this command.

```sh
python3 -B tests/compat/images/run.py target/release/rub \
  --svg-coordinates --svg-sprites --svg-bbox --svg-lengths --svg-geometry \
  --svg-dom --css-masks --mask-gradients --canvas-shadows \
  --extended-avif /usr/bin/ffmpeg --json /tmp/rub-images-all.json
```

Pass `--svg-coordinates` for the SVG point, matrix and rectangle factories,
subtree ID and viewport lookup, local and screen transforms, viewBox fitting
and nested viewports. A painted rectangle and an inverse coordinate query
check the same translation.

Pass `--svg-sprites` to check same-document references between SVG roots.
Pixel samples cover symbol viewports, bare geometry, legacy XLink, nested
references, a source mutation and two mutually referencing groups. These
tests do not require fetching any external sprite sheet.

Pass `--svg-bbox` for bounding boxes on SVG roots, groups, curves,
detached shapes, hidden children and local references. A separate safety
probe repeats a cyclic reference 32 times. It records duration and the
first result, accepting either an empty box or an explicit InvalidStateError.
That probe only checks termination and the shape of the result.

Pass `--mask-gradients` for twelve comparisons of linear and radial alpha ramps
in inline SVG masks, CSS URL masks pointing to SVG and direct CSS gradient
functions. These three rendering paths have separate capability limits.
The probes check opaque, partly transparent and fully transparent pixels,
direction, abrupt stops, repeating patterns, an offset ellipse and a
large tile.

Pass `--css-masks` for twenty checks of CSS alpha masks. These use PNG,
SVG, inline data, a CSS variable, a pseudo-element, an element containing a
child, transformations, position, contain and cover. A large CSS tile checks the
visible region of an 8192-pixel SVG mask. The unscored `maskFragment`
observation records the pixels of a local URL reference. A separate port checks
both an allowed and a blocked mask, including reuse of an ordinary opaque
image URL. An anonymous Canvas draw checks that extracting the alpha plane
for a mask preserves the image’s RGB channels at the same URL. The HTTP
server checks the anonymous mask request's Origin and the absence of the
local test cookie. The test profile is discarded.

Pass `--svg-lengths` for six checks of `SVGLength`, `SVGAnimatedLength` and
the effect of changing a rectangle's width and position through SVG DOM
attributes. These include conversion, read-only values and errors.

Pass `--svg-geometry` for fifteen checks of local path lengths and samples
along SVG shapes. They include absolute and percentage lengths, clipping
the requested distance to the shape, malformed paths, smooth control-point
reflection and a visible pair of markers positioned using measured points.
Length and coordinate probes allow 0.05 user units of error. One case
separately checks the SVG 2 return interface, `DOMPoint`. Coordinates
are checked even in browsers returning a legacy `SVGPoint`.

Pass `--canvas-shadows` for sixteen additional checks. These sample source
and shadow pixels for clipped rectangles, paths, gradients, repeating
patterns and scaled images. A translated image with partial alpha checks
blur falloff and a device-space offset. Two large cases check whether the
original opaque source survives when rendering the shadow is expensive.
Those two do not require a visible shadow. For the supported limits see
[Servo Canvas](../../../vendor/servo-canvas). Two origin checks exercise
image draws with and without CORS, including a read in the shadow region.

Pass `--svg-dom` for fourteen additional checks of SVG numeric and URL attributes.
These update filter offsets, gradient stops and `use` references after paint,
replace direct and nested children, edit presentation attributes and embedded
style text, then sample the display. They also probe live wrapper identity,
number-pair setters, invalid data, mutation observation, `pathLength` and
the interaction between `href` and its XLink predecessor. The report records
a lone trailing comma in a scalar filter attribute separately because engines
differ in their treatment of that syntax.

Pass `--extended-avif /usr/bin/ffmpeg` for 33 additional generated AVIF cases.
This option needs FFmpeg with libaom-av1 and AVIF muxing. It covers 10-bit
and 12-bit YCbCr input, monochrome and alpha images, 4:2:0, 4:2:2 and 4:4:4
chroma layouts, odd and one-pixel dimensions, and all eight orientations.

Use `--screenshot /tmp/images.png` to save one full display capture. If
`--json` is omitted, the report goes to stdout. A failed check returns exit
status 1. Browser startup errors, missing dependencies and timeouts fail
the run.

The runner generates tiny fixtures in memory and serves them on two ephemeral
ports on `127.0.0.1`. The second port lets a different origin serve an image
with or without CORS permission. The probes check authorized canvas reads
and require a `SecurityError` when reading a tainted canvas.

- Static file checks cover PNG and indexed PNG, BMP, ICO, GIF, baseline and
  progressive JPEG, WebP, AVIF, alpha, all eight JPEG EXIF orientations,
  AVIF rotation and mirroring, and SVG. They check decoded dimensions and
  sample four canvas pixels from each image.
- HTML checks cover `decode()` fulfillment and rejection, the `decoding`
  hint, reflected image candidate lists, density correction, width
  descriptors, `sizes`, media queries and `picture` MIME selection.
- Canvas checks include blob decoding, cropping, flipping, SVG patterns,
  64 draws from a detached SVG image, source changes and image bitmaps.
- X11 samples check visible colors, transparency, CSS image-set, filters,
  object fitting and positioning, external SVG viewBox alignment, inline
  SVG references and filters. Animation checks require both solid colors
  in each displayed GIF, APNG and WebP across repeated captures.

The JSON records `id`, `ok`, `actual`, `expected` and a `kind` of
`script`, `display` or `request` for each case.
Colors are compared against values chosen before encoding. Lossy and
display comparisons allow an absolute error of 8 per channel. Screen
checks locate a calibration marker and require device pixel ratio 1.
The script separately records how a partially truncated AVIF is handled
in `observations.truncatedAvif`. A decoder may report success without
producing visible pixels. The rejection checks use unambiguously invalid
files, including an AVIF header fragment without an image item.

These are targeted regression checks. They sample selected pixels, do not
measure frame timing or monitor color management, and make no claim about
all files in a format. AVIF probes cover static files within the
[decoder's supported subset](../../../vendor/servo-pixels).

## Interpreting the results

The checks use authored expectations. A browser used for comparison
can fail them. For example, the `getBBox()` checks request independent
DOMRect objects and local bounds on detached or hidden shapes. A browser
returning a legacy SVGRect or an empty box will be reported as a mismatch.

The [SVG implementation notes](../../../vendor/servo-script/) and
[CSS mask notes](../../../vendor/servo-layout/) describe limits that these
probes cannot establish. In particular, SVG text metrics, external sprite
sheets, HTML within SVG, arbitrary CSS transforms and inherited page
styles in serialized SVG images require additional coverage. Mask tests
use a single tile. They do not establish coverage of composited layers,
conic gradients or luminance masks.
