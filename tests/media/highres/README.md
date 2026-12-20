# 10-bit MP4 playback tests

Use FFmpeg 7.1 or later with libsvtav1 and libx265. If VVenC 1.14’s `vvencapp` is missing from PATH, set `VVENCAPP` to its absolute path. Run these commands from the repository root.

```bash
samples=$(mktemp -d)
bash tests/media/highres/generate.sh "$samples"
python3 -B tests/media/highres/run.py "$samples" --offline "$samples/RUB-10bit.html"
```

Open the generated HTML in RUB with Ctrl+O and click **Run tests**. The single file contains six synthetic MP4 clips and the test script. Results stay local. You can copy the file to another PC, including Windows systems.

Automated tests use Python 3.11 or later and the [Linux memory measurement environment](../../../docs/memory.md). They run with a temporary profile, local HTTP server, Xvfb, and Mesa software rendering. Memory figures can differ from the offline HTML test using data URLs.

```bash
xvfb-run -a -s '-screen 0 1400x900x24' python3 -B tests/media/highres/run.py \
  "$samples" --binary target/release/rub --json "$samples/playback.json"
xvfb-run -a -s '-screen 0 1400x900x24' python3 -B tests/media/highres/run.py \
  "$samples" --binary target/release/rub --pixels --json "$samples/pixels.json"
```

- Each sample contains a 2-second synthetic pattern and AAC audio. The 1920×1080 clips run at 30 fps and the 3840×2160 clips at 24 fps. VVC encodes each frame independently.
- Tests check the end event, playback position, frame dimensions, and playback statistics. With `--pixels`, the test draws a canvas sample every 130 ms and checks for at least two distinct pixel observations. Pixel reads add conversion and copying time.
- `elapsed - started` measures time from first playback to completion. `frames` and `dropped` are counts reported by the playback pipeline. They can differ from actual display counts, and some decoders omit dropped frames.
- `peakPssMiB` is peak PSS for the browser process tree, sampled about every 150 ms from load to completion. It may include caches from previous samples. Decoding uses source resolution and display scales down to fit the window.
- This test covers short clips. Measure long streams, 4K monitor output, HDR, and real hardware decoding performance separately.
