# Web compatibility in RUB Beta

Beta uses customized versions of Servo, Stylo, Taffy, and WebRender on Windows and Linux. Tests open real pages and check the DOM, styles, input, click targets, and rendered output. The table describes test coverage. Complex sites may look or behave differently across browsers.

## v0.5.0-beta.2 · Korean text

On Windows Server 2022, changing the user locale to Korean reproduced the boxes in the [original beta](https://github.com/cailet0422/RUB/actions/runs/50586901961). The document still contained the expected characters. Of the first 12 screen checks, only the row requesting Malgun Gothic by its Korean family name passed. On Linux, a private font list without Korean families reproduced the problem in all 12 rows.

| Screen test | Beta.1 | Beta.2 |
|---|---:|---:|
| Windows with a Korean user locale | 1 of 12 | 15 of 15 |
| Windows with an English user locale | 12 of 12 | 15 of 15 |
| Linux with no Korean system fonts | 0 of 12 | 15 of 15 |

The updated fixture adds two inline SVG rows and one row of decomposed letters. On Windows with a Korean locale, the English and localized font names produced identical glyphs. Captures of the UTF-8 and EUC-KR pages matched pixel for pixel on both platforms. See the [screen results and font checks](benchmarks/hangul-0.5.0-beta.2.json).

In the [Windows replay](https://github.com/cailet0422/RUB/actions/runs/50593823945), both binaries drew every modern Hangul syllable on a Canvas on the same desktop. In the Korean locale, beta.1 drew the same box for every syllable. Beta.2 produced 11,172 distinct nonempty shapes in each locale. Linux also produced 11,172 with and without installed Korean fonts.

The [Linux text checks](benchmarks/hangul-coverage-linux.json) compared 23 documents and 44 grids of ordinary HTML text. Every tested encoding label produced the same visible output across all 15 rows. All 11,172 fallback glyphs matched a copy of the embedded subset loaded as a web font. The source comparison also verified the outlines, advance widths and left side bearings of 11,740 code points against Noto Sans CJK KR 2.004. See [how to reproduce the checks](#korean-text).

On Linux with the installed Korean fonts hidden, we opened Settings, Bookmarks and About, followed by Korean Wikipedia, MDN’s Korean CSS Grid guide and NAVER. We saw readable tab titles and page text. NAVER still displayed a browser installation prompt. This spot check covered the first screen of each page.

The [Windows](https://github.com/cailet0422/RUB/actions/runs/50587920278) and [Linux](https://github.com/cailet0422/RUB/actions/runs/50587920226) binaries each passed 2,441 checks in 14 regression suites. We repeated the full Linux suite on the exact release executable. The [suite results](benchmarks/rendering-0.5.0-beta.2.json) include binary hashes. These totals cover a fixed regression suite. The [WPT comparison log](https://github.com/cailet0422/RUB/blob/rust-webview/docs/benchmarks/standards/README.md) lists broader compatibility gaps.

## v0.5.0-beta.1 release binaries

The [Windows](https://github.com/cailet0422/RUB/actions/runs/50580597501) and [Linux](https://github.com/cailet0422/RUB/actions/runs/50580597485) binaries each passed 2,441 checks in 14 RUB regression suites. A separate Linux run reproduced every count. The [results](benchmarks/rendering-0.5.0-beta.1.json) list the SHA-256 digests and individual suites. See the [WPT comparisons](https://github.com/cailet0422/RUB/blob/rust-webview/docs/benchmarks/standards/README.md) for a broader sample and known failures.

Across 30,009 selected WPT pages, the released Windows build passed 88.38% of the script assertions shared with Chrome 159 (94.13%) and matched 62.40% of the paired reference images (Chrome 75.30%). On Linux, the corresponding figures were 88.41% and 69.05% for RUB, and 94.16% and 83.10% for Chrome. The [breakdown](benchmarks/standards/README.md#v050-beta1-release-comparison) includes missing results and a separate comparison without execution errors or missing resources.

In a fresh Linux profile we also inspected the first screen of the Rust homepage, the Korean Wikipedia article on HTML, MDN’s Korean CSS Grid guide, W3C’s CSS 2.1 specification, NAVER, GitHub Releases and example.com. All displayed content. NAVER showed a browser update prompt over part of the page. Sign-in, checkout and other interactions were outside this check.

## Coverage by area

| Area | What we tested | Known limitations |
| --- | --- | --- |
| [Responsive layout](../tests/compat/render/README.md) | Nested containers and size units, scroll states, anchors and position fallbacks, multicolumn layout, automatic direction detection, and offscreen content | Recalculation is bounded when size and position depend on each other. Nested column breaks, complex anchor dependencies, and interactions between selection and layout can differ. |
| [Grids and shapes](../tests/compat/layout/README.md) | Subgrid, zoom, vertical writing, logical directions, and text wrapping around curves and shapes | Automatic sizing in orthogonal writing modes mainly covers normal-flow blocks. Complex shaping, wrapping based on image alpha, and some intersecting paths have limited support. |
| [Scrolling](../tests/compat/scroll/README.md) | Wheel, keyboard, scripts, scroll margins, snap positions, and realignment after layout changes | Differences remain in newer scroll snap events, smooth scrolling, and targets spanning multiple columns. |
| [CSS functions and conditional styles](../tests/compat/layout/functions.html) | `@function` declarations and calls, parameter types and defaults, local variables, `attr()`, `if()`, declaration changes, and shadow trees | Call depth and substitution size are bounded. Size animations using `calc-size()` and `interpolate-size` are unsupported. |
| [Stylesheets](../tests/compat/scroll/README.md) | HTML and SVG styles, imported rules and media conditions, and sharing sheets across documents and shadow trees | Dynamic `part` changes and computed values on hidden elements can lag behind updates. |
| Style APIs | CSS Typed OM unit conversions, expressions, variables, 2D and 3D transforms and matrices, and computed and declared values | Some properties return a basic CSSStyleValue. Property coverage and CSS color API support are incomplete. |
| [Legacy documents](../tests/compat/legacy/README.md) and [DOM](../tests/compat/legacy_dom/README.md) | Tables, frames, legacy Korean encodings, obsolete body colors, `document.all`, named access to elements and forms, and dynamic changes | Complex MathML layout, data attributes, and some JavaScript prototype behavior differ. Browser-specific plugins such as ActiveX are unsupported. |
| [Images](../tests/compat/images/README.md) | 8-, 10-, and 12-bit AVIF, responsive image selection, SVG coordinates and paths, local symbol references, CSS masks, and shadows | Differences remain in HTML inside SVG, precise text bounds, external style inheritance, and coordinates under some CSS transforms. |
| [Animation](../tests/compat/animations/README.md) | Keyframes, playback and cancellation, starting styles, switching background tabs, and media timing | Limited support for querying CSS animation objects, advanced timelines, and complex compositing effects. |
| [Canvas and memory](../tests/compat/efficiency/README.md) | Small reads and writes, canvas transfers, transformed clipping, empty images, dynamic web fonts, and tab cleanup | Float16 ImageData and some zero-sized SVG inputs are unsupported. Performance and memory usage vary by GPU. |

## Comparison with Chrome

The [standards comparison log](benchmarks/standards/README.md) shows common script results, reference image matches, execution errors, and missing cases by development build. Both browsers use the same WPT revision. Script and visual scores are separate. Individual feature results cannot predict overall web compatibility.

## Test the same executable

From the repository root, specify the Linux binary. Install the test tools in the [Debian 13 dependencies](../packaging/linux/dependencies.sh). The runner executes each test in sequence on an isolated Xvfb display with a temporary profile. It leaves existing profiles and sign-in data untouched.

```bash
python3 -B tests/compat/check.py target/release/rub --out /tmp/rub-core
python3 -B tests/compat/check.py target/release/rub --full --out /tmp/rub-all
```

The first command runs baseline regressions. The second adds shapes, scrolling, images, animations, and media. The [Linux build](../.github/workflows/linux.yml) runs the second command and stores the results in `rub-linux-rendering`. FFmpeg needs an AV1 encoder and AVIF output support. See `summary.json` in the output directory for the binary SHA-256 hash and pass/fail counts by suite. Each legacy DOM script assertion or image comparison pair counts once. Runner interruptions appear separately.

On Windows, the portable build runs with a separate profile in a Windows Job Object. Keyboard and mouse input are allowed only on disposable GitHub Actions Windows-hosted runners. Install Pillow, psutil, and pywin32 for Python 3.12, put FFmpeg on PATH, and run `python -B tests/compat/check.py rub-beta.exe --full --out reports`. Omit X11 and Chromium-specific options. The [Windows build](../.github/workflows/windows.yml) checks the executable’s checksum from the same run and automatically runs these tests. If the captured screen is smaller than the window, the runner temporarily increases display resolution, restores it on exit, and saves results in `rub-windows-rendering`.

### Korean text

To check a device without developer tools, open the [offline Hangul page](device/RUB-Hangul.html) in RUB. The [device guide](device/README.md#check-korean-text) explains what the Canvas scan measures.

On Windows, the display name of an installed font can change with the user locale. The English name **Malgun Gothic** and the Korean family name refer to the same installed face. On both Windows and Linux, RUB first tries the fonts specified by the page and the system. The [embedded fallback](../vendor/servo-fonts/hangul/README.md) supplies Hangul when those fonts have no matching glyph. Hanja and other scripts may require separate fonts.

The [pixel test](../tests/compat/hangul.py) waits for the expected character set and text before inspecting the screen. It checks different CSS families, both Windows names, bold text, an input field, Jamo, Canvas, two SVGs and decomposed text. The Windows workflow repeats it after switching the user locale to Korean on a disposable runner.

On Linux, run the short checks with your installed fonts and the [full comparison](../tests/compat/hangul_coverage.py) without Korean system fonts. The scripts use temporary profiles and isolated displays. The full comparison requires Python 3.11 or later and the test dependencies listed above.

```sh
python3 -B tests/compat/hangul.py target/release/rub --out /tmp/rub-utf8.png
python3 -B tests/compat/hangul.py target/release/rub --encoding EUC-KR --out /tmp/rub-legacy.png
python3 -B tests/compat/hangul_coverage.py target/release/rub --out /tmp/rub-hangul
```

The longer run compares all ten [EUC-KR labels](https://encoding.spec.whatwg.org/#names-and-labels) in HTTP headers and HTML declarations. It includes extended CP949 characters, a conflicting declaration, a UTF-8 byte order mark and a legacy `http-equiv` declaration. It compares the rendered RGB pixels with a UTF-8 reference.

The same run renders U+AC00 through U+D7A3 as ordinary HTML text. Each frame pairs the engine fallback with an adjacent copy that uses the same subset as a web font. The script removes the web font between frames and checks that the built-in face stays outside `document.fonts`. It compares 29-pixel glyphs by cropping the dark pixels to their bounds to allow different baselines. The output folder contains screen captures and `coverage.json`. Use `--baseline` with the beta.1 binary to reproduce the failure in the grid. This skips the encoding checks and expects missing shapes.

### Fonts and writing modes

On Linux, line layout uses fractional glyph widths for scalable fonts. Bitmap and synthetic bold fonts retain the previous calculation. When Arial, Courier New, Times New Roman, or similar fonts are missing, RUB uses metrically similar fonts from `fonts-liberation`. Font selection and antialiasing can still cause pixel differences.

Tests cover automatic sizing of vertical blocks, fixed-size flex containers, origins and alignment of absolutely positioned elements, and spaces on lines with zero font size. Auto-sized grid items mixing writing modes, replaced elements, and form inputs sometimes follow the parent’s writing mode.

## Compare with public standards tests

The [Web Platform Tests guide](../tests/compat/wpt/README.md) lists the pinned revision, files, viewport, and scoring rules. If the browsers register different numbers of tests, compare shared cases and browser-specific registrations separately. Blank screens, timeouts, and execution errors have distinct categories. Fonts and scrollbars can change pixels, so interpret visual and script results separately.

## Reporting a site problem

Include the URL, steps to reproduce, browser version, operating system, acceleration settings, and a screenshot with personal information removed. Run the [device tests](device/README.md) for video and WebGPU. If a critical site fails, choose **Settings → Updates & default browser → Update channel → Stable**. Engines keep separate site storage and sign-in state.
