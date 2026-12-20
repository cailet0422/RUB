# Media playback in RUB

HTML `<video>` and `<audio>` use Servo’s media backend and GStreamer. Windows Beta bundles the GStreamer runtime. Linux uses the system runtime. Rust code connects playback requests, codec checks, buffer settings, and rendering. Decoding requires native plugins and device drivers.

## Playback in v0.5.0-beta.2

The [Windows](https://github.com/cailet0422/RUB/actions/runs/50593831431) and Linux builds played all five device samples and passed the automatic and software WebCodecs checks for AV1 and HEVC at 8 and 10 bits and VVC at 10 bits. Both systems passed WebGL 2 pixel readback. The WebGPU compute shader returned `7, 14, 21, 28` using software adapters. The virtual machines had no matching hardware video decoders, so these results cannot establish performance on a physical GPU.

All six 10-bit clips reached the end in three trials on each system. The [raw data](benchmarks/media-0.5.0-beta.2.json) includes the binary and sample hashes. Each clip lasts two seconds. The table shows the median dropped and total frames and the number of distinct image hashes observed during a separate pixel check. A changing image alone cannot confirm color accuracy or smooth playback.

| Resolution | Codec | Windows dropped / total | Windows distinct hashes | Linux dropped / total | Linux distinct hashes |
|---|---|---:|---:|---:|---:|
| 1920×1080 | AV1 | 0 / 60 | 15 | 1 / 60 | 12 |
| 1920×1080 | H.265 | 0 / 60 | 14 | 1 / 60 | 11 |
| 1920×1080 | H.266 | 0 / 60 | 14 | 1 / 60 | 13 |
| 3840×2160 | AV1 | 0 / 48 | 13 | 5 / 48 | 10 |
| 3840×2160 | H.265 | 0 / 48 | 12 | 8 / 47 | 8 |
| 3840×2160 | H.266 | 20 / 48 | 10 | 20 / 48 | 10 |

The 4K H.266 sample dropped a median of 20 of 48 frames on each host. These software runs do not establish smooth 4K VVC playback. Use the [device test](device/README.md) to check the installed decoders on another machine.

## Playback in v0.5.0-beta.1

The [Windows](https://github.com/cailet0422/RUB/actions/runs/50584661528) and Linux release binaries passed HTML playback and WebCodecs automatic and software decoding for all five small samples. They covered AV1 and HEVC at 8 and 10 bits, plus VVC at 10 bits. Neither virtual machine offered a matching hardware decoder. WebGL 2 pixel readback passed. The WebGPU shader returned `7, 14, 21, 28` on the Microsoft Basic Render Driver and on llvmpipe. Both are software adapters.

Both platforms played all six 10-bit clips to the end in three runs. Each clip lasts two seconds. The table shows the medians of reported dropped and total frames. A separate pass sampled the player’s pixels. Distinct hashes confirm that the image changed. They cannot establish color accuracy or the number of frames that reached a monitor. See the [trial data and SHA-256 digests](benchmarks/media-0.5.0-beta.1.json).

| Resolution | Codec | Windows dropped / total | Windows distinct hashes | Linux dropped / total | Linux distinct hashes |
| --- | --- | ---: | ---: | ---: | ---: |
| 1920×1080 | AV1 | 0 / 60 | 14 | 1 / 60 | 12 |
| 1920×1080 | H.265 | 0 / 60 | 14 | 0 / 60 | 14 |
| 1920×1080 | H.266 | 0 / 60 | 14 | 0 / 60 | 13 |
| 3840×2160 | AV1 | 0 / 48 | 13 | 13 / 48 | 11 |
| 3840×2160 | H.265 | 0 / 48 | 13 | 0 / 48 | 11 |
| 3840×2160 | H.266 | 0 / 48 | 11 | 16 / 48 | 6 |

A separate [six-run comparison per decoder](benchmarks/vvc-0.5.0-beta.1-linux.json) alternated the decoder order on Linux with four virtual CPUs and an 896 × 504 player. At 4K, VVdeC handled a median of 28.5 of 48 frames without a reported drop, compared with 6 for libav’s `avdec_h266`. At 1080p these figures were 58 and 54 of 60. Both decoders lost frames under load. Long videos and physical GPUs need separate testing.

## Check this computer

Play a video in a regular window, then expand **Installed decoders** at `rub://about`. The latest video output shows the last decoder to produce a first frame, its GStreamer hardware classification, and pixel format. Reopen the list to refresh it. This covers HTML video and MSE in the same process. It excludes incognito windows, separate processes, and WebCodecs. It cannot indicate GPU utilization or current playback in a particular tab.

Run these commands in RUB’s runtime environment. The first allows acceleration. The second excludes video decoders classified as hardware.

```sh
rub --media-info
rub --media-info --no-hw-accel
```

If Windows shows no console output, save the report from PowerShell with `.\rub.exe --media-info --output media.json` and read it with `Get-Content .\media.json`. Choose a new filename because the command refuses to overwrite files. It leaves saved settings unchanged. After changing hardware acceleration in the app, close all RUB windows and restart.

- `optionalFeatures.mediaSource` and `optionalFeatures.webCodecs` list web APIs compiled into this build. Test specific sites and files separately.
- `version` identifies the GStreamer runtime. Components listed in `missingElements` may prevent playback of their formats.
- `hardwareAcceleration` and `decoderPolicy.hardwareAllowed` indicate whether this run permits hardware decoders. `decoderPolicy.hardwareVideoCandidateCount` counts hardware video decoders eligible for automatic selection. `excludedPlugins` lists plugins excluded for stability. Allowing hardware can still yield zero candidates.
- `codecs[].decoders` lists registered decoders, plugin names, hardware classifications, and ranks. `hardwareCandidate` and `softwareCandidate` indicate eligible candidates for the codec. `systemMemoryVideoOutput` indicates whether a video decoder advertises raw video output to system memory. It is `null` for uncertain capabilities or audio decoders. `parsers` lists candidate bitstream parsers.
- `types[].canPlayType` uses the webview’s MIME check. `probably` indicates a registered decoder and required container support. `maybe` means the format is recognized without a specified codec. An empty string means RUB cannot report support. Try actual playback to check the file’s profile, bit depth, resolution, and driver support.

| Format | Tested containers and codec strings | Example requirements |
| --- | --- | --- |
| AV1 | WebM and MP4 `av01` | `matroskademux` or `qtdemux`, `av1parse`, `av1dec` or `dav1ddec` |
| HEVC / H.265 | MP4 `hvc1`, `hev1` | `qtdemux`, `h265parse`, `avdec_h265` or `libde265dec` |
| VVC / H.266 | MP4 `vvc1`, `vvi1` | `qtdemux` 1.26 or later, `h266parse`, `vvdec` or VVC-capable `avdec_h266` |
| AVC / H.264 + AAC | MP4 `avc1`, `mp4a.40.2` | `qtdemux`, `h264parse`, `avdec_h264`, `avdec_aac` |
| VP9 + Opus | WebM `vp09`, `opus` | `matroskademux`, `vp9dec`, `opusdec` |

VVC also requires GStreamer **plugins** at version 1.26 or later. The fallback `avdec_h266` decoder ships in the libav plugin when built with VVC-enabled FFmpeg. Some distributions omit specific codecs. Check each VVC component with these three commands.

```sh
gst-inspect-1.0 qtdemux
gst-inspect-1.0 h266parse
gst-inspect-1.0 avdec_h266
```

## Installation

- The Windows beta executable includes GStreamer. For a Windows x64 source build, choose the full MSVC x86_64 runtime with plugins from [GStreamer downloads](https://gstreamer.freedesktop.org/download/). Make that installation’s `bin` directory accessible at runtime. Install the development package for the same version and architecture.
- The following packages are examples for Debian-based systems. Available versions and plugins vary by distribution.

```sh
apt install libdav1d7 gstreamer1.0-tools gstreamer1.0-plugins-base gstreamer1.0-plugins-good \
  gstreamer1.0-plugins-bad gstreamer1.0-libav gstreamer1.0-gl
# GStreamer development packages for source builds
apt install libdav1d-dev libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev libgstreamer-plugins-bad1.0-dev
```

To check that RUB and Windows use the same GStreamer installation, run the following from the repository root. This example targets MSVC x64 1.26.11. Substitute your installed version or omit `--expect-version` to compare against RUB’s reported version. Install Python 3 and use `gst-inspect-1.0` and `gst-launch-1.0` from the same installation. The script checks plugin versions and software decoding of sample files.

```powershell
python packaging/media/verify_runtime.py target\release\rub.exe --expect-version 1.26.11
```

## H.266 software decoder

Windows and Linux beta packages enable `fast-vvc` and statically link [VVdeC 3.3.0](vvdec-licenses.md).
Hardware decoders with compatible output take priority. Among software decoders, `vvdec` ranks above `avdec_h266`. Selection varies with the device and stream format. Playback errors do not automatically switch decoders.
Run `rub --media-info --no-hw-accel` with the downloaded browser to list VVC decoders. `gst-inspect-1.0` shows only system plugins.

To limit CPU contention across tabs and WebCodecs, VVdeC’s automatic thread count is the smaller of 8 and the available logical CPU count. Explicit thread counts remain unchanged. Start with `GST_PLUGIN_FEATURE_RANK=avdec_h266:300` to test libav priority. Driver and CPU performance may cause dropped frames on 4K 10-bit video.

Source builds without `fast-vvc` use system GStreamer decoders. To match the release packages, install Python 3.12 or later, CMake, and Ninja on Linux. The script verifies the pinned source archive’s SHA-256 hash and installs the library in an empty directory. Subsequent builds can reuse that installation.

```sh
python3 -B packaging/media/build-vvdec.py "$PWD/target/rub-vvdec"
export PKG_CONFIG_PATH="$PWD/target/rub-vvdec/lib/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"
cargo build --locked --release --features fast-vvc
```

On Windows, use Visual Studio 2022 x64 Developer PowerShell.

```powershell
$env:RUB_VVDEC_ROOT = Join-Path $PWD 'target\rub-vvdec'
python -B packaging/media/build-vvdec.py $env:RUB_VVDEC_ROOT
./packaging/windows/build.ps1 -RunTests
```

The source code license does not grant codec patent rights. Check the terms that apply to redistribution.

## Acceleration and memory

Software AV1 playback can use dav1d. The Windows installer includes the decoder and plugin. On Linux, if the system lacks `dav1ddec`, RUB registers its [bundled Rust plugin](dav1d-licenses.md), which uses system libdav1d 1.3 or later.

With acceleration enabled, RUB promotes hardware decoders that can output raw video to system memory. Software candidates remain available. Unknown output capabilities retain default plugin ranks. Accelerated mode respects custom `GST_PLUGIN_FEATURE_RANK` settings and leaves disabled plugins off.

Windows can use Direct3D 12 and 11 decoders registered by GStreamer for the device. Both send NV12 or P010 through system memory for conversion to BGRA in regular playback and MSE or RGBA in WebCodecs. Default Windows ranking excludes decoders limited to GPU surfaces. Direct presentation of Direct3D textures is unsupported.

For regular playback and MSE, GStreamer’s [decodebin3](https://github.com/GStreamer/gstreamer/blob/1.26.11/subprojects/gst-plugins-base/gst/playback/gstdecodebin3.c) tries the next candidate if decoder creation, initialization, or input format checks fail. In automatic mode, WebCodecs retries once in software if hardware fails before the first frame. It retains at most 16 initial inputs totaling up to 16 MiB for this purpose. Explicit hardware or software requests restrict selection to that type. Device failures during playback have no automatic recovery.

Linux retains [Servo’s workaround](https://github.com/servo/servo/pull/46489) excluding `va` and `vaapi` plugins that can crash during shutdown. The [earlier crash report](https://github.com/servo/servo/issues/42395) also covers the newer `libgstva.so`. GPU compositing, WebGPU, and video decoding operate independently.

To identify the active decoder, launch RUB with `RUB_LOG=1` where you can read standard error, then play a video. Regular playback and MSE log `RUB media first frame` and the decoder name at first output. WebCodecs logs `RUB WebCodecs first sample` and the name. The hardware classification comes from plugin registration. Check device utilization separately on the host system.

The player targets 16 MiB and 2 seconds of buffering. The input queue signals enough data at 8 MiB. For ordinary audio and video range requests, RUB avoids caching a duplicate during playback when `Content-Length` exceeds 8 MiB or storage is forbidden. Developer tools builds, integrity checks, preloads, and scripted requests bypass this optimization. These values do not cap total browser memory.

For regular playback and MSE, Rust’s [yuv](yuv-license.md) converts 8-bit I420 and NV12 and 10-bit I420 and P010 in system memory directly to BGRA. It reads the color matrix, range, and plane strides. GStreamer converts interlaced and unsupported formats. The 8-bit output path cannot preserve HDR contrast or gamut. RUB releases decoder buffers immediately after copying or conversion, retaining originals only for external textures. The presentation queue holds two frames and may skip frames over 50 ms late.

Use the [device tests](device/README.md) to check video and decoders. `video.getVideoPlaybackQuality()` reports total and dropped frames counted during decoding, filtering, and output. It may omit drops unreported by plugins and final operating system compositing results.

During 4:2:0 playback, each player alternates between two buffers for BGRA conversion. RUB preserves buffers still referenced by other tabs, canvas, WebGPU, or the compositor. All players together retain up to 64 MiB for reuse, excluding decoder memory and frames already handed to the display. Pauses, buffering, completion, and errors release cached references. Resolution changes or competition for capacity trigger ordinary allocation.

## Reproducing the tests

Follow the [10-bit 1080p and 4K tests](../tests/media/highres/README.md) to generate AV1, H.265, and H.266 samples and an offline test page.

Run from the repository root. The tests below need a full decoder installation and are skipped by normal `cargo test` runs. Run webview tests separately because Servo uses process-wide services.

```sh
cargo test decode_media_fixtures -- --ignored --nocapture
cargo test inline_media_and_fragmented_mp4 -- --ignored --nocapture
cargo test inline_hls_vod_and_request_policy -- --ignored --nocapture
cargo test convert_downloaded_video_surfaces -- --ignored --nocapture
cargo test inline_video_playback_quality -- --ignored --nocapture
```

1. Verify each video yields 12 changing 160×96 BGRA frames. Check for a real signal in PCM data from audio tracks and audio-only files.
2. Use Python 3 and FFmpeg 7.1 or later to start a loopback server. Play 8 videos and 5 audio files in a Servo webview and check pixel changes for 3 fragmented MP4 variants.
3. Check HLS VOD playback and blocking of cross-origin requests, redirects, encryption, and content prohibited by page policy. Set `PYTHON` to choose the Python executable.
4. Convert synthetic black and white 8-bit NV12 and 10-bit P010 video to BGRA and RGBA and verify pixels. This test works without a GPU.
5. Pause a 12-frame video, play to completion, seek to the start, and replay. Seeking to 0.75, 0, and 0.25 seconds after completion must preserve the paused state and frame statistics. Resuming must produce fresh frames.

The [timeline tests](../tests/compat/animations/README.md) check audio and video progress in background tabs. They also check that HTTP range requests for a 16-second Ogg/Opus file do not cause playback to start at the last packet.

To test in a RUB window, choose one of these options.

- Run `python3 -m http.server --bind 127.0.0.1 --directory tests/media 8765` and open the [basic playback test](http://127.0.0.1:8765/?autoplay=1). It checks `<source type>` selection, playback start, dimensions, time, and the end event. The title shows `RUB media PASS` on success. The [audio test](http://127.0.0.1:8765/?audio=1&autoplay=1) on the same server covers AAC, Opus, Vorbis, MP3, and FLAC.
- Run `python3 tests/media/stream.py --once` and open the [fragmented MP4 test](http://127.0.0.1:8766/). The server sends the first 3 seconds of a 6-second clip and waits for the webview to report playback progress before sending the rest. When AV1, HEVC, and VVC all play to completion, the title changes to `RUB stream PASS` and the server exits with code 0.
- Run `python3 tests/media/hls.py --once` and open the [HLS test](http://127.0.0.1:8767/). It checks MPEG-TS and fragmented MP4 ranges, HTTP 206 and 200 responses to range requests, and cancellation after invalid responses. The title shows `RUB HLS PASS` when playback and policy checks pass.

[generate.sh](../tests/media/generate.sh) synthesizes video and a 440 Hz test tone. Playback requires no encoder. Regeneration requires FFmpeg with libaom, libx264, libx265, libvpx, libopus, libvorbis, and libmp3lame, plus VVenC’s `vvencapp`.

On Linux, `python3 tests/media/stream_memory.py target/debug/rub` plays a 9-second synthetic MP4 at 64 Mbit/s with a separate profile and Xvfb. It requires FFmpeg with libx264, Xvfb, xauth, xdotool, and read access to `/proc`. During transfer, the script sums memory across RUB and its children about every 150 ms. PSS divides shared pages among processes. Summed RSS can double-count them. Use matching environments and build settings.

The default test sends a `no-store` response of unknown length. Append `--cache-status 200` or `--cache-status 206` for cacheable full or partial responses with explicit lengths. All modes record median PSS between 3 and 5 seconds after removing the video element.

### A/B comparison of media memory use

Both release builds received the same 68.29 MiB video on Debian 13 x86-64 with Xvfb, software rendering, GStreamer 1.26.2, and FFmpeg 7.1.5. A is commit `ceae9b968f216691d297be5c901fc9b55a0e8afa`. B adds HLS byte ranges and changes to HTTP caching and media streaming. Each run requested `bytes=0-` and completed playback with one video request.

| Response | Peak PSS during transfer A | Peak PSS during transfer B | PSS after removal A | PSS after removal B |
| --- | ---: | ---: | ---: | ---: |
| HTTP 200 | 383.6 MiB | 309.7 MiB | 384.7 MiB | 288.5 MiB |
| HTTP 206 | 362.3 MiB | 317.8 MiB | 361.2 MiB | 300.3 MiB |

Each combination ran once. Peak PSS covers only transfer samples, so later measurements may be higher. Startup timing, shared memory, and system load affect the results. These figures cannot predict usage on other devices or sites.

Name the binaries `rub-a` and `rub-b` and use the same measurement script version for both.

```sh
for status in 206 200; do
    for binary in ./rub-b ./rub-a; do
        python3 -B tests/media/stream_memory.py "$binary" --cache-status "$status"
    done
done
```

The tested executables have the following SHA-256 hashes.

- A `b9322ce456fbfa88e76976b1323785ba147a7881115cd9b1d51342a6a52aa218`
- B `517f59d20b8d567fd2479ee17c1a4931e95b2eabd75f86209c32ccf19146457a`

## Testing WebCodecs MP4 configuration records

Run `python3 -B tests/media/records.py --once` and open the [WebCodecs test](http://127.0.0.1:8769/) in RUB. It decodes the first keyframe from six synthetic MP4 files and checks timestamps, dimensions, and pixels. The title shows `RUB records PASS` on success. The server uses the Python standard library and per-file SHA-256 hashes and byte offsets from `records.json`. Only after regenerating the clips, refresh the index with `python3 -B tests/media/records.py --refresh` using `ffprobe` from FFmpeg 7.1 or later.

To test the complete executable, run `python -B tests/platform/packaged.py target/release/rub-beta.exe` on Windows or `python3 -B tests/platform/packaged.py target/release/rub` on a Linux desktop. One browser and temporary profile test web features, WGSL compute, WebGL 2 pixels, 8 videos, 5 audio files, WebCodecs in windows and workers, and MP4 configuration records in sequence. Add `--software` to verify WebGPU is disabled. Default mode records `no_adapter` if no adapter is available.

- HEVC tests cover `hvcC` and length-prefixed Main and Main 10 data. Hardware selection for 10-bit input checks the profile and a compatible 10-bit system memory output format. Actual support depends on the driver.
- VVC `vvc1` and `vvi1` read SPS and PPS from the `vvcC` configuration record. Tests remove duplicate parameter sets from the video data to require this record. FullBox payloads with zero version and flags are accepted. Current coverage is single-video 4:2:0 Main 10. VVC profile and codec string support is incomplete.
- Under the [W3C WebCodecs AV1 registration](https://w3c.github.io/webcodecs/av1_codec_registration.html), 8-bit and 10-bit AV1 Main ignore the `av1C` record in `description`. Keyframes require a sequence header. The test also checks rejection of input missing that header.
- WebCodecs currently outputs RGBA at 8 bits per channel even for 10-bit input. These tests cannot verify HDR output or preservation of original 10-bit precision.

## Experimental Media Source Extensions

Beta enables `mse` and `webcodecs` by default. Use `cargo build --no-default-features` to exclude both APIs or `cargo build --no-default-features --features webcodecs` to include only WebCodecs.

Builds with `mse` expose `MediaSource`, `SourceBuffer`, and `SourceBufferList` to JavaScript in windows. Native GStreamer demuxers extract compressed video and audio samples. Rust manages timing and memory and schedules playback against the existing player clock. No separate `gstreamer-mse` library is required.

On Windows and Linux, install full GStreamer, FFmpeg 7.1 or later, and Python 3. Verify that `gst-inspect-1.0 volume`, `gst-inspect-1.0 appsrc`, `gst-inspect-1.0 qtdemux`, and `gst-inspect-1.0 matroskademux` all succeed. The installation checker above also checks plugins required by optional RUB features.

```sh
cargo build --features mse
cargo test --features mse inline_media_source -- --ignored --nocapture
```

For a manual test, run `python3 -B tests/media/mse.py --once` and open the [MediaSource test](http://127.0.0.1:8768/) in a build with MSE enabled. It checks existing Blob URLs, object URL revocation, partial appends, buffer abort and removal, timestamp offsets and append windows, AV1 with separate AAC audio, fragmented MP4 with HEVC and VVC, VP9 and Opus WebM, seeking, and page `media-src` restrictions. The title changes to `RUB MSE PASS` on success.

- MSE covers unencrypted fragmented MP4 and WebM attached via a same-document object URL or `srcObject`. JavaScript requests segments under the usual Fetch policies. Creating sources in dedicated workers, transferring handles across documents, DRM, and automatic quality selection are unsupported.
- The player handles one video track and one audio track at a time. Add all required source buffers before sending the first initialization segment. Once the player connects tracks, this source cannot accept more buffers. After `abort()` or `changeType()`, start again with the initialization segment. Codec changes during playback, removal of ranges already sent to the decoder, and appending after end of stream have limited support.
- Each append allows up to 16 MiB. Each attached source allows 48 MiB of compressed samples, 65,536 samples, and 2 source buffers. A process can attach up to 8 sources at once. Long streams may require `SourceBuffer.remove()` to release played ranges. These limits exclude decoder and display buffers.
- Verify hardware acceleration and Windows plugins on real devices. These tests cannot guarantee compatibility with encrypted services or every MPEG-DASH player.

## Scope and limitations

- The tests above cover sequential playback of unencrypted files and fragmented MP4 over HTTP. Fragmented MP4 without a duration or seek index may lack random access.
- Opening a same-origin HTTP(S) `.m3u8` URL in an HTML media element plays unencrypted HLS VOD in MPEG-TS or fragmented MP4 order. Master playlists use the first self-contained stream. Servo applies Fetch policy to each request and rejects cross-origin segments and redirects. Limits are 512 KiB per playlist, 16 MiB per segment, and 4,096 segments per playlist. Segment duration must be between 0.1 and 120 seconds.
- HLS `EXT-X-BYTERANGE` and fragmented MP4 `EXT-X-MAP` ranges are supported. The first range and initialization data require explicit offsets. Only a range immediately following the previous range at the same URL may omit its offset. RUB verifies the uncompressed response length against the request. If a server ignores a range, RUB extracts just the requested bytes from a full response with a declared length of at most 16 MiB. Incorrect ranges or lengths stop further requests.
- Live HLS, automatic quality switching, separate HLS audio tracks, discontinuities, and EME-based DRM are unsupported. These tests cannot establish compatibility with MPEG-DASH or sites that use Media Source Extensions or WebCodecs.
- The separate download feature looks up HLS details when you open the media list. Cookie path checks apply only to same-origin targets in regular tabs. Cross-origin redirects receive no credentials, and incognito tabs never read regular profile cookies.
- With GStreamer 1.26.2, closing a window during playback startup or a seek may log shutdown warnings.
