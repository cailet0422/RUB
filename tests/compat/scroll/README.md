# Scroll input and snap checks

From the repository root, run the fixture in a fresh Xvfb session with the same
dependencies as the other Linux compatibility checks. The runner uses the shared
loopback harness, a temporary profile, X11 wheel input, and Pillow with XCB.

```sh
python3 tests/compat/scroll/run.py target/debug/rub --json /tmp/rub-scroll.json
python3 tests/compat/scroll/run.py /usr/bin/chromium --chromium --json /tmp/chromium-scroll.json
```

The fixture checks CSS parsing, absolute and directional DOM scrolling,
mandatory and proximity snaps, logical padding and margin, transforms,
resnapping after layout, oversized areas, nested containers, visibility,
RTL and vertical writing, the root viewport, and a 2,048-item list.
An actual wheel detent must move the second panel into view. Its offset,
hit-test result and pixels are checked independently.

The default suite has 42 checks. Use `--extended` on either run for 70 checks,
including scroll and scrollend ordering after a target moves, changes to
writing mode at both automatic and fixed widths, focus among initially
aligned cards, conflicting two-axis targets and alignment inside oversized
areas. It also checks two horizontal cards in a vertical panel and a chain
of 32 alternating writing modes before and after resizing a child.

## Overscroll boundaries

Run `--chain` separately to check 54 assertions using real wheel input and
the Space key. Each input must reach its intended target as a trusted event.
The fixture also verifies which box actually moves. Cases cover the local
range and the boundary, physical and logical axes, style changes, short
pages, nested scrollports, a child browsing context, and boxes with hidden
or absent overflow. Scripted scrolling is checked separately.

```sh
python3 tests/compat/scroll/run.py target/debug/rub --chain --json /tmp/rub-chain.json
python3 tests/compat/scroll/run.py /usr/bin/chromium --chromium --chain --json /tmp/chromium-chain.json
```

The compositor tests in `vendor/servo-paint-api/tests/compositor.rs` cover
touch input, diagonal deltas and restricted axes across multiple levels.
Servo has no local edge glow or bounce, so `chain` and `auto` allow the same
ancestor movement, while `contain` and `none` both prevent it.

## Scroll tree lookup checks

`--lookup` checks offset reads and writes with 16 and 2,048 sibling frames.
Each batch reports elapsed milliseconds along with a value that must match
exactly. The checks include repeated hits, misses, moving content, a sticky
descendant and removal of a scroll frame during relayout. Compare medians of
multiple runs on the same machine and build profile. Timings are diagnostic
and have no pass threshold.

```sh
python3 tests/compat/scroll/run.py target/debug/rub --lookup --json /tmp/rub-lookup.json
```

## Smooth scrolling

`--smooth` runs 70 checks on the CSS default and explicit DOM behaviors for the
viewport and elements. It checks intermediate offsets, exact endpoints,
independent animations, interruption by an instant or a replacement scroll,
nested and repeated `scrollIntoView` requests, focus, layout clamping, mandatory
snap targets and the number of `scrollend` events. When a style change selects
a new snap target, the scroll box follows its own `scroll-behavior`. A layout
change that moves the same selected target should update its position immediately.
Run this mode with reduced motion disabled to check the animation path.

```sh
python3 tests/compat/scroll/run.py target/debug/rub --smooth --json /tmp/rub-smooth.json
python3 tests/compat/scroll/run.py /usr/bin/chromium --chromium --smooth --json /tmp/chromium-smooth.json
```

## Scroll anchoring

`--anchor` checks whether visible content keeps its position when siblings
resize, appear or disappear. It also checks `overflow-anchor` exclusions,
explicit scrolling, a zero offset, changes in computed style, scroll padding,
independent nested scroll boxes, transitions into and out of flow, positioned
descendants, text moving between lines, a vertical writing mode and the viewport.

```sh
python3 tests/compat/scroll/run.py target/debug/rub --anchor --json /tmp/rub-anchor.json
python3 tests/compat/scroll/run.py /usr/bin/chromium --chromium --anchor --json /tmp/chromium-anchor.json
```

## CSSOM View geometry

`--geometry` checks the offset parent and coordinates for fixed, absolute
and in-flow descendants of transformed and contained boxes. It also checks
zoom boundaries and the first fragment of positioned inline parents in
horizontal and vertical text, with left-to-right and right-to-left direction.

```sh
python3 tests/compat/scroll/run.py target/debug/rub --geometry --json /tmp/rub-geometry.json
python3 tests/compat/scroll/run.py /usr/bin/chromium --chromium --geometry --json /tmp/chromium-geometry.json
```

