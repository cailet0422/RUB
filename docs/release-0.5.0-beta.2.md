# RUB v0.5.0-beta.2 · Fix missing Korean text

This beta fixes a problem that could replace Korean text with boxes or leave it blank in the browser interface and on web pages. Your text and profile do not need to be converted. The [stable channel](https://github.com/cailet0422/RUB/releases/latest) still uses the system webview by default.

### Update from beta.1

- With **Automatic updates** enabled on the Beta channel, leave RUB open while it downloads the update. Save your work, close all RUB windows and reopen the browser. The updater checks after startup and every six hours.
- To check manually, open `rub://settings#system` and select **Check for updates**. Use **Update** if offered, then **Restart to update**. If the controls are unreadable, run the [Windows installer](https://github.com/cailet0422/RUB/releases/download/v0.5.0-beta.2/RUB-Setup-v0.5.0-beta.2-windows-x64.exe) or replace the executable in your existing portable folder while RUB is closed. Keep the `Data` folder and the portable marker.
- For Debian installations, install the new `.deb` with your package manager.

### What changed

- On Windows, RUB now resolves a font by both its English and localized family names. In beta.1, a Korean user locale could hide Malgun Gothic from the fallback list even when the font was installed.
- On Windows and Linux, RUB tries additional installed Korean fonts. If none can draw the character, it loads a [bundled Hangul subset](https://github.com/cailet0422/RUB/blob/v0.5.0-beta.2/docs/hangul-license.md) on demand. The subset includes all 11,172 modern Hangul syllables. Hanja and other scripts still need suitable fonts.
- Inline SVG text now has a fallback when the requested family is missing. An explicit SVG namespace no longer makes the entire image disappear.
- New pixel tests cover UTF-8 and EUC-KR, including extended Korean characters, decomposed syllables, form fields, Canvas and SVG.

### Verification

We reproduced the boxes on Windows Server 2022 with a Korean user locale. On the same desktop, beta.1 drew a single shape for all modern Hangul syllables. Beta.2 drew 11,172 different shapes with no empty cells. The result also held on Linux without installed Korean fonts. The Windows and Linux beta.2 builds each passed 2,441 regression checks. See the [test results and limitations](https://github.com/cailet0422/RUB/blob/v0.5.0-beta.2/docs/compatibility.md).

To check your device, save the [offline Hangul test](https://github.com/cailet0422/RUB/raw/refs/tags/v0.5.0-beta.2/docs/device/RUB-Hangul.html), open it in RUB and choose **Check all 11,172 syllables**. The test looks for blank and repeated shapes. No information leaves your computer.

### Switching channels

In **Settings → Updates & default browser → Update channel**, choose **Beta → Download Beta → Restart in Beta** to opt in from Stable. Choose **Stable → Download Stable → Restart in Stable** to return. Back up your profile first. The two engines keep separate cookies and site data.

This is an experimental Servo build. Pages share a process. Use Stable for sensitive browsing. Hardware acceleration varies by device, and the [beta.1 limitations](https://github.com/cailet0422/RUB/releases/tag/v0.5.0-beta.1) still apply.
