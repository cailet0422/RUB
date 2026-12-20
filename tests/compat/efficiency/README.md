# Rendering efficiency checks

Run these probes on Linux with Python 3, Xvfb, xvfb-run, xauth and xdotool.
The tab probe also needs Pillow with XCB support and permission to read the
browser's `/proc` counters. Each run starts a temporary profile, a loopback
HTTP server and a separate X11 display. The shared harness disables automatic
updates, search suggestions and ad blocking.

## Tab presentation

```sh
python3 -B tests/compat/efficiency/run.py target/release/rub
python3 -B tests/compat/efficiency/run.py target/release/rub --software
```

Each page sets distinct document and inner scroll offsets. The foreground tab
animates while the other pages remain hidden. The probe checks actual X11 pixels
as it switches between tabs, resizes the window and closes all but the first tab.
Use `--tabs`, `--scrollers` and `--frames` to change the workload. The defaults
are three tabs, 24 scrollers per hidden page and 24 foreground animation steps.

Both runs use software OpenGL under Xvfb. The default exercises RUB's GL
compositor. The second also disables hardware acceleration in RUB to exercise
its CPU presentation path.

The JSON output reports process CPU time, elapsed time and minor page faults
during the animation. In the default single-process configuration it also
reports proportional set size (PSS) and anonymous resident memory in MiB.
The idle readings before animation and after resize and closure are medians
of the last three of five half-second samples. Peak values cover the animation
and can miss brief allocations between the 80 ms samples. Other processes
sharing library and executable pages affect PSS. Compare repeated runs on an
idle machine with identical build settings and workload arguments.

## Canvas 2D

```sh
python3 -B tests/compat/efficiency/canvas.py target/release/rub \
  --bench --fonts --text --writes --transfer --incremental --gradients --shadows --crop --limits --json results.json
python3 -B tests/compat/efficiency/canvas.py /usr/bin/chromium \
  --chromium --bench --fonts --text --writes --transfer --incremental --gradients --shadows --crop
```

The tests compare exact pixel values and exceptions for HTML canvases and
OffscreenCanvas. They exercise negative extents, clipped reads with transparent
padding, dirty rectangles, cropped image drawing, independent readbacks,
transformed clears, even-odd clips and drawing after a readback.
The optional `--fonts` cases draw and redraw local text and a synthetic
rectangular glyph from `tests/platform/axis.ttf` loaded via loopback HTTP,
a data URL and an ArrayBuffer. At four text baselines they distinguish
the font ascent and descent from the ink bounds, and check the displayed
glyph rows. They also check a line of 40 glyphs in both
the DOM and Canvas at a fractional advance of 9.6 CSS pixels per glyph.
Rounding each glyph to an integer would make the line 16 pixels too wide.
The `--text` cases compare logical and physical text alignment using
metrics and rendered alpha checksums. They cover explicit LTR and RTL,
inherited direction, changes to CSS direction, mixed scripts, combining
marks, variation selectors and ASCII whitespace. Both HTML and offscreen
contexts check language assignment, saving, restoring and resetting. With `--bench`, the
page times three batches of 240 label measurements and three batches
of four long lines. The width sums should match across builds on the
same machine when font selection and text advances are unchanged.

With `--writes`, the page replaces every pixel while a transformed clip
is active and verifies that subsequent draws still respect that clip.
Use `--transfer` to check both putImageData overloads after transferring
the backing buffer to another object.
The `--incremental` checks combine partial clears, transparency and
compositing with repeated pixel reads. They interleave clipped and unclipped
draws on canvases of different sizes and verify that each keeps its own
transform and backing pixels. They also cover opaque backgrounds followed
by a new clip, partial image data writes, alpha blending, compositing
and small clears. The `--crop` checks compare every
pixel of clipped drawImage calls, including negative source and destination
dimensions. They also draw an uninitialized canvas using six composition modes.

The `--gradients` cases check straight-alpha interpolation on linear and
radial gradients, legacy sRGB and modern Oklab color transitions, and
zero-length gradients used for filled and stroked text.

