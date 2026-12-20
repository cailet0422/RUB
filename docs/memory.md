# Measuring RUB memory use

Measurements include every process the browser starts. An empty window, one tab, several tabs, and a window after closing tabs use different amounts of memory. The tables report measurements after pages loaded.

## Release comparison · v0.4.7 and v0.5.0-beta.1

We compared the published [stable binaries](https://github.com/cailet0422/RUB/releases/tag/v0.4.7) against the [beta binaries](https://github.com/cailet0422/RUB/releases/tag/v0.5.0-beta.1) built from [5e5f663](https://github.com/cailet0422/RUB/tree/5e5f663ae34659f1eadfbf244556e0825a8493b5). Each run used a new profile and separate URLs for the same local page with 100 articles. The harness confirmed page loads, then took the median of five readings per phase. Rows with three runs show the median across runs. Changes use the unrounded stable value as the baseline.

### Windows x64 · private commit

The [Windows Server 2022 runner](https://github.com/cailet0422/RUB/actions/runs/50580597501) used WebView2 131.0.2903.86. The [Windows measurements](benchmarks/release-0.5.0-beta.1-windows.json) include private commit, working sets, process counts and binary hashes. Private commit measures memory charged to the browser and its children. It can include pages outside physical RAM.

| Phase | Runs | Stable WebView2 (MiB) | Beta Servo (MiB) | Change | Processes (Stable → Beta) |
| --- | ---: | ---: | ---: | ---: | ---: |
| 1 tab | 3 | 153.7 | 121.6 | -20.9% | 9 → 1 |
| 5 tabs | 3 | 275.9 | 172.7 | -37.4% | 13 → 1 |
| 20 tabs | 3 | 712.9 | 349.2 | -51.0% | 28 → 1 |
| After sleep timer | 1 | 702.7 | 360.0 | -48.8% | 28 → 1 |
| After discard timer | 1 | 205.5 | 200.6 | -2.4% | 9 → 1 |
| Restored session | 3 | 158.9 | 136.3 | -14.2% | 9 → 1 |

### Linux x64 · proportional set size (PSS)

The [Linux measurements](benchmarks/release-0.5.0-beta.1-linux.json) include PSS, RSS, process counts and binary hashes. PSS divides shared resident pages among the processes using them. The beta used less memory with 20 tabs open. It retained more memory just after closing 19 tabs and after the discard timer in the single timed trial.

| Phase | Runs | Stable WebKitGTK (MiB) | Beta Servo (MiB) | Change | Processes (Stable → Beta) |
| --- | ---: | ---: | ---: | ---: | ---: |
| 1 tab | 3 | 244.5 | 232.4 | -4.9% | 5 → 1 |
| 5 tabs | 3 | 356.8 | 261.5 | -26.7% | 9 → 1 |
| 20 tabs | 3 | 744.2 | 373.5 | -49.8% | 24 → 1 |
| After closing 19 tabs | 3 | 252.6 | 268.4 | +6.3% | 5 → 1 |
| Back to 20 tabs | 3 | 742.7 | 393.1 | -47.1% | 24 → 1 |
| Restored session | 3 | 242.3 | 225.0 | -7.1% | 5 → 1 |
| After sleep timer | 1 | 735.8 | 403.0 | -45.2% | 24 → 1 |
| After discard timer | 1 | 252.8 | 291.7 | +15.4% | 5 → 1 |
| Reactivate first tab | 1 | 284.6 | 287.3 | +0.9% | 6 → 1 |

Both tests used a one-minute sleep timer and a two-minute discard timer, then allowed an extra policy polling interval. Elapsed time alone cannot confirm each tab’s sleep state. Sharing a process reduces isolation between pages. The two systems use different metrics. Results depend on the site, hardware, runtime and extensions.

## Earlier measurements · Windows x64

The [Windows comparison tool](../tests/tools/windows_memory.py) runs the stable executable and the single-file beta on the same system. Separate Windows Job Objects capture WebView2 child processes and the engine started by the launcher. The tool reports private committed memory separately from the summed working sets. Private commit measures virtual memory charged to a process. Some of it may be outside physical RAM. Avoid direct comparisons with Linux PSS.

We compared official v0.4.6 with a [development beta](https://github.com/cailet0422/RUB/tree/ceae9b968f216691d297be5c901fc9b55a0e8afa) on the [same Windows Server 2022 x64 runner](https://github.com/cailet0422/RUB/actions/runs/50498058379) using WebView2 131.0.2903.86. Both opened the same local article list in fresh profiles. Each value is the median private commit from five samples 250 ms apart after a four-second wait per stage. The [raw JSON](benchmarks/windows-x64.json) includes binary SHA-256 hashes, samples, process lists, and working sets.

| Stage | 0.4.6 WebView2 | Servo Beta | Change | Processes (Stable → Beta) |
| --- | ---: | ---: | ---: | ---: |
| First page | 155.8 MiB | 125.0 MiB | −19.8% | 9 → 1 |
| 5 tabs | 274.4 MiB | 176.4 MiB | −35.7% | 13 → 1 |
| 20 tabs | 705.6 MiB | 358.8 MiB | −49.1% | 28 → 1 |
| After sleep timeout | 699.9 MiB | 370.8 MiB | −47.0% | 28 → 1 |
| After unload timeout | 218.5 MiB | 208.8 MiB | −4.4% | 9 → 1 |
| Restore 20-tab session | 153.9 MiB | 137.3 MiB | −10.8% | 9 → 1 |

The gap was largest just after opening 20 tabs. Unloading tabs reduced memory use in both builds. Both requested only the active tab on session restore. We measured after the sleep and unload delays (1 and 2 minutes) plus one policy check interval. We did not count individual sleeping tabs. Sharing processes saves memory at the cost of page isolation. This single run on one virtual machine may differ from results with newer WebView2 versions, physical GPUs, other sites, or other environments.

To reproduce locally, keep the filenames `rub.exe` and `rub-beta.exe` and install Python 3.12 and the [test dependencies](../.github/workflows/windows-memory.yml) on Windows x64.

```powershell
python -B tests/tools/windows_memory.py baseline/rub.exe beta/rub-beta.exe
```

## Earlier measurements · Linux x64

We compared locally built 0.4.6 and an optimized development build of 0.5.0-beta.1. Different URLs served the same list of 100 article paragraphs. At each stage, we waited three seconds and took the median of five PSS measurements across the entire process tree. The table shows medians across three runs per build with fresh profiles. The [raw JSON](benchmarks/linux-x64.json) includes executable SHA-256 hashes, profile settings, PSS, RSS, and process counts by stage.

| Stage | 0.4.6 WebKitGTK | Servo Beta | Change |
| --- | ---: | ---: | ---: |
| First page | 243.3 MiB | 241.3 MiB | −0.8% |
| 5 tabs | 355.1 MiB | 275.8 MiB | −22.3% |
| 20 tabs | 738.4 MiB | 392.5 MiB | −46.8% |
| After closing 19 tabs | 251.4 MiB | 286.5 MiB | +14.0% |
| Back to 20 tabs | 743.3 MiB | 420.2 MiB | −43.5% |
| Restore 20-tab session | 242.9 MiB | 245.9 MiB | +1.2% |

We compared WebKitGTK 2.52.6 and Servo 0.9 on Linux x86-64 with glibc 2.41, Xvfb at 1400×900, and Mesa software rendering. A local server supplied the pages. Ad blocking, search suggestions, automatic updates, and automatic unloading under memory pressure were off. In `--quick` mode, tabs close before the sleep timer fires. The test checks that session restore requests only the active tab, once.

The largest differences appeared with several pages open. Immediately after closing 19 tabs, Beta used 35.1 MiB more. Differences on the first page and after session restore were too small to establish an improvement. These figures do not generalize to Windows WebView2, physical GPUs with dedicated video memory, complex sites, video, or extensions.

### Reproducing the results

Install both Linux executables and their runtimes and use the same measurement script from this branch for both. Close other RUB windows and heavy workloads to reduce shared memory and scheduling variation. See the [installation script](../packaging/linux/dependencies.sh) for baseline Linux dependencies. Version 0.4.6 also needs WebKitGTK 4.1.

```sh
export WEBKIT_DISABLE_DMABUF_RENDERER=1 GSETTINGS_BACKEND=memory
for version in stable beta; do
  for n in 1 2 3; do
    python3 -B tests/tools/memory.py --quick "./$version/rub" > "$version-$n.json"
  done
done
python3 -B tests/tools/memory.py ./beta/rub > beta-timers.json
```

Linux measurements read `/proc/<pid>/smaps_rollup`. Proportional set size (PSS) divides each shared page by the number of processes sharing it, which helps compare physical memory across multiprocess browsers. Summing RSS can count a page multiple times. The timer test also checks sleep after 1 minute, unloading after 2 minutes, reselecting an inactive tab, and session restore.

## Implementation

- Only one tab is visible per window, so pages share a WebRender instance, worker threads, and drawing buffers. The address bar and overlays update separately. RUB checks rendering completion after a tab switch to avoid displaying the previous page.
- Texture pages, glyph caches, image tiles, and temporary render targets scale with the viewport. Small windows and toolbars need fewer full-size textures.
- CPU count limits layout, networking, WebRender, and canvas threads. RUB batches allocator cleanup after unloading tabs or completing large temporary tasks.
- The HTTP cache tracks both URL count and allocated response body space. Each cache allows 32 MiB, with 8 MiB combined per URL and a minimum charge of 32 KiB per response. Active transfers or waiting requests may temporarily exceed these limits. The [test script](../tests/platform/cache.py) checks ordinary files, large responses, `Vary`, reuse, and concurrent reads. Displayed images and script memory fall outside these limits.
- [Tab sleep rules](engine-tools.md) protect tabs with audio, input, or pins. RUB limits [media buffers](media.md) and download queues. Executable size and total process memory measure different things.

## Merging text fragments on a line

RUB rejoins fragments split during font or text direction processing only when compatible on the same line. The [reproduction tool](../tests/compat/efficiency/fragments.py) loaded 100 mostly Korean paragraphs and 100 mixing English, Arabic, Chinese, and Korean, switching widths between 186px and 410px six times. Linux development builds 128 (A) and 129 (B) ran with fresh profiles in A→B→B→A order. All 15 height checks agreed across the four runs.

| Median measurement | Build 128 | Build 129 |
| --- | ---: | ---: |
| Read height after resizing Korean paragraphs | 47.83 ms | 36.82 ms |
| Read height after resizing multilingual paragraphs | 18.37 ms | 15.80 ms |
| Final unique set size (USS) | 306.8 MiB | 299.3 MiB |
| Peak resident memory (VmHWM) | 342.8 MiB | 334.7 MiB |

The [raw measurements](benchmarks/inline-fragments.json) include timings and memory samples for each run. Timing medians use 12 measurements per paragraph type per build. Memory medians use two runs per build. Timing varied substantially on the first run, and the builds also differed in font handling and other changes. These results cannot predict gains for release builds or other pages.
