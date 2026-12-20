<img src="assets/icon/linux/rub-128.png" width="64" align="right" alt="RUB">

# RUB — A lightweight web browser written in Rust

RUB is a web browser for Windows and Linux. It manages tabs, the address bar, and menus in Rust
and renders pages with the system web engine. On Windows, it uses the **Microsoft Edge WebView2 Runtime**.
On Linux, it uses **WebKitGTK**. This keeps RUB small enough to ship as a single executable of about 5 MB.

## Features

| Feature | What you can do |
|---------|-----------------|
| Extensions (Windows) | Install extensions from the Chrome Web Store with their original IDs. RUB converts Firefox add-ons during installation. You can also load `.crx`, `.xpi`, or `.zip` files and unpacked folders, pin extensions to the toolbar, open popups, and change options. |
| Document viewer | Open PDF, DOCX, PPTX, XLSX, HWPX, HWP (text), TXT, Markdown (MD), CSV, and JSON files. |
| Screenshots | Capture a selected area (`Ctrl+Shift+S`), the visible part of a page, or the full page. Copy the result to the clipboard. |
| Download organizer | Group files by type, add color labels, star favorites, search, organize files into folders, and move files to the trash. |
| Start page | The default background is white in light mode and black in dark mode. Choose Naver Whale–style backgrounds and shortcuts, custom buttons for 65 popular sites, and quick links to Gemini, ChatGPT, and Claude. |
| Search | Type in the address bar or the new tab search box to see up to six suggestions from your selected search engine. Click one or use ↑ and ↓, then press Enter. You can turn off suggestions in Settings. Incognito windows and custom search engines skip online suggestions. |
| Page zoom | Hold `Ctrl` and scroll the mouse wheel, or use the menu. RUB shows the zoom level next to the address bar and remembers it for each site. |
| Find in page | Open the built-in find bar with `Ctrl+F`, see the match count, and turn on case-sensitive search. Use `F3` or `Ctrl+G` to go forward and `Shift+F3` to go back. |
| Bookmarks | Right-click the bookmarks bar for more options. Drag links or URLs onto the bar, reorder bookmarks, or move them into folders. Bookmark all tabs with `Ctrl+Shift+D`. Import from Naver Whale, Chrome, or Edge, or import and export HTML files. |
| Ad blocking (Windows) | Brave’s Rust engine blocks ad and tracking requests and hides ads added after a page loads. EasyList and EasyPrivacy update independently of RUB. Use the shield in the address bar to manage blocking for each site, update the lists, or restore the previous versions. |
| Mouse gestures and links (Windows) | Hold the right mouse button and drag to navigate. Hover over a link to preview its URL, or middle-click or `Ctrl`-click to open it in a background tab. |
| Video downloads | Detect videos as they play, save MP4 files and HLS streams (`.m3u8`), or use `yt-dlp`. |
| Password manager (Windows) | RUB offers to save passwords when you sign in and can autofill them later. Visit `rub://passwords` to search, edit, spot weak or reused passwords, and import or export CSV files. RUB encrypts passwords with your Windows account and asks for Windows Hello verification before you view or copy them. |
| Windows and tabs | Open regular, incognito, and mobile windows. Pin tabs, scroll horizontally, and drag tabs between windows or into a new window. A preview and insertion marker show where a tab will land. Switch to open tabs from the address bar, or right-click Back or Forward to see the tab’s history. |
| Taskbar Jump List (Windows) | Open frequently visited pages, reopen recently closed tabs, or start a regular, incognito, or mobile window. |
| Themes | Choose from 14 presets and four tab shapes. Adjust the accent color (including the Windows accent color), tab bar and toolbar colors, corner radius, interface density, address bar style, font, and tab bar image. Import Chrome Web Store themes or share a theme code. |
| Appearance and language | Follow the system theme or choose light or dark mode. The interface is available in Korean, English, and Japanese. |
| Performance | Configure hardware acceleration and set how long background tabs wait before they sleep or unload. When Windows runs low on memory, RUB puts the least recently used tabs to sleep first. Tabs playing media and sites on your exceptions list stay awake. |
| Installed web apps (Windows) | Reopening a progressive web app (PWA) from a desktop shortcut or the browser menu brings its existing window to the front, even if it was minimized. |
| External tools | Set paths for `yt-dlp` and `ffmpeg` or let RUB find them using `PATH`, WinGet, Scoop, Chocolatey, or common locations such as `C:\ffmpeg`. |
| Automatic updates | RUB checks GitHub Releases every six hours, downloads updates in the background, verifies their SHA-256 hashes, and restores your tabs after restarting. |
| Default browser (Windows) | Register RUB in Settings, then use Windows Default apps to associate it with HTTP and HTTPS links, HTML files, PDFs, and other file types. |

**Memory use.** The main RUB process uses about 5 MB of memory, excluding the web engine.
Inactive tabs first use less memory, then go to sleep, and finally unload.
When you restore a session, RUB loads each tab only when you select it.

## Update channels

