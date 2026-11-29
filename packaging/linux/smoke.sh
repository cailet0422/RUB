#!/usr/bin/env bash
# CI smoke test under Xvfb: drives RUB with xdotool and saves screenshots to shots/.
set -x
B=./target/release/rub
shot() { sleep "${2:-2}"; import -window root "shots/$1.png"; }
key() { xdotool key --clearmodifiers "$@"; }

$B https://example.com > shots/rub.log 2>&1 &
PID=$!
sleep 14
WIN=$(xdotool search --sync --onlyvisible --name "RUB" | head -1)
xdotool windowactivate --sync "$WIN" || true
shot 1-start 1

# second launch hands its argument to the running window
$B rub://settings >> shots/rub.log 2>&1
shot 2-settings 5

# menu popup (the ⋮ button at the right end of the toolbar)
eval "$(xdotool getwindowgeometry --shell "$WIN")"
xdotool mousemove $((X + WIDTH - 24)) $((Y + 62)) click 1
shot 3-menu 2
key Escape

# new tab page
key ctrl+t
shot 4-newtab 4

# address bar suggestions
key ctrl+l
sleep 1
xdotool type --delay 60 "rust"
shot 5-suggest 3
key Escape

# a download (zip) goes to the organizer (opened through a second launch: typing a
# long URL with xdotool drops characters)
$B "https://github.com/cailet0422/RUB/archive/refs/heads/main.zip" >> shots/rub.log 2>&1
shot 6-download 15
# the download organizer popup (toolbar download button, third from the right)
xdotool mousemove $((X + WIDTH - 58)) $((Y + 62)) click 1
shot 7-downloads-popup 2
key Escape
# capture of the visible area (menu shortcut Ctrl+Shift+S opens region select; use the page action instead)
find "$RUB_DATA_DIR" "$HOME" -maxdepth 3 -name "*.zip" 2>/dev/null | tee shots/downloads.txt

# RUB's task manager (total of RUB + WebKit processes)
$B rub://task >> shots/rub.log 2>&1
shot 8-task 6

kill -0 $PID && echo RUNNING > shots/alive.txt
kill $PID || true
sleep 1
