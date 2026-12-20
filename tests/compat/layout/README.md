# CSS layout and rendering checks

Run the focused suite from the repository root on Linux. It needs Python 3,
Xvfb, xauth, xdotool and Pillow with XCB support. The shared compatibility
adapter creates a new Xvfb display and temporary browser profile for each run.
The fixture server listens on 127.0.0.1 on an ephemeral port. The Chromium
comparison uses its normal sandbox.

```sh
python3 -B tests/compat/layout/run.py target/release/rub --json /tmp/layout-rub.json
python3 -B tests/compat/layout/run.py /usr/bin/chromium --chromium --json /tmp/layout-chromium.json
python3 -B tests/compat/layout/run.py target/release/rub --extended --json /tmp/layout-extra.json
```

The default suite has 130 checks. Pass `--extended` to either browser to
include 293 more geometry, hit and mutation checks and 135 more screenshot checks.
The vertical text fixtures use a deliberately asymmetric face to test both
rotation directions, mixed orientation, upright text and paragraph overrides.
They check advance geometry and painted pixels independently. The adapter
focuses the document before checking `::selection` so inactive window colors
cannot hide incorrect highlights in RTL, sideways and vertical text.
Multi-column checks cover column height, automatic and explicit wrap, overflow
in the inline direction, writing modes, row decorations, dynamic resizing and
splitting a single in-flow block into several clickable client rectangles.
They include short content constrained only by a maximum height. Anchor
checks cover orthogonal auto-size, dynamic offsets and missing anchors.
Gap decorations cover aligned RTL tracks, spanning items, intersections,
overlap order, insets, visibility around spanning cells, right-to-left placement
and wrapped flex lines. Interior caps next to empty tracks and the widths of
intersecting rules are sampled before and after a change in pen order. List
checks compare fixed and automatic repeats, reversed placement and a billion
logical repetitions painted in four gaps. A trailing comma is rejected under
the CSS Values comma-separated list grammar.
The local metrics.ttf fixture has distinct x and cap heights, Latin and
ideographic advances. The font-size-adjust checks measure rendered advances
and font-relative units as the metric, scale and inheritance change. Three
CSS faces share a single file with an independently loaded JS font to catch
stale cache entries for size, ascent, descent and gap overrides. To
regenerate the fixture, install fontTools and run `python3 -B tests/compat/layout/testfont.py`.
Normal test runs only need the checked-in font.
Clip paths are checked in five stages, including after changes to the winding rule,
viewport, zoom and path coordinates. The same interior points are checked via
`elementFromPoint()` and via captured pixels, including clipped descendants.
The motion path checks exercise curve length, tangent direction, disconnected
subpaths, anchors, transform order, hit testing, animation and scroll overflow.
SVG tests resolve paths, circles, rectangles and polylines by fragment ID.
The motion URL cases position the moving box away from its origin to
distinguish coordinates relative to a containing block from coordinates
relative to the box itself. Chrome 159 adds the box offset and also retains
the old geometry on the live path mutation in this fixture. The reference
for the former follows WPT `css/motion/offset-path-url-008.html` through
`010.html`. The clip tests exercise both objectBoundingBox and userSpaceOnUse,
including transforms, a hole with even-odd winding and a moving rectangle.
These cover subgrid line limits and alignment, large gaps, the last-baseline
fallback for a single item, `:has()` with an ancestor outside the subject,
writing-mode changes and percentage sizing inside an orthogonal block.
The tests also cover placement in both directions, reversed flex axes,
static positions before and after a style change, and intrinsic contributions
from aspect ratios on resize. In perpendicular flows, the tests compare
min-content, max-content and fit-content under changing available space.
They cover automatic minimums for visible and clipped overflow, explicit
limits, scroll containers and dynamic changes to the intrinsic child size.

Each case reports an identifier, actual value, expected value and outcome.
A failed assertion returns a nonzero exit status. A timeout or missing
screenshot marker is a harness error. No engine-specific expected failures
are silently accepted. This suite exercises a sample of real behavior,
including the following cases.

* Flex sizing, wrapping and gaps, grid tracks, auto-fit, subgrid, named
  container queries, container units, the cascade, nesting and aspect ratios.
* Live descendant, sibling, checked-state, insertion and removal changes for
  `:has()` and filtered `:nth-child()` selectors.
* Logical geometry in right-to-left layouts. Vertical writing is exercised
  separately on a nested element and on a document root in a local iframe.
* CSS `zoom`, offset and scroll metrics, computed sizes, fixed and sticky
  positioning, transforms, hit testing, clipping and stacking.
* Desktop window resizing, media queries, viewport units, browser zoom with
  Ctrl+= and reset with Ctrl+0.

