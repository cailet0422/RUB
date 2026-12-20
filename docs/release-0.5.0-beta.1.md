# RUB v0.5.0-beta.1 · First Servo beta

RUB now has an **opt-in Rust webview for Windows and Linux**. This beta uses a modified [Servo 0.9](https://servo.org/) engine in place of WebView2 and WebKitGTK. JavaScript runs on SpiderMonkey and media playback uses GStreamer. [RUB v0.4.7](https://github.com/cailet0422/RUB/releases/tag/v0.4.7) remains the default stable release.

### Try the beta or switch back

1. Back up your profile and save any work in open tabs.
2. In a regular RUB v0.4.7 window, open **Settings → Updates & default browser → Update channel**. You can also enter `rub://settings#system` in the address bar.
3. Select **Beta → Download Beta → Restart in Beta**. Closing RUB without pressing the restart button cancels the switch.
4. To return to v0.4.7, select **Stable → Download Stable → Restart in Stable**.

Changing channels requires your confirmation. With **Automatic updates** on, RUB checks for newer versions on your chosen channel after startup and every six hours. It applies a prepared update when you exit.

Bookmarks, history, settings and the tab list carry over when you reuse a profile. Each engine keeps its own site data and cookies, so you may need to sign in again. Review permissions before re-enabling imported extensions. To keep your existing profile separate, extract the portable archive into a new folder.

### What changed

- Tabs in the same window share WebRender resources. RUB restores background tabs on demand and limits media buffers and the HTTP cache.
- Layout improvements cover container queries, subgrid, vertical writing, scroll snapping, SVG text, variable fonts and older HTML documents. CSS custom functions, `if()` and shared stylesheets are available for testing.
- WebGL 2 and WebGPU are available on supported systems. Try the compute test on `rub://about`.
- Video playback includes AV1, HEVC (H.265) and VVC (H.266). The packages include VVdeC 3.3.0. This beta also supports a subset of WebCodecs and Media Source Extensions, plus unencrypted on-demand HLS.

### What we tested

Both release binaries passed all 2,441 checks in RUB’s rendering suite. The WebGPU compute test passed on software adapters on both systems. We could not verify hardware video decoding on physical GPUs.

### Known limitations

- Pages share a process. Use the stable channel for sensitive browsing. Some sites and extensions may behave differently. On Windows, select a saved account using the key button in the address bar.
- DRM, live HLS, service workers, WebTransport, WebXR, camera and microphone access are unavailable. WebRTC data channels are off by default. Printing saves a PDF. Developer tools are read-only.
- Hardware acceleration depends on your GPU, driver and codec profile. Linux VA-API decoding is disabled. Software decoding can drop frames at 4K, especially with VVC. HDR output is unavailable.
- Intrinsic size animations with `calc-size()`, complex multicolumn layouts, MathML and dynamic Shadow DOM styles have known gaps.

### Downloads

- **Windows x64** — Use the setup executable or the portable ZIP.
- **Linux x64** — Use the Debian package or portable tarball. See the [runtime dependencies](https://github.com/cailet0422/RUB/blob/v0.5.0-beta.1/packaging/linux/control). VVC playback requires GStreamer 1.26 or later with `qtdemux` and `h266parse`. Update Debian installations through your package manager.
- The in-app updater uses `rub-beta.exe` or `rub-beta-linux-x64`. Both platforms include SHA-256 checksums.

[Beta guide](https://github.com/cailet0422/RUB/blob/rust-webview/README.md) · [Web standards comparisons](https://github.com/cailet0422/RUB/blob/rust-webview/docs/benchmarks/standards/README.md) · [Memory results](https://github.com/cailet0422/RUB/blob/rust-webview/docs/memory.md) · [Device tests](https://github.com/cailet0422/RUB/tree/rust-webview/docs/device) · [Report a problem](https://github.com/cailet0422/RUB/issues)
