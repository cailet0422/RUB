#!/usr/bin/env bash
set -euo pipefail
outdir="${1:?Pass the directory for the six MP4 files}"
mkdir -p -- "$outdir"
cd -- "$outdir"
vvencapp="${VVENCAPP:-vvencapp}"
for spec in 1920x1080:30 3840x2160:24; do
  size="${spec%:*}"
  fps="${spec#*:}"
  duration=2
  frames=$((fps * duration))

  ff=(ffmpeg -nostdin -hide_banner -loglevel error -n -filter_threads 1)
  pattern=(-f lavfi -i "testsrc2=size=$size:rate=$fps:duration=$duration,format=yuv420p10le")
  tone=(-f lavfi -i "sine=frequency=512:duration=$duration:sample_rate=48000")
  end=(-c:a aac -b:a 64k -movflags +faststart)
  echo "Generating $size $fps fps"
  if [[ ! -s "$size-av01.mp4" ]]; then
    "${ff[@]}" "${pattern[@]}" "${tone[@]}" -c:v libsvtav1 -svtav1-params "lp=3" -preset 12 -crf 46 "${end[@]}" "$size-av01.mp4"
  fi
  if [[ ! -s "$size-hvc1.mp4" ]]; then
    "${ff[@]}" "${pattern[@]}" "${tone[@]}" -c:v libx265 -x265-params "log-level=error:pools=none:frame-threads=2:info=0" -preset ultrafast -crf 34 -tag:v hvc1 "${end[@]}" "$size-hvc1.mp4"
  fi
  if [[ ! -s "$size-vvc1.mp4" ]]; then
    # Keep the encoder bitstream private to this invocation.
    raw=$(mktemp -d)
    trap 'rm -f -- "$raw/test.266"; rmdir -- "$raw"' EXIT
    "${ff[@]}" "${pattern[@]}" -f rawvideo - | "$vvencapp" -i - -c yuv420_10 -s "$size" -r "$fps" -f "$frames" --preset faster --threads 3 -q 40 --intraperiod 1 -o "$raw/test.266"
    "${ff[@]}" -framerate "$fps" -i "$raw/test.266" "${tone[@]}" -c:v copy -bsf:v 'setts=ts=N*DURATION' -tag:v vvc1 "${end[@]}" "$size-vvc1.mp4"
    rm -f -- "$raw/test.266"
    rmdir -- "$raw"
    trap - EXIT
  fi
  for file in "$size"-{av01,hvc1,vvc1}.mp4; do
      ffprobe -v error -select_streams v -show_entries stream=codec_name,profile,codec_tag_string,width,height,pix_fmt,duration,nb_frames -of csv=p=0 "$file"
  done

done
