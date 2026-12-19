#!/usr/bin/env bash
# Regenerate the bundled, synthetic 160x96, 12-frame test clips locally.
# Tools used for the checked-in samples: FFmpeg 7.1.5 and VVenC 1.14.0.
set -euo pipefail
cd "$(dirname "$0")"
mkdir -p fixtures
work=$(mktemp -d)
trap 'rm -f -- "$work"/pattern.yuv "$work"/pattern.266; rmdir "$work"' EXIT
encode=(ffmpeg -nostdin -hide_banner -loglevel error -y)
input=(-f rawvideo -video_size 160x96 -framerate 8 -pixel_format yuv420p -i "$work/pattern.yuv")
tone=(-f lavfi -i "sine=frequency=440:duration=1.5:sample_rate=48000")

"${encode[@]}" -f lavfi -i testsrc2=size=160x96:rate=8:duration=1.5 \
    -pix_fmt yuv420p -f rawvideo "$work/pattern.yuv"
"${encode[@]}" "${input[@]}" -c:v libaom-av1 -cpu-used 8 -threads 1 -crf 40 -b:v 0 fixtures/av1.webm
"${encode[@]}" -i fixtures/av1.webm -c copy -movflags +faststart fixtures/av1.mp4
"${encode[@]}" "${input[@]}" -c:v libx265 -preset veryfast -crf 32 \
    -x265-params log-level=error:pools=none:frame-threads=1:info=0 -tag:v hvc1 -movflags +faststart fixtures/hvc1.mp4
"${encode[@]}" -i fixtures/hvc1.mp4 -c copy -tag:v hev1 -movflags +faststart fixtures/hev1.mp4

# WebCodecs Main10 samples retain their av1C and hvcC configuration records.
pattern=(-f lavfi -i testsrc2=size=160x96:rate=8:duration=1.5 -pix_fmt yuv420p10le)
"${encode[@]}" "${pattern[@]}" -c:v libaom-av1 -cpu-used 8 -threads 1 -crf 40 -b:v 0 \
    -movflags +faststart fixtures/av1p10.mp4
"${encode[@]}" "${pattern[@]}" -c:v libx265 -preset veryfast -crf 32 \
    -x265-params log-level=error:pools=none:frame-threads=1:info=0 -tag:v hvc1 -movflags +faststart fixtures/hevc10.mp4

# All-intra frames allow assigning exact 8 fps timestamps when muxing the raw stream.
vvencapp -i "$work/pattern.yuv" -s 160x96 -r 8 --preset faster --threads 1 -q 40 \
    --intraperiod 1 -o "$work/pattern.266"
for tag in vvc1 vvi1; do
    "${encode[@]}" -framerate 8 -i "$work/pattern.266" -c:v copy \
        -bsf:v 'setts=ts=N*DURATION' -tag:v "$tag" -movflags +faststart "fixtures/$tag.mp4"
done

"${encode[@]}" "${input[@]}" "${tone[@]}" -c:v libx264 -profile:v baseline -level:v 3.0 \
    -threads 1 -crf 32 -c:a aac -b:a 32k -movflags +faststart fixtures/avc1.mp4
"${encode[@]}" "${input[@]}" "${tone[@]}" -c:v libvpx-vp9 -threads 1 -crf 40 -b:v 0 \
    -c:a libopus -b:a 32k fixtures/vp9.webm

# Exercise audio-only demuxing as well as multiplexed audio/video.
"${encode[@]}" -i fixtures/avc1.mp4 -map 0:a -c copy -movflags +faststart fixtures/aac.m4a
"${encode[@]}" -i fixtures/vp9.webm -map 0:a -c copy fixtures/opus.ogg
"${encode[@]}" "${tone[@]}" -ar 16000 -c:a libvorbis -q:a 1 fixtures/vorbis.ogg
"${encode[@]}" "${tone[@]}" -ar 16000 -c:a libmp3lame -b:a 32k fixtures/tone.mp3
"${encode[@]}" "${tone[@]}" -ar 16000 -c:a flac -metadata_header_padding 0 fixtures/tone.flac

# Refresh the exact MP4 sample offsets and checksums for the packaged smoke test.
python3 -B records.py --refresh