`--range` checks text selections and caret positions in horizontal, vertical,
and right-to-left Hebrew text, partial surrogate pairs and combining
sequences, collapsed spaces and text expansion. It checks wrapped lines,
nested elements, transforms, scrolling and shadow trees. Three timing cases
read a small range ending at its ancestor 20 times with 0, 64 and 1,024
unrelated siblings. Only the selected width determines pass or fail.

`--range-extended` adds orthogonal inline blocks, ASCII text with
`unicode-bidi: bidi-override`, and `writing-mode: sideways-lr`. These
probes depend on support for the corresponding layout features and report
all mismatches. The core tests use sized vertical blocks and Hebrew text
to isolate range geometry from these layout dependencies.

```sh
python3 tests/compat/scroll/run.py target/debug/rub --range --json /tmp/rub-range.json
python3 tests/compat/scroll/run.py /usr/bin/chromium --chromium --range --json /tmp/chromium-range.json
```

## Hit testing

`--hits` checks `elementFromPoint` and `elementsFromPoint` with separate
and collapsed table borders, tracks with backgrounds, a cell with pointer
events disabled and spacing between cells. It also covers transformed and
clipped boxes, corner radii, inertness and nested scrolling. The timing
cases query 50 points among 48 or 1,536 inline boxes, with and
without rounded corners. Each returned element must match the intended box.

```sh
python3 tests/compat/scroll/run.py target/debug/rub --hits --json /tmp/rub-hits.json
python3 tests/compat/scroll/run.py /usr/bin/chromium --chromium --hits --json /tmp/chromium-hits.json
```

## Caret queries

`--caret` checks `caretPositionFromPoint` and the legacy `caretRangeFromPoint`
against measured text boundaries. Cases include Hebrew, vertical writing,
combining sequences, UTF-16 offsets, nested scrolling, scaled text and
open and closed shadow roots. Inserting text before a saved caret checks
that the position keeps its offset while the live range follows its text.

```sh
python3 tests/compat/scroll/run.py target/debug/rub --caret --json /tmp/rub-caret.json
python3 tests/compat/scroll/run.py /usr/bin/chromium --chromium --caret --json /tmp/chromium-caret.json
```

## Image maps

`--maps` checks the hit area returned by `elementFromPoint`, the image
box returned by `elementsFromPoint`, and the target of real mouse presses,
releases and clicks. It covers shape aliases, malformed coordinates,
overlapping areas, transforms and changes to the map's name and tree order.

```sh
python3 tests/compat/scroll/run.py target/debug/rub --maps --json /tmp/rub-maps.json
python3 tests/compat/scroll/run.py /usr/bin/chromium --chromium --maps --json /tmp/chromium-maps.json
```

## SVG point containment

`--svg` calls `isPointInFill()` and `isPointInStroke()` in the local
coordinate system of each shape. The cases cover open and closed paths,
curves, fill rules, dash offsets, cap and join styles, `pathLength`, live
point values, transforms and invalid coordinates. The HTML fixture also
exercises SVG geometry in browsers that cannot run testharness scripts
inside a standalone SVG document.

```sh
python3 tests/compat/scroll/run.py target/debug/rub --svg --json /tmp/rub-svg.json
python3 tests/compat/scroll/run.py /usr/bin/chromium --chromium --svg --json /tmp/chromium-svg.json
```

## Inline SVG hit testing

`--svg-hits` checks the first hit, the complete stack of SVG shapes,
and the target of an actual mouse press, release and click. It includes
transforms, CSS zoom, nested viewports, stroke dashes, visibility, paint,
geometry edits and changes to paint order. A timing row records 500
point queries on the same image after a mutation.

```sh
python3 tests/compat/scroll/run.py target/debug/rub --svg-hits --json /tmp/rub-svg-hits.json
python3 tests/compat/scroll/run.py /usr/bin/chromium --chromium --svg-hits --json /tmp/chromium-svg-hits.json
```

## Constructed stylesheets

`--constructed` holds a live rule list across synchronous and asynchronous
replacement. It checks retained grouping rules and lazy children, repeated
adoption of one sheet, cascade order, and separate document and shadow
tree stylesheet lists. It also checks relative and absolute CSSStyleSheet
base URLs, invalid URLs, and construction inside an opaque document.

```sh
python3 tests/compat/scroll/run.py target/debug/rub --constructed --json /tmp/rub-constructed.json
```

## Stylesheet adoption

`--adoption` covers document and shadow-root array operations, duplicate
entries, rejected indexed assignments, template documents and a host
moved to an iframe and back. It retains the original array to verify
identity and checks focus, hit testing and style after each transfer.

`--adoption-cost` reports four sets of 64 pushes and 64 pops for a
document and a shadow root. Run both binaries on the same idle host and
compare elapsed times separately for each owner.

```sh
python3 tests/compat/scroll/run.py target/debug/rub --adoption --json /tmp/rub-adoption.json
python3 tests/compat/scroll/run.py target/debug/rub --adoption-cost --json /tmp/rub-adoption-cost.json
```

