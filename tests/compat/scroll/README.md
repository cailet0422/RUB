# Scroll snap checks

From the repository root, run the fixture in a fresh Xvfb session with the same
dependencies as the other Linux compatibility checks. The runner uses the shared
loopback harness, a temporary profile, X11 wheel input, and Pillow with XCB.

```sh
python3 tests/compat/scroll/run.py target/debug/rub --json /tmp/rub-scroll.json
python3 tests/compat/scroll/run.py /usr/bin/chromium --chromium --json /tmp/chromium-scroll.json
```

The fixture checks CSS parsing, absolute and directional DOM scrolling,
mandatory and proximity snaps, logical padding and margin, transforms,
resnapping after layout, oversized areas, nested containers, visibility,
RTL and vertical writing, the root viewport, and a 2,048-item list.
An actual wheel detent must move the second panel into view. Its offset,
hit-test result and pixels are checked independently.

The default suite has 42 checks. Use `--extended` on either run for 70 checks,
including scroll and scrollend ordering after a target moves, changes to
writing mode at both automatic and fixed widths, focus among initially
aligned cards, conflicting two-axis targets and alignment inside oversized
areas. It also checks two horizontal cards in a vertical panel and a chain
of 32 alternating writing modes before and after resizing a child.

The pinned WPT runner can exercise the wider snap suite. Pass the matching WPT
checkout or the existing verified fixture database as `--root`.

```sh
python3 tests/compat/wpt/run.py target/debug/rub --root /path/to/wpt \
  --match '(css-scroll-snap/|snapped)' --batch-size 25 --json /tmp/snap-wpt.json
```
