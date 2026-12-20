# RUB web standards comparison log

December 19–20, 2026 UTC · Linux x64 and Windows x64 · [Web Platform Tests 985fa51](https://github.com/web-platform-tests/wpt/tree/985fa51c79f7b1faa7f6140e8b6f7d9fbbc73a0d) · Chrome for Testing 159.0.8154.112

These runs use identical inputs and methods. We selected cases to measure the impact of changes to RUB. They cannot establish overall web standards coverage. Numbers identify development builds. Build 94 was optimized. Individual feature experiments from build 98 onward used debug builds. Check the Chrome version and denominator for each table.

## v0.5.0-beta.2 font and SVG checks

We selected 2,086 of the 30,009 pages by matching `font|svg|korean|hangul` in each test path. All three builds used the same five filtered lists, a batch size of 128 and the same WPT revision. The sample contains 873 script pages and 1,213 reference tests. It emphasizes fonts and SVG, so its percentages are not directly comparable with the full release results below.

The [Linux](trend-fonts-svg-beta2-linux.json) and [Windows](trend-fonts-svg-beta2-windows.json) reports list the binary hashes, input lists and per-area counts. The [first Windows run](https://github.com/cailet0422/RUB/actions/runs/50589411346) covers beta.1 and Chrome. The [second](https://github.com/cailet0422/RUB/actions/runs/50593816499) covers beta.2. A script assertion counts only if all three runners reported it. A reference pair counts only when all three captured both pages. Each browser compares its test image with its own reference. Matching requires identical pixels.

### All common results

| Platform | Pages | Type | Common results | RUB beta.1 | RUB beta.2 | Chrome 159 |
|---|---:|---|---:|---:|---:|---:|
| Linux | 2,086 | Script assertions | 12,590 | 10,750 (85.39%) | 10,750 (85.39%) | 11,689 (92.84%) |
| Linux | 2,086 | Reference pairs | 1,162 | 650 (55.94%) | 656 (56.45%) | 886 (76.25%) |
| Windows | 2,086 | Script assertions | 12,588 | 10,755 (85.44%) | 10,755 (85.44%) | 11,704 (92.98%) |
| Windows | 2,086 | Reference pairs | 1,163 | 629 (54.08%) | 634 (54.51%) | 855 (73.52%) |

### Pages without missing requests or execution errors in any run

| Platform | Pages | Type | Common results | RUB beta.1 | RUB beta.2 | Chrome 159 |
|---|---:|---|---:|---:|---:|---:|
| Linux | 1,942 | Script assertions | 12,427 | 10,722 (86.28%) | 10,722 (86.28%) | 11,556 (92.99%) |
| Linux | 1,942 | Reference pairs | 1,162 | 650 (55.94%) | 656 (56.45%) | 886 (76.25%) |
| Windows | 1,941 | Script assertions | 12,423 | 10,725 (86.33%) | 10,725 (86.33%) | 11,569 (93.13%) |
| Windows | 1,941 | Reference pairs | 1,163 | 629 (54.08%) | 634 (54.51%) | 855 (73.52%) |

On Linux, 360 assertions and 51 reference tests lacked a result in at least one browser. The beta.2 run recorded 82 pages with a timeout, a blank capture or another execution error and 25 pages with missing requests. These groups can overlap.

On Windows, 362 assertions and 50 reference tests lacked a result in at least one browser. The beta.2 run recorded 82 pages with a timeout, a blank capture or another execution error and 29 pages with missing requests. These groups can overlap.

In the common set, beta.2 matched six more reference pairs on Linux and five more on Windows. The shared script scores stayed level. The [SVG stroke width](https://wpt.live/css/css-viewport/zoom/svg-stroke-width.html) and [viewBox](https://wpt.live/css/css-viewport/zoom/svg-viewBox.html) cases went from blank captures in beta.1 to matches in beta.2 on both systems. They sit outside the common totals because beta.1 had no usable image.

Some image matches also disappeared. On both platforms [an SVG descendant selector](https://wpt.live/svg/linking/reftests/use-descendant-combinator-002.html) changed from a match to a mismatch. Inspection on Linux showed that both beta.1 images omitted the shape, so the original match hid a problem. In beta.2 the shape appeared black in the test and green in the reference. Font loading and frame timing can also change individual captures.

The [Korean text checks](../../compatibility.md#korean-text) exercise the Windows user locale and a Linux environment with no installed Korean fonts. The WPT comparison alone does not measure that behavior.

## v0.5.0-beta.1 release comparison

We ran the [released executables](https://github.com/cailet0422/RUB/releases/tag/v0.5.0-beta.1) and Chrome for Testing 159 on the same 30,009 selected pages per operating system. The [test guide](../../../tests/compat/wpt/README.md) describes the five lists, matching rules and source revision. Each script assertion counts once when both browsers report it under the same name on the same page. Reference pairs count when both browsers captured the test and its reference. A match requires identical pixels within a browser. Fonts, scrollbars and antialiasing affect the results.

See the paired results for [Linux](../compatibility-0.5.0-beta.1-linux.json) and [Windows](../compatibility-0.5.0-beta.1-windows.json), the [comparison between RUB builds](../compatibility-0.5.0-beta.1-platforms.json) and the [Windows replay](https://github.com/cailet0422/RUB/actions/runs/50584661499). The files identify the binaries by SHA-256. The smaller denominators below exclude any page affected by a missing resource, an execution error or a blank capture in either browser.

### All paired results

| Platform | Pages | Type | Pairs | RUB | Chrome 159 |
|---|---:|---|---:|---:|---:|
| Linux | 30,009 | Script assertions | 180,565 | 159,640 (88.41%) | 170,013 (94.16%) |
| Linux | 30,009 | Reference pairs | 19,825 | 13,689 (69.05%) | 16,475 (83.10%) |
| Windows | 30,009 | Script assertions | 180,158 | 159,222 (88.38%) | 169,589 (94.13%) |
| Windows | 30,009 | Reference pairs | 19,827 | 12,372 (62.40%) | 14,930 (75.30%) |

### Pairs from pages without missing resources, execution errors or blank captures

| Platform | Pages | Type | Pairs | RUB | Chrome 159 |
|---|---:|---|---:|---:|---:|
| Linux | 28,633 | Script assertions | 177,910 | 157,690 (88.63%) | 167,548 (94.18%) |
| Linux | 28,633 | Reference pairs | 19,789 | 13,665 (69.05%) | 16,446 (83.11%) |
| Windows | 28,603 | Script assertions | 177,435 | 157,211 (88.60%) | 167,047 (94.15%) |
| Windows | 28,603 | Reference pairs | 19,762 | 12,321 (62.35%) | 14,874 (75.27%) |

Linux had 340 assertions reported only by RUB and 1,307 reported only by Chrome. The harness or driver recorded errors on 98 RUB pages and 40 Chrome pages. Requests for missing resources affected 789 RUB pages and 1,093 Chrome pages. The categories can overlap.

Windows had 746 assertions reported only by RUB and 1,308 reported only by Chrome. The harness or driver recorded errors on 99 RUB pages and 40 Chrome pages. Requests for missing resources affected 642 RUB pages and 1,123 Chrome pages. The categories can overlap.

### Additional script tests shared across all four runs

For the [5,246 pages in the two additional script lists](trend-release-extension-scripts.json), 98,340 assertions appeared in all four runs. Another 1,307 did not. These pages are already included in the release totals above.

| Platform | RUB | Chrome 159 |
|---|---:|---:|
| Linux | 86,925 (88.39%) | 91,991 (93.54%) |
| Windows | 86,924 (88.39%) | 91,985 (93.54%) |

## Recent comparisons

| Area | Common sample | RUB | Chrome 159 | Results |
|---|---|---:|---:|---|
| CSS Typed OM and related tests · Linux | 12,370 assertions | 11,468 (92.71%) | 11,742 (94.92%) | [C20](trend-release-typed.json) |
| Font matching | 9 image pairs | 8 (88.89%) | 7 (77.78%) | [131](trend-html-font-matching-R131.json) |
| Font matching | 122 assertions | 115 (94.26%) | 113 (92.62%) | [131](trend-html-font-matching-R131.json) |
| CSS custom functions | 461 assertions | 461 (100%) | 443 (96.10%) | [131](trend-func-R131.json) |
| Additional CSS function tests | 18 assertions | 18 (100%) | 16 (88.89%) | [131](trend-func-sup-R131.json) |
| CSS conditionals | 306 assertions | 306 (100%) | 297 (97.06%) | [131](trend-ifcss-R131.json) |
| HTML stylesheet linking | 236 assertions | 226 (95.76%) | 230 (97.46%) | [129](trend-html-style-R129.json) |
| Additional CSSOM stylesheet tests | 148 assertions | 143 (96.62%) | 146 (98.65%) | [129](trend-sheet-extra-R129.json) |
| SVG style elements | 15 assertions | 15 (100%) | 15 (100%) | [128](trend-svg-style-wpt-R128.json) |
| SVG text | 355 assertions | 321 (90.42%) | 290 (81.69%) | [128](trend-svg-text-R128.json) |
| Grid and writing modes | 90 image pairs | 59 (65.56%) | 80 (88.89%) | [127](trend-grid-logical-R127.json) |
| Media queries | 1,809 assertions | 1,743 (96.35%) | 1,685 (93.15%) | [127](trend-media-query-R127.json) |
| Grid and writing modes | 1,641 assertions | 1,246 (75.93%) | 1,419 (86.47%) | [127](trend-grid-logical-R127.json) |
| Absolute positioning in vertical writing | 152 image pairs | 112 (73.68%) | 112 (73.68%) | [127](trend-static-pos-R127.json) |
| Subgrid | 39 image pairs | 21 (53.85%) | 37 (94.87%) | [125](trend-subgrid-R125.json) |
| Bidirectional text edges | 24 image pairs | 21 (87.50%) | 20 (83.33%) | [126](trend-bidi-edges-R126.json) |
| Subgrid | 255 assertions | 183 (71.76%) | 254 (99.61%) | [125](trend-subgrid-R125.json) |
| Flex and grid in columns | 297 image pairs | 59 (19.87%) | 297 (100%) | [125](trend-html-column-tiles-R125.json) |
| CSS resource selection from HTML attributes | 96 assertions | 90 (93.75%) | 72 (75.00%) | [124](trend-attr-sec-R124.json) |
| Multicolumn boundaries | 70 image pairs | 28 (40.00%) | 70 (100%) | [124](trend-html-column-edges-R124.json) |
| Bidirectional plaintext | 20 image pairs | 20 (100%) | 13 (65.00%) | [123](trend-plaintext-R123.json) |
| Table row groups | 29 image pairs | 21 (72.41%) | 29 (100%) | [123](trend-table-group-R123.json) |
| SVG screen coordinates | 153 assertions | 145 (94.77%) | 152 (99.35%) | [123](trend-svg-box-R123.json) |
| Sibling count and position | 151 assertions | 121 (80.13%) | 147 (97.35%) | [123](trend-tree-R123.json) |
| CSS intrinsic size calculation and interpolation | 4,240 assertions | 1,200 (28.30%) | 4,222 (99.58%) | [122](trend-intrinsic-R122.json) |
| CSS2 line layout | 180 image pairs | 160 (88.89%) | 168 (93.33%) | [120](trend-linebox-R120.json) |
| MathML fractions | 21 image pairs | 15 (71.43%) | 18 (85.71%) | [120](trend-html-math-fraction-R120.json) |
| MathML fractions | 49 assertions | 49 (100%) | 49 (100%) | [120](trend-html-math-fraction-R120.json) |
| System fonts and font shorthand | 1,388 assertions | 1,377 (99.21%) | 1,300 (93.66%) | [120](trend-sysfont-R120.json) |
| SVG character positions | 355 assertions | 233 (65.63%) | 290 (81.69%) | [120](trend-svg-text-R120.json) |
| SVG pointer events | 214 assertions | 206 (96.26%) | 214 (100%) | [120](trend-svg-hit-core-R120.json) |
| SVG pointer event combinations | 8,910 assertions | 8,910 (100%) | 8,910 (100%) | [119](trend-svg-hit-stress-R119.json) |
| List and counter declarations | 366 assertions | 365 (99.73%) | 327 (89.34%) | [119](trend-list-styles-R119.json) |
| Web Animations queries | 174 assertions | 156 (89.66%) | 159 (91.38%) | [119](trend-waapi-R119.json) |
| Additional CSS2, multicolumn, and vertical writing tests | 9,017 image pairs | 5,934 (65.81%) | 8,339 (92.48%) | [C11](trend-xhtml-C11.json) |
| Retesting areas with earlier failures | 54,618 assertions | 38,946 (71.31%) | 52,451 (96.03%) | [116](trend-revisit-R116.json) |
| HTML list attributes | 38 assertions | 38 (100%) | 38 (100%) | [118](trend-list-idl-script-R118.json) |
| HTML list rendering | 28 image pairs | 28 (100%) | 27 (96.43%) | [118](trend-list-idl-ref-R118.json) |
| MathML space sizing | 1,118 assertions | 912 (81.57%) | 1,118 (100%) | [117](trend-html-math-space-R117.json) |
| Wrapping and long words | 61 image pairs | 58 (95.08%) | 52 (85.25%) | [116](trend-wrap-vis-R116.json) |
| Line break coordinates | 33 assertions | 19 (57.58%) | 33 (100%) | [116](trend-wrap-core-R116.json) |
| MathML operator spacing | 226 assertions | 212 (93.81%) | 218 (96.46%) | [116](trend-html-math-operator-R116.json) |
| Extended Windows suite | 9,007 image pairs | 4,296 (47.70%) | 6,096 (67.68%) | [C10](trend-win-visual-C10.json) |
| Full selected list and counter suite | 524 image pairs | 359 (68.51%) | 299 (57.06%) | [113](trend-list-all-R113.json) |
| Image maps | 264 assertions | 254 (96.21%) | 256 (96.97%) | [114](trend-maps-R114.json) |
| MathML display types | 321 assertions | 243 (75.70%) | 260 (81.00%) | [114](trend-html-math-display-R114.json) |
| CSS gap decorations | 504 image pairs | 193 (38.29%) | 292 (57.94%) | [113](trend-gap-R113.json) |
| Caret positions | 45 assertions | 39 (86.67%) | 39 (86.67%) | [113](trend-caret-R113.json) |
| Regional list styles | 88 image pairs | 86 (97.73%) | 68 (77.27%) | [112](trend-list-region-R112.json) |
| Horizontal and vertical writing modes | 351 image pairs | 212 (60.40%) | 291 (82.91%) | [111](trend-writing-R111.json) |
| Horizontal and vertical writing modes | 928 assertions | 606 (65.30%) | 878 (94.61%) | [111](trend-writing-R111.json) |
| CSS counters and basic lists | 76 image pairs | 65 (85.53%) | 51 (67.11%) | [111](trend-list-core-R111.json) |
| SVG masks, clipping, and filters | 140 assertions | 120 (85.71%) | 139 (99.29%) | [111](trend-html-svg-units-R111.json) |
| SVG colors and patterns | 133 assertions | 113 (84.96%) | 133 (100%) | [111](trend-html-svg-paint-R111.json) |
| XHTML multicolumn layout | 287 image pairs | 151 (52.61%) | 274 (95.47%) | [111](trend-xcols-R111.json) |
| Writing modes for CSS anchors | 1,296 assertions | 1,296 (100%) | 1,296 (100%) | [110](trend-anchor-modes-R110.json) |
| Multicolumn layout | 1,619 assertions | 1,517 (93.70%) | 1,607 (99.26%) | [110](trend-multi-R110.json) |
| Multicolumn layout | 115 image pairs | 58 (50.43%) | 107 (93.04%) | [110](trend-multi-R110.json) |
| Windows base suite | 81,033 assertions | 67,041 (82.73%) | 76,850 (94.84%) | [C10](trend-win-cases-C10.json) |
| Windows base suite | 1,800 image pairs | 1,159 (64.39%) | 1,460 (81.11%) | [C10](trend-win-cases-C10.json) |
| Windows extended suite and Typed OM | 97,950 assertions | 78,236 (79.87%) | 91,597 (93.51%) | [C10](trend-win-script-C10.json) |
| CSS gap decorations | 4,138 assertions | 4,134 (99.90%) | 4,138 (100%) | [109](trend-gap-R109.json) |
| MathML formulas | 946 assertions | 876 (92.60%) | 937 (99.05%) | [108](trend-html-math-plus-R108.json) |
| Same-document navigation and history | 53 assertions | 53 (100%) | 53 (100%) | [107b](trend-history-R107b.json) |

The common sample counts checks collected under the same name across runs and screens captured successfully in both browsers. Separate results below exclude pages with missing resources or execution errors. Samples may overlap across areas.

## Full suites

This comparison includes only pages whose resource requests and tests completed normally in every environment. Script matching uses page URL, test name, and occurrence order for duplicate names. A visual match requires identical RGB values for the test and reference within each browser.

| Test | Denominator | RUB 87 | RUB 94 | Chromium 156 | Chrome 159 |
|---|---:|---:|---:|---:|---:|
| Base scripts | 79,914 | — | 66,551 (83.28%) | 75,139 (94.02%) | 75,839 (94.90%) |
| Base visuals | 1,795 | — | 1,162 (64.74%) | 1,516 (84.46%) | 1,526 (85.01%) |
| Extended scripts | 84,307 | 59,525 (70.61%) | 60,194 (71.40%) | 78,277 (92.85%) | 78,665 (93.31%) |

The comparison includes 6,284 of 6,596 base pages and 3,934 of 4,891 extended script pages. Tests registered in only some browsers do not enter the common denominator. The JSON below also includes partial results from pages with errors and per-browser missing counts.

[Raw base results](trend-base-first.json) · [Raw extended script results](trend-extra-first.json)

## Focused before-and-after tests

| CSS motion paths | RUB 98 | RUB 99 | RUB 101 | Chrome 159 |
|---|---:|---:|---:|---:|
| 4,877 assertions | 4,840 (99.24%) | 4,842 (99.28%) | 4,858 (99.61%) | 4,853 (99.51%) |
| 4,367 common assertions on 44 error-free pages | 4,330 (99.15%) | 4,332 (99.20%) | 4,348 (99.56%) | 4,343 (99.45%) |
| 57 image pairs | 0 | 40 | 40 | 49 |

Common assertions cover all 45 pages. One page had an execution error in build 99, so the table also shows error-free runs. Of 64 reference pairs, 7 had a blank capture on at least one side and were excluded. Differences remain in SVG shape references and boundary pixels during rotation.

[Raw motion path results](trend-motion-R101.json)

## Method

We followed `tests/compat/wpt/README.md` and used `trend.py` in this repository. Each JSON records executable SHA-256 hashes and suite hashes. Focused tests overlap the full suite, so keep their totals separate.

## CSS masking and clipping

| Comparable tests across 267 pages | RUB 100 | RUB 101 | Chrome 159 |
|---|---:|---:|---:|
| 6,112 assertions | 3,092 (50.59%) | 4,186 (68.49%) | 4,312 (70.55%) |
| 199 image pairs | 103 (51.76%) | 111 (55.78%) | 177 (88.94%) |
| Without errors or missing resources · 5,512 assertions | 2,540 (46.08%) | 3,634 (65.93%) | 3,712 (67.34%) |
| Without errors or missing resources · 198 image pairs | 102 (51.52%) | 110 (55.56%) | 176 (88.89%) |

16 pairs started matching and 8 stopped matching. In 6 regressions, CSS paths started rendering while the SVG references still lacked clipping. The other 2 involved path coordinates under CSS zoom.

[Raw mask results](trend-mask-R101.json)

## CSS Fonts comparison for font-size-adjust

| 17 pages | RUB 100 | RUB 102 | Chrome 159 |
|---|---:|---:|---:|
| 1,050 assertions | 58 (5.52%) | 1,050 (100%) | 1,050 (100%) |
| 11 image pairs | 1 (9.09%) | 10 (90.91%) | 10 (90.91%) |

No execution errors or missing resources occurred. Different images failed in each browser. RUB differed on `font-size-adjust-metrics-override.html` and Chrome on `font-size-adjust-014.html`. Both passed 370 independent local layout and rendering checks.

[Raw font adjustment results](trend-size-R102.json)

## Size and line spacing of web fonts sharing a file

| 27 pages | RUB 102 | RUB 103 | Chrome 159 |
|---|---:|---:|---:|
| 1,077 assertions | 1,077 (100%) | 1,077 (100%) | 1,074 (99.72%) |
| 19 image pairs | 12 (63.16%) | 15 (78.95%) | 16 (84.21%) |

This includes the previous 17 pages. All tests ran without execution errors or missing resources. Another 3 pairs matched. Of the 4 remaining differences, 3 involve subpixel edge colors and 1 involves a font larger than its line height. Both browsers passed 383 independent layout checks, including 4 shared-file font cases and 6 CSS path zoom cases.

[Raw font metrics](trend-metrics-R103.json)

## Retesting scroll anchoring and masking

| 57 pages | RUB 102 | RUB 103 | Chrome 159 |
|---|---:|---:|---:|
| 66 scroll anchoring checks | 17 (25.76%) | 52 (78.79%) | 65 (98.48%) |
| 64 checks excluding execution errors | 17 (26.56%) | 51 (79.69%) | 63 (98.44%) |

36 checks started passing and 1 regressed. Anchoring was insufficiently suppressed when a hidden table header reappeared with absolute positioning.

| 267 pages | RUB 101 | RUB 103 | Chrome 159 |
|---|---:|---:|---:|
| Masking · 6,112 assertions | 4,186 (68.49%) | 4,187 (68.50%) | 4,312 (70.55%) |
| 199 image pairs | 111 (55.78%) | 110 (55.28%) | 177 (88.94%) |

Two CSS zoom pairs started matching and 3 regressed. One regression used the wrong percentage basis for rounded inset() corners.

[Scroll anchoring](trend-scroll-anchor-R103.json) · [Masking](trend-mask-R103.json)

## Retesting font rendering and path coordinates

| 27 pages | RUB 102 | RUB 103 | RUB 104 | Chrome 159 |
|---|---:|---:|---:|---:|
| 1,077 assertions | 1,077 (100%) | 1,077 (100%) | 1,077 (100%) | 1,074 (99.72%) |
| 19 image pairs | 12 (63.16%) | 15 (78.95%) | 18 (94.74%) | 16 (84.21%) |

Reducing RGB fringing on Linux glyph edges restored 3 pairs. Both build 104 and Chrome missed `metrics-override-small-lineheight.html`. In independent tests, RUB passed 409 of 409 and Chrome passed 403. The 6 differences cover initial positioning and coordinate updates for SVG path references. Local and WPT totals stay separate.

[Raw web font results](trend-metrics-R104.json)

## Elements moving along paths

| 109 pages | RUB 101 | RUB 104 | Chrome 159 |
|---|---:|---:|---:|
| 4,877 assertions | 4,858 (99.61%) | 4,870 (99.86%) | 4,853 (99.51%) |
| 57 image pairs | 40 (70.18%) | 49 (85.96%) | 49 (85.96%) |

All 9 SVG URL cases among 57 comparable pairs started matching. Of 64 pairs, 7 lacked a verdict because at least one browser returned a blank capture. Another 36 script assertions had no counterpart. Only RUB matched `offset-path-url-008` through `010`.

[Raw motion results](trend-motion-R104.json)

## CSS masking and SVG paths

| 267 pages | RUB 103 | RUB 104 | Chrome 159 |
|---|---:|---:|---:|
| 6,112 assertions | 4,187 (68.50%) | 4,189 (68.54%) | 4,312 (70.55%) |
| 199 image pairs | 110 (55.28%) | 131 (65.83%) | 177 (88.94%) |

Another 23 pairs matched and 2 mask image positioning pairs regressed. The rounded corner percentage case recovered. Differences remain in paths, mask images, and effects applied to SVG shapes.

[Raw mask results](trend-mask-R104.json)

## Baseline before implementing CSS Gap Decorations

| 585 pages | RUB 104 | Chrome 159 |
|---|---:|---:|
| 4,138 assertions | 355 (8.58%) | 4,138 (100%) |
| 505 image pairs | 21 (4.16%) | 292 (57.82%) |

Of 510 visual pairs, 5 were excluded from the common comparison. Coverage spans standard grid, flexbox, multicolumn layout, and experimental Grid Lanes. This overlaps the earlier narrow WPT sample, so avoid adding the scores.

[Raw gap decoration results](trend-gap-R104.json)

## Scroll anchoring regression check

Across the same 57 pages, RUB 102 passed 17/66 (25.76%), RUB 103 passed 52/66 (78.79%), RUB 104 passed 57/66 (86.36%), and Chrome 159 passed 65/66 (98.48%). Build 104 fixed the table header regression introduced in build 103. On the 55 error-free pages, results were 17/64, 51/64, 56/64, and 63/64 respectively.

[Raw scroll results](trend-scroll-anchor-R104.json)

### Element offsets and dimensions

On the same 17 pages, RUB 102 passed 102/132 (77.27%). RUB 104 and Chrome 159 each passed 129/132 (97.73%). An initial separate run covering 18 pages had 1 timeout and is excluded.

[Raw positioning results](trend-offset-R104.json)

### Scroll anchoring retest · build 105

Across 57 pages and 66 common checks, RUB 102 passed 17, RUB 103 passed 52, RUB 104 passed 57, RUB 105 passed 64 (96.97%), and Chrome 159 passed 65 (98.48%). Excluding all request and execution errors left 55 pages where RUB 105 and Chrome each passed 63/64.

[Paired results](trend-scroll-anchor-R105.json)

### Processing instructions and font loading · build 105

Across 22 pages and 1,083 processing instruction (PI) and font checks, RUB 104 passed 837 (77.29%), RUB 105 passed 1,062 (98.06%), and Chrome for Testing 159 passed 759 (70.08%). The preliminary Chrome figure of 791 came from a separate Chromium 156 installation and has been corrected. Excluding 2 pages requesting missing fonts gives 835/1,081, 1,060/1,081, and 757/1,081 respectively. All 21 remaining failures required preserving unpaired UTF-16 code units.

[Paired results](trend-html-104-R105.json)

### CSS gap decorations · build 105

Across 585 pages with 4,138 common assertions, RUB 104 passed 355 (8.58%), RUB 105 passed 2,895 (69.96%), and Chrome 159 passed 4,138 (100%). Of 505 valid visual pairs in all three environments, 21 (4.16%), 100 (19.80%), and 292 (57.82%) matched respectively. One page timed out in 105 after its behavioral checks finished. Excluding that page leaves 3,466 common assertions with 355, 2,223, and 3,466 passes.

[Paired results](trend-gap-R105.json)

### MathML and tab navigation · build 106

On 20 pages, RUB 104 passed 618/946 (65.33%), RUB 106 passed 752/946 (79.49%), and Chrome 159 passed 937/946 (99.05%). All 946 assertions paired without missing resources or execution errors.

[Paired results](trend-html-math-plus-R106.json)

### CSS gap decoration lists and interpolation · build 106

Across 585 pages and 4,138 behavioral checks, RUB 104 passed 355, RUB 105 passed 2,895, RUB 106 passed 4,134 (99.90%), and Chrome 159 passed 4,138 (100%). Excluding pages with execution errors left 3,466 common assertions. RUB 106 passed 3,462 (99.88%) and Chrome passed 3,466. Of 505 common visual pairs, RUB 104 matched 21, RUB 105 matched 100, RUB 106 matched 118 (23.37%), and Chrome matched 292 (57.82%). Visual matching and property behavior are separate metrics.

[Paired results](trend-gap-R106.json)

### Multicolumn baseline · build 106

Across 96 script pages and 1,619 assertions, RUB 106 passed 1,217 (75.17%) and Chrome 159 passed 1,607 (99.26%). Of 115 visual pairs, 49 (42.61%) and 107 (93.04%) matched respectively. All 211 pages paired without errors or omissions. Of 402 RUB failures, 222 came from columns-interpolation.html alone.

[Paired results](trend-multi-R106.json)

### Column heights and wrapping · build 107

From build 106 to 107, passes rose from 1,217/1,619 (75.17%) to 1,512/1,619 (93.39%). Chrome 159 passed 1,607/1,619 (99.26%). Both RUB builds matched 49/115 images (42.61%) and Chrome 159 matched 107/115 (93.04%). All 211 pages ran in common. Just 8 pages measuring geometry of text or boxes spanning columns accounted for 58 remaining failures.

[Paired results](trend-multi-R107.json)

### Basic XPath regression checks · build 107

On 2 pages, all 1,445 common assertions passed in RUB 105, 107, and Chrome 159. This baseline excludes large tree performance, language lookup, and document order, which have separate tests.

[Paired results](trend-html-xpath-R107.json)

### CSS gap decoration retest including column rules · build 107

On the same 585 pages and 4,138 assertions, builds 106 and 107 each passed 4,134 (99.90%). Chrome 159 passed 4,138. Excluding all execution errors leaves 2,794 checks with 2,790 (99.86%), 2,790, and 2,794 passes. Of 505 common pairs, RUB 106 matched 118 (23.37%), RUB 107 matched 134 (26.53%), and Chrome 159 matched 292 (57.82%).

[Paired results](trend-gap-R107.json)

### Named DOM element lookup · build 107b

Across 17 pages and 82 checks, RUB 107 passed 74 (90.24%). Build 107b and Chrome 159 each passed 82 (100%). Tests covered namespace-specific element access and duplicate IDs and names.

[Paired results](trend-html-window-named-R107b.json)

### Same-document navigation and history · build 107b

Across 43 pages and 53 shared assertions, RUB 105 passed 30 (56.60%). Build 107b and Chrome 159 each passed 53 (100%). Excluding one page with an execution error in build 105 gives 30/52, 52/52, and 52/52. Native clicks and incognito windows have separate local tests.

[Paired results](trend-history-R107b.json)

### Math fonts and sizes · MathML

On 20 official WPT pages all three runs shared 946 assertions. RUB development build 106 passed 752 (79.49%), RUB 108 passed 876 (92.60%), and Chrome 159 passed 937 (99.05%). No execution errors occurred. Math display and writing modes need more work.

[Paired results](trend-html-math-plus-R108.json)

### XHTML multicolumn layout · CSS Multi-column

All 287 official visual pairs ran without execution or resource errors. RUB 107b matched 125 (43.55%), RUB 108 matched 148 (51.57%), and Chrome 159 matched 274 (95.47%). We recorded 25 gains and 2 regressions.

[Paired results](trend-xcols-R108.json)

### SVG gradients and patterns · DOM

All 4 WPT pages ran normally. Of 133 common assertions, RUB 107b passed 59 (44.36%), RUB 109 passed 89 (66.92%), and Chrome 159 passed 133 (100%). These scores are separate from overall SVG visual accuracy.

[Paired results](trend-html-svg-paint-R109.json)

### Grid edges and intersections · CSS Gap Decorations

From RUB 107 to 109, matches across 585 pages and 505 comparable pairs rose from 134 (26.53%) to 156 (30.89%). Chrome 159 matched 292 (57.82%). RUB passed 4,134/4,138 common assertions versus Chrome’s 4,138/4,138. Removing execution and request errors leaves 2,790/2,794 and 2,794/2,794.

[Paired results](trend-gap-R109.json)

### Multicolumn layout · HTML and CSS

All 211 WPT pages ran without errors. RUB 106, 107, and 109 passed 1,217 → 1,512 → 1,513/1,619 assertions (93.45%) and matched 49 → 49 → 58/115 images (50.43%). Chrome 159 scored 1,607/1,619 (99.26%) and 107/115 (93.04%).

[Paired results](trend-multi-R109.json)

### Text ranges and wrapping · CSSOM View

Across 35 WPT pages and 94 common assertions, RUB 107 passed 69 (73.40%), RUB 110 passed 84 (89.36%), and Chrome 159 passed 87 (92.55%). No errors or omissions occurred.

[Paired results](trend-range-R110.json)

### Hit testing · CSSOM View

Across 31 WPT pages and 98 common assertions, RUB 108 passed 79 (80.61%), RUB 110 passed 83 (84.69%), and Chrome 159 passed 98 (100%). No errors or omissions occurred.

[Paired results](trend-hits-R110.json)

### CSS anchor coordinates across vertical and horizontal writing modes · 110

One WPT page generated 1,296 assertions. Build 108 passed 720 (55.56%), RUB 110 passed 1,296 (100%), and Chrome 159 passed 1,296 (100%). The page reached the default 14-second limit during compilation, so all three runs used 56 seconds and remain separate from the default sample.

[Paired results](trend-anchor-modes-R110.json)

### Separate Windows run · C10 script suite

Windows x64 prerelease C10 and Chrome 159 ran on the same OS. Across 5,246 pages and 97,950 shared assertions, RUB passed 78,236 (79.87%) and Chrome passed 91,597 (93.51%). The denominator excludes 1,528 unpaired assertions. The 4,291 pages without resource or execution errors had 96,251 assertions with 76,790 (79.78%) and 89,980 (93.48%) passes. This subset is separate from Linux development builds.

[Paired results](trend-win-script-C10.json)

### CSS gap decorations · side-by-side visual comparisons · 110

Of 505 shared pairs, RUB improved from 156 matches (30.89%) in 109 to 181 (35.84%) in 110, a gain of 25. Chrome 159 matched 292 (57.82%). One page timed out in 110, dropping 672 assertions and preventing direct comparison with the previous script score.

[Paired results](trend-gap-R110.json)

### Caret and character positions · 111

On the same 11 pages and 45 assertions, RUB 109 passed 2 (4.44%), RUB 111 passed 36 (80.00%), and Chrome 159 passed 39 (86.67%). All tests ran without execution errors or missing assets. We isolated remaining cases including SVG and multiline text editors.

[Paired results](trend-caret-R111.json)

### SVG mask, clip path, and filter unit attributes · 111

Across 11 pages and 140 common assertions, RUB went from 86 passes (61.43%) in 109 to 120 (85.71%) in 111. Chrome 159 passed 139 (99.29%).

[Paired results](trend-html-svg-units-R111.json)

### SVG paint attributes · 111

Across 4 pages and 133 shared checks, RUB improved from 89 passes (66.92%) in 109 to 113 (84.96%) in 111. Chrome 159 passed 133 (100%). Overlap with the SVG unit tests above prevents combining totals.

[Paired results](trend-html-svg-paint-R111.json)

### CSS multicolumn layout · 110

Across 211 pages and 1,619 common assertions, RUB rose from 1,513 passes in 109 to 1,517 (93.70%) in 110. Chrome 159 passed 1,607 (99.26%). Visual matches were unchanged at 58 (50.43%) for RUB and 107 (93.04%) for Chrome out of 115 pairs.

[Paired results](trend-multi-R110.json)

### XHTML multicolumn layout · 111

All 287 pairs were captured without errors or missing resources. RUB improved from 125 matches in build 107b to 148 in build 108 and 151 (52.61%) in build 111. Chrome 159 matched 274 (95.47%).

[Paired results](trend-xcols-R111.json)

### Separate Windows run · C10 base suite

Windows x64 prerelease C10 and Chrome 159 ran the same 6,596 pages. Of 81,033 common assertions, RUB passed 67,041 (82.73%) and Chrome 76,850 (94.84%). Of 1,800 pairs captured by both, 1,159 (64.39%) and 1,460 (81.11%) matched respectively. Restricting the sample to 6,286 pages without execution or request errors left 79,917 assertions. RUB passed 66,549 (83.27%) and Chrome 75,836 (94.89%). Of 1,796 pairs, RUB matched 1,155 (64.31%) and Chrome 1,457 (81.12%).

[Paired results](trend-win-cases-C10.json)

### CSS counters and basic lists · 111

Of 76 selected pairs, RUB improved from 9 matches (11.84%) in 107 to 65 (85.53%) in 111. Chrome 159 matched 51 (67.11%). We checked input hashes, paths, references, and timeouts for the subset selected in 111 against the other two runs. These rates measure image agreement. Some references also use unsupported custom counters, limiting conclusions about standards support or browser rankings.

[Paired results](trend-list-core-R111.json)

### Full writing modes suite · 111

Across 485 pages and 351 comparable pairs, RUB 109 matched 193, RUB 110 matched 199, RUB 111 matched 212 (60.40%), and Chrome 159 matched 291 (82.91%). On 477 pages without request or execution errors, RUB matched 210/348 images and Chrome 289/348. They passed 606 and 878 of 928 common assertions respectively. The totals exclude 1,296 timed-out anchor assertions.

[Paired results](trend-writing-R111.json)

### Regional list styles · 112

Of 88 pairs with verified inputs, references, and timeouts, RUB 107 matched 0, RUB 112 matched 86 (97.73%), and Chrome 159 matched 68 (77.27%). Both matched 67. Coverage is limited to specific styles such as East Asian numbering. We track remaining differences for nonpositive Ethiopic counters and nested Hebrew counters separately.

[Paired results](trend-list-region-R112.json)

### MathML space sizing · 113

Across 21 math space pages with 1,118 common checks, RUB rose from 54 passes (4.83%) in 112 to 831 (74.33%) in 113. Chrome 159 passed all. Visual matches rose from 1 to 2, tying Chrome. Of the changes, 821 checks started passing and 44 regressed due to missing square root and radical layout. The separate MathML suite held at 876/946.

[Paired results](trend-html-math-space-R113.json)

### Image map hit regions · 113

Across 9 pages and 264 shared checks, RUB 110 passed 154 (58.33%), RUB 113 passed 249 (94.32%), and Chrome 159 passed 256 (96.97%). The first run of build 113 missed 168 assertions when hash-name-reference timed out. We reran all 9 pages with identical settings before comparing the complete results.

[Paired results](trend-maps-R113retry.json)

### Caret positions on adjacent lines · 113

Improved nearest character boundary detection on horizontal and vertical lines. On the same 11 pages and 45 checks, RUB 109 passed 2, RUB 111 passed 36, and both RUB 113 and Chrome 159 passed 39 (86.67%).

[Paired results](trend-caret-R113.json)

### Separate Linux run · C11 extended visual suite

Of 9,150 pairs, both browsers captured 9,002. RUB matched 4,333 (48.13%) and Chrome 159 matched 6,601 (73.33%). Across 8,942 pairs without request or execution errors, they matched 4,287 (47.94%) and 6,549 (73.24%). C11 recorded 2 interruptions during Xvfb initialization, 5 unstable screens, and 137 blank screens. Each list retains its single-pass results.

[Paired results](trend-extra-ref-C11.json)

### CSS gap decorations · 113

Using the 504 pairs captured by every build, RUB 110 matched 181 (35.91%), RUB 113 matched 193 (38.29%), and Chrome 159 matched 292 (57.94%). In grid-gap-decorations-069 through 082, covering intersections and isolated endpoints, matches rose from 2 to 14 versus Chrome’s 13. One unstable pair changed the previous denominator of 505. Script counts exclude 672 assertions from one timed-out page.

[Paired results](trend-gap-R113.json)

### Extended Windows suite · C10

Windows Server ran the same 9,150 pairs. Of 9,007 captured by both browsers, RUB candidate 10 matched 4,296 (47.70%) and Chrome matched 6,096 (67.68%). Excluding request and execution errors leaves 8,947 pairs with 4,250 (47.50%) and 6,044 (67.55%) matches.

[Paired results](trend-win-visual-C10.json)

### Full selected list and counter suite · 113

Of 525 pairs, 524 had shared captures. RUB rose from 79 matches (15.08%) in 107 to 359 (68.51%) in 113. Chrome matched 299 (57.06%). Separate subsets with overlapping cases were excluded from the sum.

[Paired results](trend-list-all-R113.json)

### Image maps · 114

Fixed inclusion of polygon boundaries. Across 9 pages and 264 checks, RUB 110 passed 154 (58.33%) and RUB 114 passed 254 (96.21%). Chrome passed 256 (96.97%).

[Paired results](trend-maps-R114.json)

### MathML display types · 114

Math rows now lay out horizontally and display types are normalized. Of 321 cases, RUB 113 matched 229 (71.34%), RUB 114 matched 243 (75.70%), and Chrome matched 260 (81.00%). Build 114 and Chrome also passed 1 separate visual pair.

[Paired results](trend-html-math-display-R114.json)

### Web Animations queries · 115

Script-created effects can now be queried by element, subtree, document, and shadow root. Across 17 WPT files with 174 common checks, RUB 112 passed 24 (13.79%), RUB 115 passed 65 (37.36%), and Chrome passed 159 (91.38%). Excluding request and execution errors leaves 15 files with 164 checks and 20, 61, and 152 passes respectively. The denominator includes CSS animation and transition queries.

[Paired results](trend-waapi-R115.json)

### MathML operator spacing · 115

Adjusted math operator and adjacent term positions. Across 10 files and 226 checks, RUB 114 passed 5 (2.21%), RUB 115 passed 187 (82.74%), and Chrome passed 218 (96.46%). All previous passes held.

[Paired results](trend-html-math-operator-R115.json)

### Wrapping and long words · 115

Of 61 reference pairs, RUB 114 matched 20 (32.79%), RUB 115 matched 55 (90.16%), and Chrome matched 52 (85.25%). No execution or request errors occurred. RUB now breaks long words at the corrected position when they exceed a line.

[Paired results](trend-wrap-vis-R115.json)

### Line break coordinates · 115

In the original order, 13 files produced 33 checks. Build 114 passed 17 (51.52%), RUB 115 passed 19 (57.58%), and Chrome passed 33 (100%). Reversing the file order in build 115 produced 28 passes. The first page’s line positions depend on Ahem loading time, so we retained the original order.

[Paired results](trend-wrap-core-R115.json)

### Web Animations queries · 116

RUB now copies keyframe effects and evaluates replacement at frame completion. Of 174 common checks, RUB 112 passed 24 (13.79%), RUB 115 passed 65 (37.36%), RUB 116 passed 89 (51.15%), and Chrome passed 159 (91.38%). Of 164 checks without request or execution errors, RUB 116 passed 85 and Chrome passed 152.

[Paired results](trend-waapi-R116.json)

### Wrapping and long words · 116

Improved legacy word-break and inline boundary handling. Of 61 pairs, RUB 114 matched 20, RUB 115 matched 55, RUB 116 matched 58 (95.08%), and Chrome matched 52 (85.25%).

[Paired results](trend-wrap-vis-R116.json)

### Line break coordinates · 116

In the original order, RUB 116 passed 19 of 33 common checks and Chrome passed 33. The first Ahem page remains sensitive to test order.

[Paired results](trend-wrap-core-R116.json)

### MathML operator spacing · 116

Of 226 checks including implicit math rows inside tables, RUB 115 passed 187, RUB 116 passed 212 (93.81%), and Chrome passed 218 (96.46%).

[Paired results](trend-html-math-operator-R116.json)

### MathML space sizing · 116

Of 1,118 shared checks, RUB 114 passed 843, RUB 116 passed 868 (77.64%), and Chrome passed 1,118 (100%). Both additional visual pairs matched.

[Paired results](trend-html-math-space-R116.json)

### HTML list attributes · 116

Across 5 pages and 38 checks, RUB 114 passed 13 (34.21%). Build 116 and Chrome each passed 38 (100%). A separate local test checked renumbering after attribute changes.

[Paired results](trend-list-idl-script-R116.json)

### HTML list rendering · 116

Of the same 28 pairs, 114 and 116 each matched 26 (92.86%) and Chrome matched 27 (96.43%). RUB’s two mismatches involved list ownership. Chrome differed on a separate nesting case.

[Paired results](trend-list-idl-ref-R116.json)

### MathML fractions · 117

From 116 to 117, script passes increased from 1 to 48. Chrome passed all 49. RUB used OpenType MATH metrics for the fraction bar, numerator and denominator spacing, and sizes. Of 21 pairs, visual matches rose from 3 to 14 versus Chrome’s 18.

[Paired results](trend-html-math-fraction-R117.json)

### MathML space sizing · 117

Of 1,118 checks, RUB 116 passed 868 and RUB 117 passed 912. Chrome passed all. Each browser matched the two visual pairs.

[Paired results](trend-html-math-space-R117.json)

### SVG character positions · 118

The same 40 files tested character length, position, and index. Passes improved from 68 in build 115 to 196 in build 118. Chrome passed 290. Differences remain in text along curves and web font readiness.

[Paired results](trend-svg-text-R118.json)

### SVG pointer events · 118

Across 11 files testing pointer targets at rendered shape and text positions, RUB 115 passed 93, RUB 117 passed 162, RUB 118 passed 202, and Chrome passed 214.

[Paired results](trend-svg-hit-core-R118.json)

### List and counter declarations · 118

The 15 files cover list style names and storage and serialization of CSS declarations. Build 113 passed 324, RUB 117 passed 361, RUB 118 passed 362, and Chrome passed 327. This comparison excludes visual matching of lists.

[Paired results](trend-list-styles-R118.json)

### Web Animations queries · 118

Scripts can now query and control CSS animations and transitions. Passes rose from 24 in build 112 and 89 in build 116 to 148 in build 118. Chrome passed 159. Among 164 checks excluding request errors, RUB passed 143 and Chrome passed 152.

[Paired results](trend-waapi-R118.json)

### MathML fractions · 118

After fixing the syntax for fraction bar thickness, both browsers passed all 49 script assertions. RUB matched 14/21 visual pairs and Chrome matched 18/21.

[Paired results](trend-html-math-fraction-R118.json)

### HTML list attributes · 118

Both browsers passed all 38 attribute checks after changes to list owner handling.

[Paired results](trend-list-idl-script-R118.json)

### HTML list rendering · 118

Matches rose from 26 in builds 114 and 116 to 28 in build 118. The first run had 27 matches and 1 unstable reference with no verdict. The table uses a full rerun with identical inputs. Chrome matched 27.

[Paired results](trend-list-idl-ref-R118.json)

### Retesting areas with earlier failures · 116

We selected 1,748 files with at least 2 Chrome-only passes against build 94. Of 54,618 assertions common to all runs, RUB 94 passed 24,318 (44.52%), RUB 116 passed 38,946 (71.31%), and Chrome passed 52,451 (96.03%). The comparison excludes 2,350 unpaired results. Removing files with request or execution errors leaves 52,876 assertions and pass rates of 44.82%, 71.52%, and 96.49%. Comparing only RUB 116 and Chrome changes the denominator to 54,993. This selection targets large differences and cannot estimate overall compatibility.

[Paired results](trend-revisit-R116.json)

### Additional CSS2, multicolumn, and vertical writing tests · C11

Linux release candidate 11 ran 9,019 XHTML and HTML visual pairs. Excluding 2 blank or missing results leaves 9,017 pairs. RUB matched 5,934 and Chrome matched 8,339 against their respective references. Excluding missing resources leaves 9,016 pairs with 5,933 and 8,338 matches. RUB alone matched 168 pairs. Chrome-only matches included 767 CSS2, 714 CSS fragmentation, 473 writing mode, and 213 multicolumn cases.

[Paired results](trend-xhtml-C11.json)

### SVG pointer event combinations · 119

One file combined pointer-events settings for SVG shapes and text. Build 117 passed 4,914 cases. Build 119 and Chrome each passed 8,910. Viewports measured 1,280×706 and 1,280×707. We count this large set of combinations separately to distinguish it from coverage of distinct features.

[Paired results](trend-svg-hit-stress-R119.json)

### List and counter declarations · 119

Generated content now distinguishes alternative text from the text to display. RUB passed 365 checks, up by 3 from build 118. Chrome passed 327. Image markers still need work.

[Paired results](trend-list-styles-R119.json)

### Web Animations queries · 119

The query logic now handles effects with a truncated active duration and effects with a playback rate of 0. Queries also reflect detachment from CSS immediately. Passes rose from 148 in build 118 to 156 in build 119. Chrome passed 159. After excluding request and execution errors, RUB passed 151 of the remaining 164 checks and Chrome passed 152.

[Paired results](trend-waapi-R119.json)

### MathML fractions · 120

A layout fix for positioned children brought the number of matching reference pairs from 14 in build 118 to 15 in build 120. Chrome matched 18 pairs. Both browsers passed all 49 script assertions.

[Paired results](trend-html-math-fraction-R120.json)

### System fonts and font shorthand · 120

Across the same 14 files, 1,388 assertions had matching names in all three runs. RUB went from 885 passes in build 118 to 1,377 in build 120. Chrome passed 1,300. We excluded 247 assertions that could not be paired across all runs. RUB uses the platform UI font and the user's default font size to derive fallback sizes for individual theme settings.

[Paired results](trend-sysfont-R120.json)

### SVG character positions · 120

RUB now loads the web fonts that SVG content uses and calculates the screen positions of text ranges. Across 40 files, builds 118, 119 and 120 passed 196, 200 and 233 checks respectively. Chrome passed 290.

[Paired results](trend-svg-text-R120.json)

### SVG screen coordinates · 120

Across 12 files, builds 118, 119 and 120 passed 109, 114 and 134 checks respectively. Chrome passed 152. We reran the full set after one file timed out in the first run of build 119. Fixes recovered 5 cases involving the positions of shapes inside filters and text ranges.

[Paired results](trend-svg-box-R120.json)

### SVG pointer events · 120

Across 11 files, builds 118 and 119 each passed 202 checks, build 120 passed 206 and Chrome passed 214. The results for build 119 come from a full rerun after a timeout.

[Paired results](trend-svg-hit-core-R120.json)

### CSS2 line layout · 120

We reran the same 180 XHTML cases as the previous candidate using the same batch size. Matches rose from 42 to 160. Chrome 159 matched 168.

[Paired results](trend-linebox-R120.json)

### Grid and writing modes · 120

This is the baseline before the row and column direction fixes. We compared 234 files in total, including 144 script tests and 90 reference tests.

[Paired results](trend-grid-logical-R120.json)

### SVG text · 121

We compared character positions and lengths, selection ranges and text on paths across 40 documents. RUB went from 233 passes to 293. The totals alone do not show whether RUB passed every check that Chrome passed.

[Paired results](trend-svg-text-R121.json)

### Absolute positioning in vertical writing · 121

We reran 152 pairs in batches of 128. The same 40 pairs differed in both browsers. In all 40 pairs, both the test and reference images had 6,400 green pixels and no red pixels. In Chrome, the differences were confined to the bottom 15 pixels. In RUB, the instructions and rectangles still differed in position, so we kept the original mismatch counts.

[Paired results](trend-static-pos-R121.json)

### CSS conditionals · 122

Of 306 checks across 11 documents, RUB build 119 passed 29, build 121 passed 268 and build 122 passed 282. Chrome 159 passed 297. The 24 failures in build 122 involved local substitution inside CSS custom functions.

[Paired results](trend-ifcss-R122.json)

### Sibling count and position · 122

These results track the use of sibling indices and counts in CSS expressions. We are working on stale values after elements are added or removed, particularly in keyframes.

[Paired results](trend-tree-R122.json)

### Multicolumn boundaries · 122

Of the 70 reference tests, RUB passed 11 more cases involving decorated boxes that split across columns. Nested blocks that continue in the next column still need work.

[Paired results](trend-html-column-edges-R122.json)

### SVG text · 122

Fixing partial selection of text along a path added 1 pass over build 121.

[Paired results](trend-svg-text-R122.json)

### Media queries · 122

This is the baseline before expanding media feature support. After excluding 5 documents with execution errors, RUB passed 1,543 of the 1,743 shared checks and Chrome passed 1,685.

[Paired results](trend-media-query-R122.json)

### CSS custom functions · 122

This is the baseline before implementation. After excluding documents with errors or missing requests, 26 documents remained. RUB passed 79 of the 437 checks and Chrome passed 423.

[Paired results](trend-func-R122.json)

### CSS intrinsic size calculation and interpolation · 122

The 35 documents cover calc-size and interpolate-size, with many combinations of animations. We excluded 6 checks whose names did not match across runs.

[Paired results](trend-intrinsic-R122.json)

### CSS resource selection from HTML attributes · 122

These tests check whether attribute values can trigger requests to different URLs. After excluding 1 document with a missing resource, RUB passed 82 of the 95 checks and Chrome passed 71. Attribute values passed through animations still need work.

[Paired results](trend-attr-sec-R122.json)

### Bidirectional plaintext · 123

Applying the base direction separately to each paragraph increased the number of matching reference pairs from 11 to 20. Chrome matched 13. These results apply only to the 20 plaintext pairs in this sample.

[Paired results](trend-plaintext-R123.json)

### Table row groups · 123

Matches rose from 1/29 in the initial C11 run to 21/29. Chrome matched all 29 pairs in the same sample.

[Paired results](trend-table-group-R123.json)

### SVG screen coordinates · 123

Fixes to transforms and screen coordinates in nested scroll areas raised the pass count from 135 to 145. Chrome passed 152 of 153 checks.

[Paired results](trend-svg-box-R123.json)

### Sibling count and position · 123

RUB passed 121/151 checks, five more than in the previous run. Chrome passed 147 in the same documents.

[Paired results](trend-tree-R123.json)

### CSS resource selection from HTML attributes · 123

RUB now handles cases where values derived from attributes enter URLs. Passes rose from 83 to 85 in this sample. Chrome passed 72. These figures do not measure overall security.

[Paired results](trend-attr-sec-R123.json)

### Grid and writing modes · 123

Across the same 234 documents, the number of passing script assertions rose from 610 to 1,204. In visual comparisons, 8 pairs improved and 17 regressed, bringing the match count down from 51 to 42. We found that when the grid and its children use perpendicular writing directions, the layout engine counts text length twice when calculating column width.

[Paired results](trend-grid-logical-R123.json)

### Media queries · 123

The pass count rose from 1,543 to 1,609 across 1,809 assertions, including 5 documents with execution errors in both browsers. On the 1,743 checks in the 33 error-free documents, RUB passed 92.31% and Chrome passed 96.67%.

[Paired results](trend-media-query-R123.json)

### Media queries · 124

The pass count rose from 1,609 to 1,677 across 38 documents. We reran the entire batch with the same time limit after test_media_queries.html timed out in the first run. Excluding 5 documents with execution errors in both browsers, RUB passed 1,677 of 1,743 checks and Chrome passed 1,685.

[Paired results](trend-media-query-R124.json)

### CSS resource selection from HTML attributes · 124

Preserving the attribute-derived flag through animations and transitions raised the pass count from 85/96 to 90/96. Excluding one document with a request error, RUB passed 89/95 and Chrome passed 71/95. Six failures remain, including overlapping keyframes and discrete transitions.

[Paired results](trend-attr-sec-R124.json)

### Multicolumn boundaries · 124

Allowing nested content to flow into the next column raised the number of matching pairs from 20 to 28. All previous matches held.

[Paired results](trend-html-column-edges-R124.json)

### Flex and grid in columns · 124

Matches rose from 20 to 52 pairs. RUB gained 34 matches and lost two pairs involving size containment. Chrome matched 297/297.

[Paired results](trend-html-column-tiles-R124.json)

### Grid and writing modes · 125

Matches rose from 42 to 55 of the 90 pairs. RUB recovered 13 pairs with no new regressions since the preceding build. Of the 51 pairs that matched in build 120 before the change, 6 still differ. RUB passed 1,245/1,641 script assertions.

[Paired results](trend-grid-logical-R125.json)

### Flex and grid in columns · 125

Support for forced column breaks added 7 matches over the previous build, bringing the total to 59/297. All previous matches held. We are tracking the size containment regressions against the build 122 baseline.

[Paired results](trend-html-column-tiles-R125.json)

### Media queries · 125

We added support for media queries when the browser has no explicit preferences for bold text or reduced data usage. RUB passed 1,686 of 1,809 checks and Chrome passed 1,685, including 5 documents with errors in both browsers. On the remaining 1,743 checks, the pass rates were 96.73% and 96.67%, respectively.

[Paired results](trend-media-query-R125.json)

### Media queries · 126

RUB now accounts for sandbox script settings, window state and the order of events in nested windows. Across 38 documents and 1,809 shared assertions, RUB passed 1,724 and Chrome passed 1,685. Excluding 5 documents with execution errors in both browsers, the pass rates were 98.91% and 96.67%, respectively. Of the 19 failures in documents that ran normally, two depend on when a frame is resized.

[Paired results](trend-media-query-R126.json)

### Bidirectional text edges · 126

With the same time limit on the same 24 pairs, RUB matched 21 pairs and Chrome matched 20. Correcting margin and border placement on bidirectional text fragments recovered six cases from bidi-005a through 010a.

[Paired results](trend-bidi-edges-R126.json)

### SVG text · 125

Passes rose from 294 to 306. RUB recovered 14 checks and regressed on two vertical writing cases. Chrome passed 290/355.

[Paired results](trend-svg-text-R125.json)

### Subgrid · 125

Chrome stopped responding twice in a row on two of the 66 documents. We excluded one script test and one image pair from the comparison. RUB passed 183/255 script assertions and matched 21/39 image pairs. Chrome passed 254/255 and matched 37/39. Reducing the batch size from 128 to 8 on the rerun led to the same exclusions.

[Paired results](trend-subgrid-R125.json)

### Media queries · 127

RUB now handles `@custom-media` rules and resizing of nested windows. Of 1,809 shared assertions across 38 documents, RUB passed 1,743 and Chrome passed 1,685. After excluding 5 documents where both browsers encountered execution errors while testing `navigator.preferences`, RUB passed 100% of 1,743 checks and Chrome passed 96.67%.

[Paired results](trend-media-query-R127.json)

### Grid and writing modes · 127

RUB now accounts for padding and positioning constraints in orthogonal writing modes. Across 234 documents, RUB passed 1,246 of 1,641 script assertions and Chrome passed 1,419. Of 90 image pairs, RUB matched 59 and Chrome matched 80. RUB recovered 4 pairs compared with build 125. Of the pairs that matched in build 120, 2 vertical writing baseline cases and 1 orthogonal subgrid case still differ.

[Paired results](trend-grid-logical-R127.json)

### Absolute positioning in vertical writing · 127

RUB and Chrome each matched 112 of the same 152 XHTML image pairs. The counts were identical in builds 121, 126 and 127.

[Paired results](trend-static-pos-R127.json)

### SVG style elements · 128

We checked CSSOM behavior and the timing of style updates across 5 documents. Build 124 passed 2 checks, build 127 passed 11 and build 128 passed 15. Chrome also passed 15/15.

[Paired results](trend-svg-style-wpt-R128.json)

### SVG text · 128

Across 40 documents, RUB improved from 310 to 321 passes. Chrome passed 290/355. RUB also passed all 209 cases in a separate visual regression suite.

[Paired results](trend-svg-text-R128.json)

### Font matching · 128

Filtering unnecessary requests by weight, width and slant left the results unchanged between builds 127 and 128. RUB passed 115/122 script assertions and matched 5/9 image pairs. Chrome passed 113/122 and matched 7/9. In a separate local example with 15 fonts, RUB reduced its HTTP requests from 15 to 9. Chrome requested the same 9 fonts.

[Paired results](trend-html-font-matching-R128.json)

### HTML stylesheet linking · 128

We tested how HTML links to stylesheets and handles updates across 50 documents. RUB passed 207/236 checks and Chrome passed 230/236. Excluding 5 documents with missing resources or execution errors, RUB passed 173/197 and Chrome passed 195/197. RUB gained 13 passes over build 127.

[Paired results](trend-html-style-R128.json)

### CSS custom functions · 129

RUB now supports CSS function definitions, data types, CSSOM editing and conditional function bodies. Across 30 documents, RUB rose from 92 to 425 passes. Chrome passed 443/461. The results for 3 documents with helper script path errors appear in a separate table. After also excluding a document with a missing image request, RUB passed 411/437 and Chrome passed 423/437.

[Paired results](trend-func-R129.json)

### Additional CSS function tests · 129

For three documents that requested `functions/resources/utils.js`, we served `css/css-mixins/resources/utils.js` from the same revision at the requested path. RUB improved from 3 passes to 13. Chrome passed 16/18. Because the path changed, we keep these results separate from the original sample. See `tests/compat/layout/README.md` for instructions to reproduce the run.

[Paired results](trend-func-sup-R129.json)

### CSS conditionals · 129

Across 11 documents, RUB went from 282 passes to 299. Chrome passed 297/306. The function sample also includes `local-if-substitution.html`, so adding the two pass counts would double-count some checks.

[Paired results](trend-ifcss-R129.json)

### HTML stylesheet linking · 129

On the shared assertions across 50 documents, RUB passed 226/236 and Chrome passed 230/236. Both browsers timed out on the same document. After excluding 6 documents with missing requests or execution errors, RUB passed 189/196 and Chrome passed 194/196.

[Paired results](trend-html-style-R129.json)

### Additional CSSOM stylesheet tests · 129

We fixed stylesheet imports, origin access checks and list updates. RUB improved from 120 passes to 143. Chrome passed 146/148. Excluding two documents with missing requests, RUB passed 130/134 and Chrome passed 132/134.

[Paired results](trend-sheet-extra-R129.json)

### CSS custom functions · 130

RUB now handles cycles in local variables and parameters separately. It resolves dependencies involving style queries, units, attr() and shadow trees relative to the calling element. Of the original 30 documents, three had execution errors in both browsers because the path to a shared script was incorrect. The follow-up results appear separately.

[Paired results](trend-func-R130.json)

### Additional CSS function tests · 130

For the three pages with path errors in the original run, we served the script from the same revision at the requested path. We tested parameter scope, relative units and declaration locations. We kept these results separate from the baseline sample.

[Paired results](trend-func-sup-R130.json)

### CSS conditionals · 130

RUB now evaluates registered variables and arguments used in conditions within functions in the correct scope. Some checks overlap with the custom function tests.

[Paired results](trend-ifcss-R130.json)

### CSS custom functions · 131

When a function returns revert-layer or revert-rule, RUB rechecks the precedence and dependencies of earlier declarations and looks for cycles. Within the same shadow tree, RUB now distinguishes part matching for ordinary selectors from matching for :host. We retested three of the original 30 documents with shared script path errors separately below. Across the 26 documents with no request or execution errors, RUB passed 437/437 checks and Chrome passed 423/437.

[Paired results](trend-func-R131.json)

### Additional CSS function tests · 131

We retested the three documents with path errors after copying the same shared script to the requested location. These results are excluded from the baseline totals.

[Paired results](trend-func-sup-R131.json)

### CSS conditionals · 131

We reran the same sample after changing CSS function declaration precedence and shadow tree selector rules. Some checks overlap with the custom function tests.

[Paired results](trend-ifcss-R131.json)

### Font matching · 131

RUB now respects the declared width and weight ranges for variable fonts and compares slant more precisely. Font matching improved from 5 to 8 matching image pairs. Differences remain in one image pair and 7 script assertions.

[Paired results](trend-html-font-matching-R131.json)

### Font matching · Repeated runs of a local optimized build

We built release candidate `5e5f663` with optimizations on Linux and ran the same executable three times, each time with a fresh profile. Out of 122 script assertions, RUB passed 114, 115 and 116 in successive runs. Chrome 159 passed 113 in a single run. Two font slant selection results varied between RUB runs.

RUB matched 8/9 image pairs in every run. Chrome matched 7/9. RUB’s mismatch involved font coverage for a nonbreaking space. No files were missing and the test runner reported no errors.

[Paired results](trend-font-matching-release-local.json)

### v0.5.0-beta.1 release · CSS Typed OM and related tests

We tested the Linux x64 release binary (C20) and Chrome 159 on 355 pages. Of 12,370 script assertions paired by name and occurrence, RUB passed 11,468 (92.71%) and Chrome passed 11,742 (94.92%). Only RUB passed 207 assertions, and only Chrome passed 481. We found large differences in style maps for `marker`, `font-synthesis` and grid properties.

The sample included 12,344 CSS Typed OM assertions, 24 container query assertions and 2 anchor positioning assertions. Excluding pages with missing files or test runner errors left 346 pages. RUB passed 11,394/12,295 (92.67%) and Chrome passed 11,673/12,295 (94.94%).

[Paired results](trend-release-typed.json)
