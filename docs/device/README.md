# Check video, graphics and Korean text on your device

To check for missing Korean letters, go to [Check Korean text](#check-korean-text).

## Run the media and graphics tests

Save the [offline test page](https://github.com/cailet0422/RUB/raw/refs/heads/rust-webview/docs/device/RUB-check.html) and open it in RUB Beta with Ctrl+O. Click **Run tests** and keep the tab open until all five rows finish. Click **Select results** and press Ctrl+C to copy the JSON report. The HTML file contains the videos and test code. Results stay on your device.

## Reading the results

| Test | What a pass means |
| --- | --- |
| MP4 playback | A muted HTML video starts at 160 × 96 and plays to the end. |
| Auto decode | WebCodecs decodes a frame. Its dimensions and the first pixel’s RGBA values fall within the expected ranges. |
| Hardware request | A decoder RUB classifies as hardware passes the same pixel check. |
| Software request | A software decoder passes the same pixel check. |
| WebGL 2 | Reading back a pixel painted red confirms its color. |
| WebGPU | The four WGSL results match 7, 14, 21, and 28. |

The samples cover 8-bit and 10-bit AV1 and H.265, plus 10-bit H.266. **No match** under Hardware request means RUB found no suitable decoder for this profile and sample. Some devices lack acceleration at small resolutions or for particular profiles. Disabling acceleration forces software decoding. Playback and automatic decoding can both pass using software alone.

In the JSON report, `totalVideoFrames` counts all processed frames and `droppedVideoFrames` counts those dropped during playback. These totals combine decoder, video filter, and output statistics and can differ from what the monitor displayed.

Check acceleration separately at each stage. Play the video in a regular window, then reopen **Installed decoders** at `rub://about` to see the most recent HTML video or MSE decoder and pixel format. The list excludes WebCodecs decoders. This test does not measure system GPU utilization, long-term playback stability, or 4K throughput.

## Testing WebGPU

RUB Beta manages WebGPU devices by site domain. Local files cannot find an adapter, so open `rub://about` and click **Test compute**. A fallback adapter may run the computation in software.

To run all tests on one page, put `serve.py` and `RUB-check.html` in the same folder on a computer with Python 3.9 or later. Run the following command there.

```sh
python serve.py
```

Open the address printed in the terminal (`http://127.0.0.1:<port>/`) in RUB Beta and run the tests. Choose **Save results** to download the JSON file. Press Ctrl+C in the terminal to stop the server. It listens only on the loopback address, serves just the test page, and never reads other folders or result files.

## Check Korean text

Open [RUB-Hangul.html](RUB-Hangul.html) in RUB with Ctrl+O. The test works offline. Portable packages include it in `docs/device`. The Debian package installs it under `/usr/share/doc/rub/docs/device`. For standalone installations, [save a copy](https://github.com/cailet0422/RUB/raw/refs/tags/v0.5.0-beta.2/docs/device/RUB-Hangul.html). Compare the English and Korean font name rows. The decomposed row should show the same words. Check the editable text and SVG samples as well.

On the published beta.2 build, use a filename and folder without a literal `#`. On Linux, a path such as `Downloads/Korean #2/RUB-Hangul.html` can open a new tab instead of the file. Moving the page to `Downloads/RUB-Hangul.html` works. Korean characters and spaces are fine. The development branch includes a separate fix for this path issue.

Click **Check all 11,172 syllables** to compare every modern Hangul syllable in Canvas. With full coverage, the page reports 11,172 distinct shapes, zero blanks, and zero repeats. If you see boxes, check **Settings → About** for the installed version and update to v0.5.0-beta.2 or later. If the problem continues, include the sample row, operating system, language settings, and first affected code points in your report. The check does not send any data.

The scan measures the opacity pattern at 32 pixels. A different shape for each code point does not guarantee correct letterforms. Hanja, historical text, and text input composition need separate checks.

## Updating the tests and samples

The page uses the [video samples](../../tests/media/generate.sh), [configuration and frame extraction code](../../tests/media/records.py), and [built-in graphics tests](../../ui/shared/web-platform.js). From the repository root, run `python3 -B docs/device/refresh.py` to refresh the embedded data and `python3 -B docs/device/refresh.py --check` to verify it. See the [media guide](../media.md) for full playback coverage.