Starting with v0.4.7, choose **Stable** or **Beta** under **Settings → Updates & default browser → Update channel**.
Stable continues to use WebView2 on Windows and WebKitGTK on Linux.
Only Beta offers the experimental [Rust webview](https://github.com/cailet0422/RUB/tree/rust-webview).

To switch channels, check the target version, select **Download Beta** or **Download Stable**, then use **Restart in Beta** or **Restart in Stable**.
You can return from Beta to Stable as long as the target version is v0.4.7 or later.

With automatic updates enabled, RUB checks your current channel shortly after startup and every six hours.
It verifies the download against the file size and SHA-256 hash from GitHub, then runs the new executable in a separate process to check for required libraries.
RUB replaces the executable when you exit normally or restart to update. If it cannot write to the installation folder, it directs you to the release page.

**Back up important data before switching.** Both channels share RUB data such as bookmarks and sessions.
RUB keeps your existing WebView2 or WebKitGTK profile but does not copy it into the beta engine.
Sign-in cookies and site storage may not carry over, and some extensions may work differently.

## Installation

Download a package from [Releases](../../releases). Replace `…` in the filenames below with the release version.

| File | Installation |
|------|--------------|
| `RUB-Setup-v…-windows-x64.exe` | **Windows installer.** Run the installer to use `%LOCALAPPDATA%\Programs\RUB` or choose a different folder. RUB creates a `RUB` subfolder in the folder you choose and adds Start menu and desktop shortcuts. No administrator privileges are required. |
| `RUB-v…-portable-windows-x64.zip` | **Windows portable.** Extract the archive and run `RUB\rub.exe`. All data stays in `RUB\Data`, so you can move the entire folder. |
| `rub_…_amd64.deb` | **Ubuntu or Debian.** Run `sudo apt install ./rub_…_amd64.deb`. This installs RUB in `/opt/RUB` and adds it to the applications menu. |
| `RUB-v…-portable-linux-x64.tar.gz` | **Linux portable.** Extract the archive and run `RUB/rub`. RUB saves your data in `RUB/Data`. |
| `rub.exe`, `rub-linux-x64` | **Standalone executables.** These are the files the automatic updater downloads. RUB stores your data in your user profile. |

- **Windows requirements.** Windows 10 or 11 with the WebView2 Runtime. Windows 11 includes the runtime.
- **Linux requirements.** WebKitGTK 4.1 (`libwebkit2gtk-4.1-0` on Ubuntu 22.04 or later).
- **Optional tools.** Install `yt-dlp` and `ffmpeg` to download videos from more sites. In **Settings → Video**, enter their paths or select **Auto-detect**.
- **Updates.** Installed, portable, and standalone builds can update automatically when RUB can write to its folder. For protected locations such as `Program Files` or `/opt/RUB`, download the new release manually. If you installed the `.deb` package, install the new `.deb` to upgrade.
- **Uninstalling.** On Windows, find RUB under **Settings → Apps** and select **Uninstall**, or run `rub.exe --uninstall`. On Ubuntu or Debian, run `sudo apt remove rub`.

## Building from source

### Windows (PowerShell)

```powershell
cargo build --release                 # Builds target\release\rub.exe
.\packaging\windows\package.ps1       # Writes the installer, portable archive, and executable to dist\
```

### Linux (Ubuntu)

```bash
# On Ubuntu, install the development libraries first
# sudo apt install libgtk-3-dev libwebkit2gtk-4.1-dev libsoup-3.0-dev

# Build and package the .deb, portable archive, and executable in dist/
cargo build --release && bash packaging/linux/package.sh
```

The [Linux workflow](.github/workflows/linux.yml) in GitHub Actions builds RUB and runs a smoke test on a virtual display.

## Keyboard shortcuts

| Shortcut | Action |
|----------|--------|
| `Ctrl+T` / `Ctrl+W` | Open a new tab / close the current tab |
| `Ctrl+Shift+T` | Reopen the last closed tab in its original position or reopen the last closed window |
| `Ctrl+N` / `Ctrl+Shift+N` / `Ctrl+Shift+W` | Open a regular window / open an incognito window / close the current window |
| `Ctrl+Shift+A` | Search open tabs |
| `Ctrl+Tab` or `Ctrl+PgDn` / `Ctrl+Shift+Tab` or `Ctrl+PgUp` | Switch to the next / previous tab |
| `Ctrl+1` through `Ctrl+8` / `Ctrl+9` | Select a tab by position / select the last tab |
| `Ctrl+Shift+PgUp` / `Ctrl+Shift+PgDn` | Move the current tab left / right |
| `Ctrl+L`, `Alt+D`, `F6`, or `Ctrl+E` | Focus the address bar. You can also use `Ctrl+K` when the toolbar or a popup has focus. Press `Ctrl+Enter` to complete the address as `www.<input>.com`. |
| `Ctrl+F` | Find text on the page |
| `F3` or `Ctrl+G` / `Shift+F3` or `Ctrl+Shift+G` | Go to the next / previous match |
| `F5` or `Ctrl+R` | Reload the page |
| `Ctrl+Shift+R` or `Ctrl+F5` | Reload without using the cache. You can also hold `Shift` and click Reload. |
| `Ctrl+S` / `Ctrl+U` / `Ctrl+P` | Save the page as `.mhtml` or `.html` / view page source / print |
| `Ctrl+D` / `Ctrl+Shift+D` | Bookmark the current page / bookmark all tabs |
| `Ctrl+Shift+B` / `Ctrl+Shift+O` | Toggle the bookmarks bar / open the bookmark manager |
| `Ctrl+J` / `Ctrl+H` / `Ctrl+Shift+Delete` | Open the download organizer / view history, including recently closed tabs / clear browsing data |
| `F12` or `Ctrl+Shift+I` / `Shift+Esc` | Open developer tools / open the task manager |
| `Alt+F` or `Alt+E` | Open the browser menu |
| `Ctrl+O` / `Ctrl+Shift+S` / `F11` | Open a file in the document viewer / capture a region / toggle full screen |

### Mouse gestures on Windows

On a web page, hold the right mouse button, drag in the directions shown, then release the button.

| Gesture | Action |
|---------|--------|
| ← / → | Go back / forward |
| ↑ / ↓ | Jump to the top / bottom of the page |
| ↑↓ | Reload the page |
| ↓→ | Close the tab |
| ↓↑ | Open a new tab |
| →← | Reopen the last closed tab |
| ←↑ / →↑ | Switch to the previous / next tab |

### Browsing tips

- **Import bookmarks from Naver Whale.** Press `Ctrl+Shift+O`, choose **Import → From file (HTML / JSON)**, and select the file you exported from Whale. Bookmarks go to the bookmarks bar by default. If you already have bookmarks, choose **Replace** or **Append**.
- **Open a new tab.** Press `Ctrl+T` or click **+** on the tab bar. You can start typing in the address bar immediately.
- **Reset zoom.** RUB remembers the zoom level you set with `Ctrl` and the mouse wheel for each site. Click the zoom level next to the address bar to return to 100%.
- **Open links from other apps on Windows.** In RUB, go to **Settings → Updates & default browser → Make default**. In Windows **Default apps**, choose RUB for HTTP and HTTPS. If you move the standalone executable, launch it once from its new location to update the registered path.

## Project layout

```text
src/
  main.rs            Startup and single-instance handling (all windows share one process)
  app.rs             Windows, tabs, layout, and browser actions
  hooks.rs           Shared webview hooks (hooks_win.rs for WebView2, hooks_gtk.rs for WebKitGTK)
  ipc.rs             Commands between the UI and Rust, restricted to the rub.app origin
  popup.rs           Menus, suggestions, notifications, and extension popups
  protocol.rs        Internal rub:// pages
  passwords.rs       Password storage (DPAPI), isolated scripts, and Windows Hello
  jumplist.rs        Windows taskbar Jump List
  updater.rs         Automatic updates from GitHub Releases
  defaultbrowser.rs  Default browser registration
  instance.rs        Forwarding new launches to the running instance (instance_unix.rs on Linux)
  setup.rs           Windows installation and removal (the installer is rub.exe renamed to start with RUB-Setup)
  icon.rs            Pixel art ruby icon generated by assets/icon/make_icons.py
  docview.rs         Document conversion to HTML
  extensions.rs      Extension and Chrome theme installation
  media.rs           Video detection and downloads
  downloads.rs       Download management
  capture.rs         Screenshots
  store.rs           Browser data and settings
ui/                  Tab bar (chrome), popups (popup), and internal pages (pages)
```

RUB stores data in `%LOCALAPPDATA%\RUB` on Windows and `~/.local/share/RUB` on Linux.
On first launch, RUB automatically migrates any data you saved under the browser’s former name, BRRR.
If `RUB-portable.txt` is present next to the executable, RUB runs in portable mode and stores data in a `Data` folder alongside it.

During development, set `RUB_UI_DIR` to override the UI directory, `RUB_DATA_DIR` to override the data directory, and `RUB_DEBUG_PORT` to change the debugging port.

## Platform notes and limitations

- **Linux** uses WebKitGTK and the desktop environment’s native title bar. Chrome and Firefox extensions, password saving, and taskbar Jump Lists are currently unavailable. The task manager shows total and per-process memory usage. WebKitGTK does not provide a per-tab breakdown.
- **Windows** uses WebView2, which provides the Chromium engine needed for Chrome extensions. RUB does not bundle a separate copy of Chromium.
- The built-in ad blocker on Windows uses EasyList, EasyPrivacy, and rules for Korean sites. On YouTube, it also filters player data for the first video. See [bundled filters and licenses](assets/adblock/README.md).
- Some extension APIs have limited support, including actions triggered solely by clicking a toolbar icon.
- The viewer displays older HWP files primarily as text.
- RUB does not save DRM-protected videos. Save copyrighted content only with permission from the rights holder.