The `--shadows` cases check global alpha on images and gradients, XOR,
destination-atop, other blend modes and shadows outside the canvas.
With `--bench`, they also time three groups of three unblurred 512 × 512
gradient shadows and sample a pixel outside the source on every draw.

Use `--limits` only with RUB builds enforcing the canvas dimension and padded
readback limits. This option includes extreme signed coordinates and checks
that oversized requests fail before allocation.

With `--bench`, the page warms up a 1536 × 1024 canvas and times three batches
of 48 single-pixel reads from different positions. It reports all times and
the median in milliseconds, and checks the pixel sum. Timing and memory
statistics are diagnostic. The probes fail on functional errors.
Combining `--bench` and `--writes` also times three batches of three full
512 × 512 replacements. Each replacement follows a fill and ends with
a single-pixel readback to wait for rendering.
The `--incremental` benchmark uses the same 512 × 512 canvas and reads
one pixel after each 12 × 12 update. A second measurement moves a 32 × 20
highlight around a 1024 × 640 canvas, then clears its interior. Each of
three batches does four fills and four clears, reading one pixel after
each operation. The checks also cover clipped and transformed updates,
edges, fractional coverage, transparency and non-default compositing.

The optional WPT suite uses the same pinned checkout or fixture database
as the shared WPT runner. It contains 99 scripted pages for clearRect,
getImageData, putImageData, drawImage and compositing. The large crash
test is excluded. The pinned fixture database may omit the decorative
`/html/canvas/images/background.png` referenced by the test stylesheet.
Inspect the missing paths in the JSON separately from script assertions.

```sh
python3 -B tests/compat/wpt/run.py target/release/rub --root "$WPT_ROOT" --suite tests/compat/efficiency/wpt-canvas.txt --json wpt-canvas.json
```

Separate manifests cover 59 scripted shadow pages, 58 gradient pages
and 64 text pages. The gradient suite includes conic gradients, which RUB
does not currently support. Text coverage includes alignment, direction,
baselines, drawing, measurement, language-sensitive ligatures and
variation selectors.

```sh
python3 -B tests/compat/wpt/run.py target/release/rub --root "$WPT_ROOT" --suite tests/compat/efficiency/wpt-canvas-shadows.txt --json wpt-shadows.json
python3 -B tests/compat/wpt/run.py target/release/rub --root "$WPT_ROOT" --suite tests/compat/efficiency/wpt-canvas-gradients.txt --json wpt-gradients.json
python3 -B tests/compat/wpt/run.py target/release/rub --root "$WPT_ROOT" --suite tests/compat/efficiency/wpt-canvas-text.txt --json wpt-text.json
```

## Canvas backing stores

```sh
python3 -B tests/compat/efficiency/canvas_memory.py target/release/rub
```

The Linux probe uses Pillow and Xvfb to check both canvas readbacks and
the displayed pixels while keeping 12 canvases of 1280 × 720 alive.
It alternates between HTML and offscreen canvases and shows the first
HTML canvas. Use `--count` to choose a different number of contexts.
The default first full draw paints a solid background. Add `--chart` to
paint 32 bars on each background and sample both colors, forcing a real
raster pass for every canvas.

After warming up both types, the test measures blank contexts, one-pixel
writes, a first full draw, complete clears, sparse writes after a clear,
clipped redraws, width changes and a final draw. Each step reports
anonymous memory, PSS, process peak RSS, thread count, cumulative CPU time
and minor faults, and elapsed JavaScript time. Compare each memory sample with the
`before` reading in that run. Some work moves to the first draw when
the canvas defers allocating its backing store. Timing excludes the
subsequent screenshot and resource sampling.

Add `--dashboard` to show twelve charts simultaneously in a 3 × 4 grid.
The probe checks each screen position after presentation and reads back
two colors from every surface. It then updates a rectangle with
`putImageData`, repaints each chart, draws an overlay and resizes.
A copy drawn into a separate canvas must retain the original color.
The test waits two animation frames before checking each screenshot.
The JavaScript time excludes those frames. `twoFramesMs` includes both
animation callbacks and can vary with scheduling. `visibleMs` adds the
time spent waiting for a matching screenshot. This estimate includes
capture and polling overhead, and excludes local HTTP transit. Differences
in the process CPU counter include rendering up to each sample.