## Preferred stylesheets

`--preferred` checks selection by title across HTML style and link
elements, including alternate, persistent and explicitly disabled
sheets. It also checks shadow root isolation and CSS imports from a
second loopback origin. Quirks mode permits a plain text stylesheet only
on the same origin, including its redirect chain.

The plain text import event follows the pinned WPT `style-error-01.html`.
Chrome for Testing 159 fires `load` in that case. Both engines must ignore
the response as CSS on the standards-mode page.

```sh
python3 tests/compat/scroll/run.py target/debug/rub --preferred --json /tmp/rub-preferred.json
```

## Imported stylesheets

`--imports` checks parent and owner links, relative URLs, live media lists
and nested rule mutations. A second temporary server on a different
loopback port checks that cross-origin sheet contents remain inaccessible
after direct and redirected requests, and after replacing the link URL.
The server also records whether a false `supports()` condition triggered
a request. Chrome for Testing 159 requested that resource in our run.

```sh
python3 tests/compat/scroll/run.py target/debug/rub --imports --json /tmp/rub-imports.json
```

## Inline stylesheets

`--inline-style` checks parser and script-created styles, an imported
sheet, media and type changes, moving a sheet between document and
shadow trees and the identity of retained CSSOM rules. Two initially
identical sheets must remain independent after a CSSOM mutation.

```sh
python3 tests/compat/scroll/run.py target/debug/rub --inline-style --json /tmp/rub-inline-style.json
```

SVG stylesheets use the same style block processing. `--svg-style`
checks sheet ownership, imports, detached and moved styles, retained
rules and a nonce-restricted frame. `--svg-paint` samples pixels across
an actual click that edits the CSSOM, changes a media condition and
disables a sheet. XML serialization must still return the original
source text.

```sh
python3 tests/compat/scroll/run.py target/debug/rub --svg-style --json /tmp/rub-svg-style.json
```

## Inline SVG paint

`--svg-paint` samples the pixels of a chart before and after a real
click changes the chart class. Checks include group inheritance,
`currentColor`, visibility, alpha, stroke width, text size, a local
gradient and unchanged inline styles. The font check counts solid ink
inside separate label regions, allowing for system font differences.
A family name with XML punctuation checks escaping. A separate image
must keep its own colors without fetching the page's test font. The
fixture verifies that no computed attributes appear in DOM or XML output.

```sh
python3 tests/compat/scroll/run.py target/debug/rub --svg-paint --json /tmp/rub-svg-paint.json
```

## SVG client rectangles and repeated queries

`--svg-box` checks screen-space geometry for rendered and hidden SVG elements,
including transformed descendants, group bounds, nonzero borders, scrolling
and character caret positions under a scaled viewBox. `--svg` also probes
ellipse fill and stroke edges along their Euclidean normals.

`--svg-bench` checks 300 point queries on each chart of 64 rectangles,
circles or ellipses, both with and without a stroke. Five rounds rotate
the order of these six cases. Each JSON row reports the first query on a
new scene in `parse` and the remaining 300 queries in `ms`. For two builds
A and B, launch in A, B, B, A order on the same machine and build profile.
Compare medians of ten rounds per chart, including the rectangle controls.
Only exact hit targets determine pass or fail.

```sh
python3 tests/compat/scroll/run.py target/debug/rub --svg-box --json /tmp/rub-svg-box.json
python3 tests/compat/scroll/run.py target/debug/rub --svg-bench --json /tmp/rub-svg-bench.json
```

## Scrolling to inline SVG targets

`--svg-scroll` checks transformed groups, geometry, references, nested
viewports and text inside a scrolling box. The checks combine
`scroll-margin`, `scroll-padding`, borders and transforms with the
nearest container option. They also cover hidden nodes and propagation
to the document viewport.

```sh
python3 tests/compat/scroll/run.py target/debug/rub --svg-scroll --json /tmp/rub-svg-scroll.json
```

## SVG font loading and selections

`--svg-range` uses the small test face from `../layout/metrics.ttf` under
three independent URLs. Only the face for visible Latin text should load.
The page checks the resolved font after `document.fonts.ready`, ranges
across a `tspan`, collapsed carets, changed geometry and hidden ancestors.
The transformed vertical measurements allow 0.75 CSS pixels for font
metric rounding. Chrome 159 returned a nonzero range after hiding the
ancestor, so its run reports that row separately.

```sh
python3 tests/compat/scroll/run.py target/debug/rub --svg-range --json /tmp/rub-svg-range.json
```

## SVG viewport writing modes

`--svg-root` changes the writing mode and text orientation of a
fixed-size SVG viewport. The letters must follow those changes while
the physical image size and position of the next block stay fixed.

