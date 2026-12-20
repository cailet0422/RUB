#!/usr/bin/env bash
# Only localhost, temporary profiles and dedicated virtual X11 displays.
set -euo pipefail
cd "$(dirname "$0")/../.."
binary="${1:-${CARGO_TARGET_DIR:-target}/release/rub}"
test -x "$binary"
export LIBGL_ALWAYS_SOFTWARE=1 GSETTINGS_BACKEND=memory RUB_MUTE_AUDIO=1
export GST_AUDIO_SINK=fakesink
# Exercise a real Vulkan adapter via Mesa's CPU implementation in CI.
for icd in /usr/share/vulkan/icd.d/lvp_icd*.json; do
  if [[ -f "$icd" && -z ${VK_DRIVER_FILES:-} ]]; then export VK_DRIVER_FILES="$icd"; fi
done
if readelf -d "$binary" | grep -Ei 'NEEDED.*(webkit2gtk|javascriptcoregtk|webview2)'; then
  echo "Unexpected system webview linkage" >&2
  exit 1
fi
node tests/update-ui.cjs
node tests/tab-sleep.cjs
node tests/youtube-adblock.cjs
node tests/tools/sleep.cjs
node --test tests/extensions/*.cjs
python3 -B tests/tools/test_memory.py
# Exercise the user's fonts and a private Fontconfig setup without CJK.
# This changes the test process only. The ambient system font list stays intact.
for charset in UTF-8 EUC-KR; do
  python3 -B tests/compat/hangul.py "$binary" --encoding "$charset"
  FONTCONFIG_FILE="$PWD/tests/compat/hangul-minimal.conf" \
    python3 -B tests/compat/hangul.py "$binary" --encoding "$charset"
done
compat_args=()
if [[ -n ${RUB_COMPAT_REPORT_DIR:-} ]]; then
  compat_args+=(--full --out "$RUB_COMPAT_REPORT_DIR")
fi
python3 -B tests/compat/check.py "$binary" "${compat_args[@]}"
media_args=()
if [[ ${RUB_EXPECT_VVDEC:-0} == 1 ]]; then media_args+=(--expect-vvdec); fi
python3 -B packaging/media/verify_runtime.py "$binary" "${media_args[@]}"
xvfb-run -a -s "-screen 0 1400x900x24" python3 -B tests/platform/packaged.py "$binary"
python3 -B tests/media/check-frames.py "$binary"
python3 -B tests/extensions/integration.py "$binary"
python3 -B tests/platform/smoke.py "$binary"
python3 -B tests/platform/viewer.py "$binary"
python3 -B tests/platform/cache.py "$binary"
python3 -B tests/platform/generated_downloads.py "$binary"
python3 -B tests/platform/keyboard.py "$binary"
python3 -B tests/platform/proxy.py "$binary"
python3 -B tests/platform/clipboard.py "$binary"
python3 -B tests/tools/history.py "$binary"
python3 -B tests/tools/memory.py --quick "$binary"