`rssMiB` reports resident pages and `privateMiB` counts private clean and
dirty resident pages. `heapRssMiB` covers only Linux mappings labeled
`[heap]`. It excludes separate anonymous mappings and allocator arenas.
Use `anonMiB` to include those anonymous allocations.

## Canvas web font retention

```sh
python3 -B tests/compat/efficiency/font_memory.py target/release/rub
python3 -B tests/compat/efficiency/font_memory.py target/release/rub --measure-only
```

This probe uses `/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf` from
Debian's fonts-dejavu-core package. It opens and closes three successive
tabs in a single RUB process. Each tab loads 16 independent FontFace
objects from copies of the same file and measures text. By default each
tab also draws filled and stroked text. The control run skips drawing in
the test tabs. Both warm up the built-in fonts before the first sample.

Compare anonymous resident memory after each tab closes with the initial
baseline. The script checks widths and pixel sums, and reports memory
without imposing a threshold on allocator or operating system behavior.

## Text shaping cache

```sh
python3 -B tests/compat/efficiency/shape_cache.py target/release/rub
python3 -B tests/compat/efficiency/shape_cache.py target/release/rub --stress
```

On Linux, compare the same binary configuration on an idle machine. The
probe warms up 48 short labels and two multilingual or plain long lines
before timing 2,400 label and 50 long-line measurements. A further set of
480 distinct short labels is measured five times in order. Each row records
the width sum and five JavaScript batch times in milliseconds. The sums
should match across equivalent builds using the same fonts.

With `--stress`, measure 1,024 distinct 2,048-letter lines using one face.
Use `--count` and `--length` to vary the workload. The probe revisits
the 32 newest lines three times and the 32 oldest lines once. A smaller
cache may increase the cost of revisiting evicted lines. Compare
`anonMiB` after `unique` with `generated` in the same run. The difference
includes allocator, JS string and browser overhead.

`cpuMs` covers CPU consumed between HTTP samples by browser threads alive
at both endpoints. `scriptMs` counts only threads named Script#... Both
include reporting overhead. They require Linux /proc schedstat support.

For paired comparisons, alternate A/B then B/A with the same CPU affinity
and retain each raw sample. The 48-label and two-line phases are warm.
The 480-label phase mixes cold entries with later passes. Scheduling and
GC can perturb individual batches, so report per-run spread as well as
typical times. Compare cumulative widths before comparing speed.

The repeated-label workload uses one generic family and a fixed locale.
Short labels that need font fallback and named families that may be
replaced by downloaded fonts bypass the canvas measurement cache.
Compare the `labels` batches with `distinct`, which cycles through more
labels than the cache can hold, and `lines`, which exercises long text.
The `canvas.py --text --fonts` checks include changing fonts and anchors,
reusing labels after eviction, and adding and removing a web font.

## CSS list counters

Run the local script assertions and visual pairs with the same viewport
and fonts for each browser. The script checks insertions, removals,
changes to ordered list attributes, nested scopes, generated content and
style containment. The reference pages use literal marker values.

```sh
d=tests/compat/efficiency
python3 -B tests/compat/wpt/run.py target/release/rub --root "$d" \
  --suite "$d/lists-local.txt" --json /tmp/rub-lists.json
python3 -B tests/compat/wpt/run.py target/release/rub --root "$d" \
  --suite "$d/lists-benchmark.txt" --json /tmp/rub-lists-time.json
```

The benchmark creates 192 rows for each of four cases, then changes a
color, appends a row, prepends a row and removes it. Each step includes
a synchronous height read. The three timing samples in milliseconds for
each step are under `cases[0].result.timings`. Compare medians and spread
with the same build profile. A leading insertion or removal changes the
visible value of all later numeric markers.

The `wpt-lists-ref.txt` and `wpt-lists-script.txt` manifests select
525 reference pairs and 16 script pages from the pinned extra suites
described in [the WPT runner guide](../wpt/README.md). For these lists
use the pinned WPT checkout or its fixture database as `--root` and
include `--batch-size 128 --continue-on-error`. Verify missing assets
and incomplete pages separately.

