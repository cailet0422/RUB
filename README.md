<img src="assets/icon/linux/rub-128.png" width="64" align="right" alt="RUB">

# RUB Beta

This experimental build uses the same Rust webview on Windows and Linux. RUB manages tabs, the address bar, and popups. [Servo 0.9](https://servo.org/) renders pages. Executables from this branch use neither WebView2 nor WebKitGTK. RUB customizes Servo’s rendering, networking, media, and DOM code and uses native libraries including SpiderMonkey for JavaScript and GStreamer for media.

[Download Stable](https://github.com/cailet0422/RUB/releases/latest) · [Download v0.5.0-beta.2](https://github.com/cailet0422/RUB/releases/tag/v0.5.0-beta.2) · [Release notes](docs/release-0.5.0-beta.2.md) · [Release verification](docs/verification.md) · [Standards comparisons](docs/benchmarks/standards/README.md) · [Memory measurements](docs/memory.md) · [Rendering compatibility](docs/compatibility.md) · [Codec tests](docs/media.md) · [Page tools](docs/engine-tools.md) · [Extension compatibility](docs/extensions.md)

**Korean text appears as boxes in beta.1?** Update to beta.2 and restart RUB. If you cannot read the controls, use the setup file or follow the [portable update instructions](docs/release-0.5.0-beta.2.md). You can keep your profile. The [offline Hangul test](https://github.com/cailet0422/RUB/raw/refs/tags/v0.5.0-beta.2/docs/device/RUB-Hangul.html) checks all 11,172 modern syllables.

## Switch from Stable to Beta

1. In RUB v0.4.7 or later, open **Settings → Updates & default browser → Update channel** or enter `rub://settings#system` in the address bar.
2. Choose **Beta**. RUB checks for the latest available beta. Review the version and changes. If no beta is available, wait for the next release.
3. Click **Download Beta**. After RUB verifies the new executable, click **Restart in Beta**. To return to v0.4.7 or later, choose **Stable**, then **Download Stable** and **Restart in Stable**.

Stable users continue to receive stable releases by default. A fresh profile created with the beta executable defaults to Beta. Existing profiles keep their selected channel. Switching channels requires a manual download and restart. With automatic updates enabled, RUB checks the current channel at startup and every six hours, then applies pending updates on exit.

**Back up important data before switching.** A shared RUB profile keeps settings, bookmarks, history, and open tabs across channels. Each engine stores its own cookies and site data, so you may need to sign in again. Form entries and playback positions may be lost. To test separately, extract the portable package into a new folder.

## Installation

On [GitHub Releases](https://github.com/cailet0422/RUB/releases), choose a version marked `Pre-release` with `-beta.N` in the tag.

| Platform | Installer | Portable archive | Automatic update file |
| --- | --- | --- | --- |
| Windows x64 | `RUB-Setup-v…-windows-x64.exe` | `RUB-v…-portable-windows-x64.zip` | `rub-beta.exe` |
| Linux x64 | `rub_…-beta.N_amd64.deb` | `RUB-v…-portable-linux-x64.tar.gz` | `rub-beta-linux-x64` |

- **Windows 10 and 11 x64.** The single executable includes the engine, ANGLE, and GStreamer. Allow extra disk space for the verified runtime that RUB extracts to `%LOCALAPPDATA%\RUB-runtime` on first launch. See [Windows packaging and caching](packaging/windows/launcher/README.md).
- **Linux.** We test beta builds on Debian 13 x64. From your downloads folder, run `sudo apt install ./rub_…_amd64.deb` using the actual filename. The portable and standalone builds also require the [runtime dependencies](packaging/linux/control). Install libdav1d7 for AV1. For H.266, install GStreamer 1.26 or later with `qtdemux` and `h266parse`. The release includes VVdeC and can also use libav builds with VVC support.
- **Portable mode.** Extract the archive and run `RUB\rub.exe` on Windows or `RUB/rub` on Linux. When `RUB-portable.txt` sits next to the executable, RUB stores your profile in the adjacent `Data` folder. Standard installations use `%LOCALAPPDATA%\RUB` on Windows and `~/.local/share/RUB` on Linux.
- **Updates.** RUB checks the release tag, channel, platform filename, file size, and SHA-256 hash, then verifies the new program launches with the expected version. For read-only installations, use the release page. Update `.deb` installations through the package manager. Review its version change prompts when downgrading.

## Browser features

| Feature | Beta support |
| --- | --- |
| Browsing | Tabs and windows, incognito windows, session restore, back and forward history, per-site zoom, address bar search, bookmark folders, history, themes, and dark mode |
| Files | Download categories and search, saving page-generated Blob and data files, PDF and office document viewing, visible area, region, and full-page screenshots, video downloads, and external tools |
| Page tools | Find in page, view and save current HTML, print to PDF, a read-only DOM inspector, and a task manager showing process memory and tab status |
| Blocking and extensions | Rust ad blocking, EasyList and EasyPrivacy updates, extension permissions limited to selected sites, and installed file integrity checks |
| Graphics | WebRender, ANGLE on Windows, WebGL 2, WebGPU and WGSL compute, OffscreenCanvas, and software rendering |
| Web APIs | WebAssembly SIMD, Web Crypto, IndexedDB, Web Workers, Web Audio, WebSocket, URLPattern, compression streams, and optional WebRTC data channels |
| Rendering | Variable fonts, AVIF, SVG, CSS `aspect-ratio` and `backdrop-filter`, container queries, subgrid, multicolumn layout, scroll snap, CSS Typed OM, `@function`, and `if()`. See [engine support](docs/compatibility.md). |
| Media | HTML playback of AV1, H.265, H.266, H.264, VP8, VP9, and other codecs, limited WebCodecs decoding, MediaCapabilities, MSE, and HLS video on demand |
| Memory | Tabs in a window share WebRender and render targets. RUB sizes textures to the viewport, sleeps and unloads background tabs, restores tabs on demand, and caps media buffers. |

Run the [device tests](docs/device/README.md) to check AV1, H.265, H.266, WebGL 2, and WebGPU on your hardware. Portable packages include `docs/device`.

In `rub://about`, choose **Test compute** to request an adapter and read back a WGSL computation. Expect `7, 14, 21, 28`. Software adapters can also pass. After playing a video in a regular window, check the same page for the last decoder to output a frame and its pixel format. The `--media-info` command-line option lists candidate decoders by codec. Disable hardware acceleration or start with `--no-hw-accel` to compare GPU paths.

## Beta limitations

- Servo’s implementation of web standards is still evolving. Layout, input, and playback can differ on complex sites. Extensions support a subset of Manifest V2 and V3. RUB imports existing extensions into a separate folder and disables them. Each channel manages [permission review and activation](docs/extensions.md) separately.
- WebGPU and accelerated decoding depend on drivers. Support varies by codec profile, bit depth, container, and hardware. On Linux, RUB retains Servo’s VA/VA-API exclusions to avoid shutdown crashes. DRM content, live HLS, and automatic quality switching are unsupported. See [media support](docs/media.md).
- On Windows HTTPS sign-in pages, click the key in the address bar and select a saved account to fill the password. Beta disables automatic filling and preserves your Stable autofill preference. Linux Beta does not use the Windows password store.
- The default configuration shares processes. Use Stable for sensitive sites or work requiring process isolation. Service workers and device access, including cameras and microphones, are disabled. WebRTC data channels require explicit opt-in and are unavailable in incognito windows or with a proxy.
- Windows uses the configured system proxy or PAC address. Linux reads system proxy settings from environment variables. Both support direct connections and manual HTTP, HTTPS, and SOCKS settings. Restart after changes. An invalid manual configuration blocks connections. Check external tools’ network settings in each program.

## Build from source

See [Publishing RUB](https://github.com/cailet0422/RUB/blob/main/RELEASING.md) for documentation and release conventions.

Use [main](https://github.com/cailet0422/RUB/tree/main) for Stable and [rust-webview](https://github.com/cailet0422/RUB/tree/rust-webview) for this version. Install the latest stable Rust toolchain. To include the same H.266 decoder as the release packages, follow the [VVdeC build instructions](docs/media.md#h266-software-decoder) and enable `fast-vvc`. Release builds require substantial disk space on both Linux and Windows.

### Linux

On Debian 13 x64, install the system dependencies and test tools. The tests below use an isolated virtual X11 display and a temporary profile.

```sh
sudo bash packaging/linux/dependencies.sh --tests
cargo build --release --locked
cargo test --release --locked
bash packaging/linux/smoke.sh
bash packaging/linux/package.sh
```

### Windows

Install the Visual Studio 2022 x64 C++ development tools, Windows SDK, LLVM and matching libclang, Rust MSVC x64, and the full GStreamer 1.26.11 MSVC x86_64 runtime and development packages. Run these commands from Visual Studio x64 Developer PowerShell.

```powershell
./packaging/windows/build.ps1 -RunTests
./packaging/windows/bundle.ps1
python -B tests/platform/packaged.py target/release/rub-beta.exe
./packaging/windows/package.ps1
```

Set `RUB_DATA_DIR` to isolate a development profile. Overriding this path or using a debug build disables normal automatic updates. Set `RUB_UI_DIR` to load UI resources from your working directory independently of the build.

## Keyboard shortcuts

| Shortcut | Action |
|----|------|
| Ctrl+T / Ctrl+W / Ctrl+Shift+T | Open a tab / close the current tab / reopen the last closed tab in its original position or reopen a closed window |
| Ctrl+N / Ctrl+Shift+N / Ctrl+Shift+W | Open a window / open an incognito window / close the current window |
| Ctrl+Shift+A | Search open tabs |
| Ctrl+Tab, Ctrl+PgUp/PgDn, Ctrl+1 through Ctrl+9 | Switch tabs. Use Ctrl+Shift+PgUp/PgDn to move the current tab left or right. |
| Ctrl+L, Alt+D, F6, Ctrl+E, Ctrl+K | Focus the address bar. Press `Ctrl+Enter` to complete `www.<input>.com`. |
| Ctrl+F / F3 or Ctrl+G / Shift+F3 | Find in page / next match / previous match |
| F5 or Ctrl+R / Ctrl+Shift+R or Ctrl+F5 | Reload / reload without the cache (also Shift-click Reload) |
| Ctrl+S / Ctrl+U / Ctrl+P | Save HTML / view current HTML / print to PDF |
| Ctrl+D / Ctrl+Shift+D / Ctrl+Shift+B / Ctrl+Shift+O | Bookmark the page / bookmark all tabs / toggle the bookmarks bar / manage bookmarks |
| Ctrl+J / Ctrl+H / Ctrl+Shift+Delete | Download organizer / history, including recently closed tabs / clear browsing data |
| F12 or Ctrl+Shift+I / Shift+Esc | Read-only DOM inspector / task manager |
| Alt+F or Alt+E | Open the browser menu |
| Ctrl+O / Ctrl+Shift+S / F11 | Open a document / capture a region / toggle full screen |

On Windows, hold the right mouse button on a page, drag, and release. Use ←/→ to go back or forward, ↑/↓ to jump to the top or bottom, ↑↓ to reload, ↓→ to close the tab, ↓↑ to open a new tab, →← to reopen a closed tab, and ←↑/→↑ to switch to the previous or next tab.

To import bookmarks exported from Naver Whale, press `Ctrl+Shift+O` and choose **Import → From file (HTML / JSON)**. Bookmarks go to the bookmarks bar by default. If you already have bookmarks, choose **Replace** or **Append**.

Press `Ctrl+T` or click **+** on the tab bar to open a new tab and type in the address bar immediately. RUB remembers zoom levels set with Ctrl and the mouse wheel for each site. Click the zoom level beside the address bar to reset it to 100%.

To open links from other Windows apps, choose **Settings → Updates & default browser → Make default**, then assign HTTP and HTTPS to RUB under Windows Default apps. After moving the standalone executable, open it from its new location once to update the registered path.

## Source and licenses

`src/engine/` contains the webview, compositing, input, page permissions, media, and navigation code. `vendor/` contains modified Servo components, [selectors 0.43.0](vendor/selectors/RUB-PATCH.md), Stylo 0.25.0 ([Mozilla Public License 2.0](vendor/servo-paint/LICENSE)), and Taffy 0.16.1 ([MIT](vendor/taffy/LICENSE)). See the [rendering library notices](docs/render-licenses.md) for the AVIF parser and related dependencies. Each release tag contains the corresponding modified source. RUB uses [yuv 0.8.23](docs/yuv-license.md) for 8-bit and 10-bit pixel conversion and bundles [VVdeC 3.3.0](docs/vvdec-licenses.md) for H.266 playback. See [NOTICE](packaging/windows/launcher/NOTICE.txt) and the accompanying licenses for Windows media libraries and distribution terms.
