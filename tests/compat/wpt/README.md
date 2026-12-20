# Comparing rendering with Web Platform Tests

Open the same [Web Platform Tests](https://github.com/web-platform-tests/wpt/tree/985fa51c79f7b1faa7f6140e8b6f7d9fbbc73a0d) pages in RUB and Chromium. This folder contains only lists and runners. Follow the original license and file-specific notices.

* `cases.txt` covers CSS 2 tables and inline layout, writing modes, container queries, grids, scrolling, DOM, encoding, animations, and more. Its 6,596 entries include 4,775 script pages and 1,821 reference pairs.
* `typed.txt` contains 355 CSS Typed OM pages. Two overlap the main list, so report it separately.
* `extra-script.txt` adds 4,891 pages and `extra-ref.txt` adds 9,150 pairs of static tests outside the main and Typed OM lists. They cover tables, grids, flexbox, fonts, shadows, masks, HTML forms, and DOM behavior.
* `xhtml.txt` contains 9,019 pairs with XHTML test or reference files. No test pages overlap the four lists above. Both `.xht` and `.xhtml` are served as `application/xhtml+xml`.
* The first path identifies the test. An optional second path identifies the reference that should render identically in the same browser. Single-column entries run with WPT’s `testharness.js`.

## Reproduction

On Linux, install Python 3.11 or later, Pillow with X11 capture, Xvfb, xauth, xdotool, Korean fonts, and each browser’s runtime. See the [Debian 13 dependencies](../../../packaging/linux/dependencies.sh). Start in the repository root. Reserve ample extra space for a full WPT checkout.

```bash
git init /tmp/rub-wpt
git -C /tmp/rub-wpt fetch --depth=1 https://github.com/web-platform-tests/wpt.git 985fa51c79f7b1faa7f6140e8b6f7d9fbbc73a0d
git -C /tmp/rub-wpt checkout --detach FETCH_HEAD
git -C /tmp/rub-wpt rev-parse HEAD
python3 -B tests/compat/wpt/run.py target/release/rub --root /tmp/rub-wpt \
  --batch-size 128 --continue-on-error --save /tmp/rub-pairs --json /tmp/rub.json
python3 -B tests/compat/wpt/run.py /usr/bin/chromium --chromium --root /tmp/rub-wpt \
  --batch-size 128 --continue-on-error --save /tmp/chromium-pairs --json /tmp/chromium.json
python3 -B tests/compat/wpt/report.py /tmp/rub.json /tmp/chromium.json --json /tmp/paired.json
```

Use identical arguments for both browsers. Add `--suite tests/compat/wpt/typed.txt` to both commands to run Typed OM separately, or `--suite tests/compat/wpt/xhtml.txt` for XHTML. Narrow a run with `--match 'css/css2|css/CSS2'` or `--limit 10`. Use distinct JSON filenames. After a browser crash, `--continue-on-error` records the case and resumes with a fresh profile. Even if the list finishes, the exit code is 2. Runner errors or repeated launch failures stop the run. `--resume` continues from the last checkpoint if the binary, list, and other inputs still match. Check JSON for completion and detailed failure counts.

To compare the first four lists, save separate JSON for each browser and list, then merge in the same order. Incomplete runs, mixed browser versions, or differing reference paths stop the comparison. Only the first result for each page counts. Merging in the order below, starting with the main list, yields 20,990 pages after excluding two duplicates. Add another pair with `--also /tmp/rub-xhtml.json /tmp/chromium-xhtml.json` to reach 30,009 pages.

```bash
python3 -B tests/compat/wpt/report.py /tmp/rub.json /tmp/chromium.json \
  --also /tmp/rub-typed.json /tmp/chromium-typed.json \
  --also /tmp/rub-extra-script.json /tmp/chromium-extra-script.json \
  --also /tmp/rub-extra-ref.json /tmp/chromium-extra-ref.json --json /tmp/all.json
```

Alongside the full totals, `withoutRequestOrRunErrors` counts pages where neither browser reported a 404, runner error, interruption, or blank screen. It still includes failed assertions and pixel mismatches. Use it only to assess the impact of missing resources and execution failures.

Pass `--root` a file tree at the pinned revision or a read-only SQLite cache containing the same paths and original content. In `files(path TEXT PRIMARY KEY, sha TEXT, body BLOB)`, paths are relative to the repository root and `sha` is the original Git blob ID. Use only verified caches. The runner leaves the revision and working tree unchanged.

If debug builds or busy CPUs cause timeouts, run both browsers separately with `--timeout-multiplier 4`. The normal page limit rises from 14 to 56 seconds, with a 65-second cap for long pages. The multiplier affects the suite hash. Use the same value for both browsers and report separately from default runs.

## Scoring and scope

* A temporary server on 127.0.0.1 serves the tests with isolated profiles and X11 displays. Visual comparisons place two 512×420 frames side by side at DPR 1. After fonts load and two repaints complete, the runner waits 100 ms and checks the pair marker. Two captures 80 ms apart must agree before comparison. All-white and unstable pairs cannot pass.
* Each browser compares **its own test page with its own reference**. A single differing RGB pixel counts as a mismatch. Hinting, scrollbars, antialiasing, and timing can affect the result. `pixelMismatchMaxDelta2` counts mismatches with a maximum per-channel difference of 2, included in total mismatches.
* Scripts run in 800×600 frames. A local collector replaces `testharnessreport.js`. `report.py` pairs results by path, test name, and occurrence order for duplicate names. It reports one-sided counts, runner errors, and page results to expose tests that never register when an API is missing. The separate 404 metric includes intentional failures.
* The server supports static resources and selected encoding responses. It never runs arbitrary WPT server programs. Most tests requiring multiple origins, manual input, WebDriver, browser permissions, external services, or prolonged load are excluded. Frame size, local CSP, and unsupported response rules limit interpretation. These scores cannot establish overall web compatibility or official certification.

## Pass rates by version

Supply raw JSON for each build of the same list. The following command compares only checks sharing the same page, name, and occurrence order.

```sh
python3 -B tests/compat/wpt/trend.py \
  --run RUB-before before.json --run RUB-after after.json \
  --run Chrome reference.json --json trend.json
python3 -B tests/compat/wpt/test_report.py
```

Each `--run` accepts several files from one browser in a consistent order. The tool cross-checks the WPT revision, capture method, suite, and reference pages and excludes files from runs interrupted before the final page.

* Script pass rate divides each build’s `passed` by the common `pairedAssertions` denominator. Checks registered in only some environments appear under `unpairedAssertions`.
* Visual match rate divides `matched` by `pairedReferences`. Only pages with a reference verdict in every browser count.
* `withoutRequestOrRunErrors` excludes whole pages with missing requests or execution errors in any environment. `total` includes checks collected before errors.
* Pages vary in assertion count. Read script and visual rates separately and limit conclusions to the selected tests.

On a disposable GitHub-hosted Windows runner, the same `--chromium` option
accepts the Chrome for Testing `chrome.exe` or `chromium.exe`. Pin its version
and verify the archive and executable hashes before launching it. Use the
same suite file, input snapshot and capture mode on each side. Both window
adapters use a fresh profile, restrict name resolution for the comparison
browser to loopback and track only processes belonging to their test job.
The Windows adapter requires the desktop and dependencies from the Windows
rendering job. No desktop resizing is attempted on a personal machine.