The subgrid checks include partial and reversed spans, live track changes
without resizing the parent, nesting, empty and zero-width tracks, implicit
tracks, RTL, named lines, padding and local gap overrides. They exercise
inheritance of resolved tracks. Each shared axis is limited to 1,024 tracks
and 4,096 names. Each layout pass also limits the combined number of lines
and names shared by a grid to 65,536. A span over budget falls back to
independent layout. Very large gaps that would require negative track sizes
are approximated. Full intrinsic sizing and cross-grid baseline sharing for
subgrid descendants are still incomplete. A nested vertical writing mode in
a horizontal document also depends on orthogonal-flow layout support.

Geometry checks generally allow 0.1 CSS pixels for rounding and 1 pixel for
viewport dimensions. Screenshot checks sample interiors away from edges,
allowing a difference of 3 per RGB channel. Three colored marks 480 CSS
pixels apart horizontally and 300 vertically locate the page on screen and
measure its scale independently of `devicePixelRatio`. The scale tolerance
is 0.012 and the reported pixel-ratio tolerance is 0.001. A separate color
per stage guards against stale frames. The same paint groups are sampled
at normal and 110% browser zoom. This is independent of per-element CSS zoom.

## Targeted Web Platform Tests

`wpt-cases.txt` lists 288 distinct test pages at WPT revision
`985fa51c79f7b1faa7f6140e8b6f7d9fbbc73a0d`. Use the shared runner with
a local checkout of this revision or a matching SQLite fixture store.

```sh
python3 -B tests/compat/wpt/run.py target/release/rub \
  --root /path/to/wpt --suite tests/compat/layout/wpt-cases.txt \
  --json /tmp/layout-wpt-rub.json --save /tmp/layout-wpt-diffs
```

Substitute `/usr/bin/chromium --chromium` for the RUB executable to compare.
The sample covers CSS Writing Modes, zoom in CSS Viewport and CSSOM View,
and relational and filtered selectors. It contains 175 testharness pages and
113 reference pairs. The selection favors locally runnable HTML with no
testdriver actions or dynamic server requirements. Eligible paths were
ordered by the SHA-256 of each suite line with up to 80 script pages and
40 reference pairs per CSS module.

`wpt-subgrid.txt` uses the same selection process for an additional 26
testharness pages and 40 reference pairs under `css/css-grid/subgrid`.
To preserve interruption records and continue in a fresh profile when a
test stops responding, run the sample in small batches.

```sh
python3 -B tests/compat/wpt/run.py target/release/rub \
  --root /path/to/wpt --suite tests/compat/layout/wpt-subgrid.txt \
  --continue-on-error --batch-size 10 --json /tmp/subgrid-wpt-rub.json
```

The runner counts script assertions and exact screenshot matches separately.
Inspect interruptions, harness errors, timeouts and missing assets alongside
failures. Chromium may also fail individual tests. The samples cover a small
part of WPT. Deduplicate by path before combining with a wider WPT suite.

## Corners and float shapes

```sh
python3 -B tests/compat/layout/curves.py target/release/rub --json /tmp/curves-rub.json
python3 -B tests/compat/layout/curves.py /usr/bin/chromium --chromium --json /tmp/curves-chromium.json
python3 -B tests/compat/layout/curves.py target/release/rub --paths --rub-limits --json /tmp/curves-limits.json
python3 -B tests/compat/wpt/run.py target/release/rub \
  --root /path/to/wpt --suite tests/compat/layout/wpt-shapes.txt \
  --continue-on-error --batch-size 10 --json /tmp/shapes-wpt-rub.json
```

The first two commands run the same 100 checks. The fixture changes the
floating side, writing direction and shape on one element. It measures
the offset of each of six lines, with a tolerance of 0.1 CSS px. Twelve
corner cases compare hit tests and real pixels separately against expected
interior samples at all four corners. Three include a clipped child. The
curve fixture allows a 20-level difference per RGB channel for edge
antialiasing and rejects unrelated background colors.

Pass `--paths` to either engine for 24 extra checks of arcs, quadratics,
relative axis commands and two disconnected contours. The added arcs
and quadratics allow a 0.25 CSS px difference in measured line offsets.
The subpath test expects no exclusion where a line touches the top or
bottom of a subpath without crossing it. Chromium 156 fills the gap on
right floats in both text directions and fails those two checks.
The optional `--rub-limits` mode adds 25 RUB-specific checks. It exhausts
the corner reservation budget and checks rounded fallback in both the
screen image and the hit test. It also checks rectangular float placement
after 64 custom shapes. The full `--paths --rub-limits` run has 149
checks. The WPT list contains 33 corner and 118 shape pages.

Custom corner clips share a reservation of 4,096 pieces per stacking
tree. Each box reserves space for its border, padding, content and overflow
clips. A bevel uses a shallow circular arc with midpoint error below 0.002
of the corner radius in either axis. Arbitrary superellipses use up to 16
arc segments per corner. Large radii can show these segment boundaries.
Border strokes, shadows, outlines and overlapping concave corners still
have limitations.