The custom counter fixtures cover live CSSOM mutation, rule insertion
and deletion, prefix and suffix inheritance, fallback, cycles, negative
values and padding. The script measures the generated text after each
mutation. A successful descriptor getter alone does not verify rendering.
The regional reference includes Hebrew zero, which uses decimal fallback
outside the CSS range of 1 to 10,999.

When comparing the pinned reference pairs, check both pages. Some
symbols() tests use an @counter-style rule on the reference side.
An engine missing both features can produce identical blank output.

For an update inside a larger document, run the same benchmark command
with `lists-dashboard.txt`. A page heading and the first item's value
change together. The test reads the second marker's width and checks the
height of 360 unchanged rows after a color change. Each result contains
six samples for each operation. Compare timings only when all twelve
checks pass in both builds.

HTML list coverage uses the same WPT runner and database. The
`wpt-html-lists-script.txt` and `wpt-html-lists-ref.txt` manifests
select the five testharness pages and 28 match pairs in the HTML
grouping-content directories for li, ol and ul. Manual pages are
excluded. The local reflection script checks IDL defaults and live
attribute conversions separately from marker appearance. It also reads
the width of a following marker and a generated label immediately after
changing their counters. Inserting unrelated nodes before these reads
would trigger extra layout and mask stale content.

The alias tests follow CSS Counter Styles Level 3 for canonical East
Asian names, N'Ko ordinal digits, CJK range fallback and explicitly
extended Roman ranges. The CSSOM test verifies descriptor serialization
only. The paired visual test uses literal Unicode text as its reference.

The ownership pair checks default marker ordinals separately from CSS
generated counters. Without an owning ol, ul or menu, an item can start
a new group under its parent. A legacy dir does not own an HTML list,
although the UA stylesheet resets its CSS list-item counter. The fixture
also exercises consecutive display:contents wrappers.

The generated alternative tests check CSSOM, invalid grammar and painting
for strings, counters and a single replacement image. The layout unit
test `alternative_text_is_used_for_name_from_content` checks AccessKit
labels for links and headings. These are the roles that currently support
names from descendants. This test does not exercise a platform screen
reader. An individual generated alternative is limited to 16 KiB of UTF-8.

The gradient pair compares six list markers with ordinary gradient
backgrounds on 16px squares. The test face has an ascent of 800 units
per 1,000 and uses a 40px font. The CSS embeds the existing
[metrics font](../layout/testfont.py) so the server needs only this
suite's root. Distinct stops avoid a one-channel rounding difference
between Chrome's interpolated backgrounds and marker images. The pair
also checks ordinary PNG and canvas image fragments. The script exercises
marker appearance, font-size changes and removal.

## Bidirectional static positions

```sh
d=tests/compat/efficiency
python3 -B tests/compat/wpt/run.py target/release/rub --root "$d" \
  --suite "$d/bidi-static.txt" --json /tmp/rub-bidi.json
```

The scripts place a zero-width inline box at each boundary, switch its
position to absolute with automatic insets, and compare its inline
coordinate. They check Arabic, Hebrew, emoji, numbers, directional
isolation, horizontal and vertical flows, adjacent boxes, line wrapping
and DOM ranges. The visual test draws a green bar at each hypothetical
position and compares those bars with in-flow boxes.

The 152 pairs in `wpt-bidi-static-ref.txt` are also in the pinned XHTML
suite. They use absolute positioning with automatic insets on both sides
of the parent's inline axis, split evenly between LTR and RTL parents.
Use the WPT checkout or XHTML fixture database as `--root`, with
`--batch-size 96 --continue-on-error`. These include orthogonal cases
that also fail in other engines. Check each pair against its WPT
reference before comparing browser totals.

The bidi run checks include lines of one, two, eight, 31, 32, 33 and 37
inlines in both directions, followed by a directional isolate and a
change back to the original direction. These exercise both sides of
the short-line allocation threshold.