```sh
python3 tests/compat/scroll/run.py target/debug/rub --svg-root --json /tmp/rub-svg-root.json
```

## SVG text geometry

`--svg-text` compares the character count, advance widths, positions,
rotations, extents and point lookup against independent text measurements.
The fixture covers whitespace, combining marks, nested spans, bidirectional
and vertical text, explicit offsets, `textLength`, font and content edits,
and out-of-range indexes. Geometry checks use coordinates, allowing
legacy engines to return SVGPoint and SVGRect.

```sh
python3 tests/compat/scroll/run.py target/debug/rub --svg-text --json /tmp/rub-svg-text.json
python3 tests/compat/scroll/run.py /usr/bin/chromium --chromium --svg-text --json /tmp/chromium-svg-text.json
```

`--svg-path` checks SVG text positions and tangent rotations along
horizontal, vertical and curved paths. It compares inline and referenced
paths before and after editing the path, offset or target. The page also
checks `lengthAdjust` reflection and selection across nested spans.

```sh
python3 tests/compat/scroll/run.py target/debug/rub --svg-path --json /tmp/rub-svg-path.json
```

## Emergency line breaking

`--wrapping` checks unbroken words, explicit newlines, combining marks,
right-to-left and vertical lines, whitespace, the `word-wrap` alias and
intrinsic sizes. The `--caret` mode also exercises wrapped text controls.
Each timing row measures ten width changes on an already shaped paragraph.
Compare the same browser and build profile across multiple runs. Pass or fail
depends only on the line heights and glyph geometry.

```sh
python3 tests/compat/scroll/run.py target/debug/rub --wrapping --json /tmp/rub-wrap.json
python3 tests/compat/scroll/run.py /usr/bin/chromium --chromium --wrapping --json /tmp/chromium-wrap.json
python3 tests/compat/wpt/run.py target/debug/rub --root /path/to/wpt \
  --suite tests/compat/scroll/wrap-visual.txt --json /tmp/wrap-visual.json
```

## Same-document history

`--history` checks the initial fragment position at load and whether a
handler can override it. It clicks a real fragment link and checks the order of `popstate`,
scroll restoration and `hashchange`. It then checks manual and automatic
restoration for duplicate URLs, replacement of a middle entry, back and
forward jumps, pruning after a new branch and rejected cross-origin URLs.
The fixture uses a temporary browser profile.

```sh
python3 tests/compat/scroll/run.py target/debug/rub --history --json /tmp/rub-history.json
python3 tests/compat/scroll/run.py /usr/bin/chromium --chromium --history --json /tmp/chromium-history.json
```

## Layout timings

`--measure` times repeated changes to the last row of a 64- or 1,024-row
list. The scroll position must stay stable at the top, after scrolling with
`overflow-anchor: none`, and with anchoring enabled. Each case runs three
batches in rotating order. It then times five batches of 300 `offsetParent`
reads for inline ancestors spanning 1, 128 or 512 lines. The report includes
the actual fragment counts. Compare medians across multiple launches on the
same build profile and hardware. Only correctness determines pass or fail.

```sh
python3 tests/compat/scroll/run.py target/debug/rub --measure --json /tmp/rub-scroll-measure.json
```

## Pinned web-platform tests

The pinned WPT runner can exercise the wider snap suite. Pass the matching WPT
checkout or the existing verified fixture database as `--root`.

```sh
python3 tests/compat/wpt/run.py target/debug/rub --root /path/to/wpt \
  --match '(css-scroll-snap/|snapped)' --batch-size 25 --json /tmp/snap-wpt.json
python3 tests/compat/wpt/run.py target/debug/rub --root /path/to/wpt \
  --suite tests/compat/scroll/wpt.txt --batch-size 10 --json /tmp/scroll-wpt.json
```

The second command covers five overscroll parsing and logical-axis pages,
32 pages for smooth scrolling, snap changes and scroll completion,
57 scroll anchoring pages, 17 CSSOM View offset geometry pages,
42 history and navigation pages, 35 range and rectangle pages,
30 more point query pages, 11 caret pages, 8 image map pages,
2 SVG stroke geometry pages, 13 text wrapping pages,
11 SVG hit testing pages, 40 SVG text measurement pages and
8 additional SVG coordinate and client geometry pages.
The local input fixture exercises real wheel and keyboard effects that the
script-only harness cannot synthesize.


Run the larger SVG pointer-events stress page on its own with an idle
machine. Its 8,910 checks include the full matrix of visible, hidden and
transparent fill and stroke combinations over text cells. The page has
a 65-second harness timeout.

```sh
python3 tests/compat/wpt/run.py target/debug/rub --root /path/to/wpt \
  --suite tests/compat/scroll/svg-stress.txt --batch-size 1 --json /tmp/svg-stress.json
```