The line layout uses the intersection of a shape with each line's full
height. It keeps rectangular bounds for float placement and clearance.
The limits per formatting context are 64 shapes and 512 edges. Placement
falls back to the margin box after 64 unsuccessful line searches. Shape
margins on ellipses with unequal axes use an expanded ellipse. A run too
wide for the available space can move down by a full line instead of the
minimum distance necessary to fit. Image alpha is unsupported and uses
a rectangular float, including for gradients.

For `shape-outside`, CSS `shape()` and SVG `path()` resolve coordinates in
the reference box and preserve separate subpaths. Quadratic and cubic
Béziers, smooth commands and elliptical arcs are sampled with a target
linear interpolation error of 0.125 CSS px. For an upper bound M on the
second derivative over the unit parameter interval, the implementation
chooses n segments so M / (8 n²) is at most 0.125. This bound concerns
geometric approximation before coordinate rounding. It does not bound
line displacement at shallow contour tangents. A path exceeding 512
commands, 64 contours or the remaining edge budget falls back to the
rectangular float. Very large coordinates and nonfinite path data also
fall back. Exclusions use the outermost contour extent within a strip,
so cancelling subpaths and self-intersections may differ from exact
fill-rule evaluation. The float parser does not enable additional `clip-path`
or `offset-path` syntax.

### Grid and media queries

Run `python3 -B tests/compat/wpt/run.py BINARY --root tests/compat/layout --suite tests/compat/layout/local.txt --json /tmp/logical.json`.
The `logical` group is included in `tests/compat/check.py`. It checks physical
coordinates, borders, padding, gaps and text measurement in grids with mixed
writing directions. A nested grid inherits the track names in the same
physical locations, including when its first row starts on the right.
The media page compares the device size with the screen and exercises a
live MediaQueryList across two synchronous frame resizes and queued events.

For the paired WPT runs use the same driver with the WPT checkout as
`--root` and either `wpt-grid-logical.txt` (234 documents) or `wpt-media.txt`
(38 documents) in this directory as the suite. Use `--batch-size 128` on
both sides, add `--chromium` for Chrome, and retain the two JSON reports.
The five tentative navigator.preferences pages have harness errors on
both sides. The comparison reports both the full intersection of
assertions and a second count excluding pages with run or request errors.

The additional sizing cases compare in-flow and inset-constrained text
and switch the parent between two vertical writing directions. The media
environment page checks sandboxed CSS and resize, change and animation
callback order across nested frames. The custom-media page edits live
lists on cloned stylesheets, checks unselected and cyclic queries, and
shares nested dependencies across 37 levels. Stylesheet definitions stay
scoped to the stylesheet environment. Desktop defaults and the browser
toolbar differ from an application-mode Chromium test window.

### CSS custom functions

Use the same WPT driver with `wpt-functions.txt` for 30 documents and
`wpt-if.txt` for 11 more. Keep each result separate. Three function
documents at revision `985fa51` request `functions/resources/utils.js`
even though the file lives one directory higher. The primary WPT run
preserves the original paths and counts those harness errors.

To reproduce the separate diagnostic pass in a POSIX shell, set `WPT`
to a checkout of that revision and `BINARY` to a RUB executable. Run from
the RUB repository root. For Chrome use its executable and add `--chromium`.
Only the path to the shared helper changes. The script and all three
documents stay byte-identical to the upstream files.

```sh
set -eu
root=$(mktemp -d)
group=css/css-mixins/functions
mkdir -p "$root/resources" "$root/$group/resources"
cp "$WPT/resources/testharness.js" "$WPT/resources/testharnessreport.js" "$root/resources/"
cp "$WPT/css/css-mixins/resources/utils.js" "$root/$group/resources/"
for page in function-definition-scope function-relative-units function-parameter-scoping
do
    cp "$WPT/$group/$page.html" "$root/$group/"
    printf '%s/%s.html\n' "$group" "$page" >> "$root/pages.txt"
done
python3 -B tests/compat/wpt/run.py "$BINARY" --root "$root" \
    --suite "$root/pages.txt" --json "$root/diagnostic.json" --batch-size 128
printf '%s\n' "$root/diagnostic.json"
```

The local `functions.html` fixture also checks descriptor enumeration,
live CSSOM edits, tree scope, parameter defaults, attribute invalidation,
conditional groups, recursive calls, invalid declarations and nested
substitution inside a standard property.

The same fixture checks that returning `revert-rule` or `revert-layer`
from a function revisits the next eligible declaration and its dependencies.
It distinguishes `:host::part()` in the same shadow tree from an ordinary
host selector in the outer tree. The fixture checks part matching at element
creation. Live edits of part names can still differ across engines.