For `unicode-bidi: plaintext`, the script compares each paragraph with
a control whose direction is explicit. The cases cover neutral content,
mixed scripts, emoji, indentation, physical and logical alignment,
line feeds and br elements. The paired visual test adds soft wrapping
and an isolate before the first strong character. The separate
`wpt-bidi-plaintext-ref.txt` selects 20 unmodified reference pairs from
the pinned base and extra suites. Use a WPT checkout or fixture database
containing both suites for those pairs.

Line-end trimming checks resize the same text between wide and narrow
columns. The cases exercise negative word spacing, preserved and
collapsed spaces, emoji, Hebrew and Arabic. The exact pair compares
lines that have removable spaces with their explicitly trimmed forms.

Use the separate `bidi-lines-benchmark.txt` for repeated width changes.
It reports raw layout timings in milliseconds for 240 paragraphs of
wrapping text and 240 groups of short labels with explicit breaks. Check
height assertions before comparing timings. Timing differences do not
affect pass or fail.

Inline ancestry tests check empty siblings, depths up to 64, reversing
the same nodes, subtree replacement, and mixed-direction runs. The exact
pair compares nested and flat colored regions with the same text. For
layout timings, `bidi-paths-benchmark.txt` resizes a stream alternating
448 spans and unwrapped text nodes, then 448 adjacent spans grouped into
shorter blocks. Compare the two groups separately and verify the reported
heights match.

The split-inline edge cases compare margins, borders and padding around
several interleaved runs with independent fragments in physical order.
The visual control uses separate shaping runs for the Latin letters
that straddle directional controls. The XHTML manifest
`wpt-bidi-edges-ref.txt` selects 24 unmodified CSS2 pairs. Run it
with the pinned checkout or XHTML fixture database and report unsettled
pairs separately from visual differences.

Leading spaces before punctuation can share a slice with the first
word. The tests compare trimmed and untrimmed input for visible ranges,
intrinsic sizes, emergency wrapping and editable caret positions. These
checks insert and delete text in the editable DOM, leaving the system
clipboard untouched. Preserved spaces, no-break spaces, Korean text
and supplementary characters serve as controls.

The text fragment tests verify range geometry and selection across
narrow and wide layouts. They include vertical text, transformed
containers, first-letter styling, preserved spaces, and editable DOM
insertion with Korean, emoji and combining marks. They do not simulate
a platform IME session.

The separate `bidi-fragments-benchmark.txt` records layout times for
100 Korean messages and 100 mixed-language paragraphs. Each group
alternates between 186 and 410 CSS pixels six times. Use identical
fonts on each run, check the final heights, and compare the timing
samples for each language group separately.

On Linux, run the optional process benchmark in an isolated Xvfb
session from the repository root. Both arguments must be RUB builds.
To control CPU placement, prefix the command with `taskset` using
available cores on your system.

```sh
python3 tests/compat/efficiency/fragments.py /path/to/before /path/to/after --json /tmp/text.json
```

Each launch in ABBA order uses a fresh profile. Samples bracket the
workload between a warm frame with one row per language and the final
restored layout after two animation frames. The report includes process
CPU and elapsed milliseconds, their ratio in cores, and Linux process
memory in KiB. USS sums private clean and dirty memory. Growth is
relative to the warm frame. VmHWM is peak RSS since process startup.
These readings include renderer and allocator activity. They cannot
isolate heap allocations or quantify changes in other build profiles.
The report pools the individual layout timings per group and checks
all heights for stability across launches.

The soft wrap checks compare ranges in a single text node with
independent spans per word or ideograph. They include letter and word
spacing, justified lines, vertical writing, RTL text, accents, emoji
and editable caret hit testing. The visual pair preserves the original
scripts across the split. Compare each engine against its own reference
and keep any subpixel raster differences in the report.

The first-letter checks compare a text node styled with
`::first-letter` against a control with an explicit span. They check
selection, caret hit testing and partial ranges before and after
punctuation, supplementary characters, accents and collapsed spaces.
The same word and ideograph geometry checks also run with a styled
initial in both writing modes.

Break opportunity tests span one to six words or ideographs. The
checks cover CJK keep-all suppression, repeated and nonbreaking spaces,
combining marks, emoji and fallback fonts across width changes.
