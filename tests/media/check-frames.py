#!/usr/bin/env python3
"""Check video pixels on a private X11 desktop and in an off-screen canvas.

Usage: python3 -B tests/media/check-frames.py target/debug/rub
Requires Linux, xvfb-run, xauth, xdotool, Pillow with XCB, FFmpeg with libx264
and a RUB build with H.264 playback and VideoPlaybackQuality support.
"""
import argparse
import base64
from http.server import ThreadingHTTPServer
import os
from pathlib import Path
import queue
import runpy
import shutil
import subprocess
import tempfile
import threading

HERE = Path(__file__).resolve().parent
harness = runpy.run_path(str(HERE.parent / "tools" / "memory.py"))
media_handler = runpy.run_path(str(HERE / "highres" / "run.py"))["handler"]
COLORS = dict(red="df2424", green="24dc24", blue="2248dd", yellow="e7de19",
              purple="cb22cf", cyan="23ccdc")
STEPS = [
    ("poster", "purple"), ("first", "red"), ("stalled", "green"),
    ("paused-seek", "blue"), ("detached", "green"), ("reinserted", "green"),
    ("hide", None), ("reveal", "blue"), ("last-seek", "yellow"),
    ("ended", "yellow"), ("resized", "cyan"), ("done", None),
]


def fixtures(directory):
    """Build seekable clips with known colors and integral frame counts."""
    def generate(filters, *output):
        subprocess.run([
            "ffmpeg", "-nostdin", "-v", "error", "-filter_threads", "1",
            "-f", "lavfi", "-i", filters, "-threads", "2", *output,
        ], check=True, timeout=30)

    def clip(name, size, segments):
        filters = [f"color=c=0x{COLORS[color]}:s={size}:r=24:d={seconds}[v{i}]"
                   for i, (color, seconds) in enumerate(segments)]
        inputs = "".join(f"[v{i}]" for i in range(len(segments)))
        filters.append(f"{inputs}concat=n={len(segments)}:v=1:a=0")
        generate(";".join(filters), "-c:v", "libx264", "-preset", "ultrafast",
                 "-g", "8", "-bf", "0", "-movflags", "+faststart", directory / name)

    # Leave headroom for a busy machine to resume the script and pause on green.
    clip("four.mp4", "320x180", [("red", 1.25), ("green", 2.25), ("blue", 1), ("yellow", 1.5)])
    clip("large.mp4", "640x360", [("cyan", 3)])
    poster = directory / "poster.png"
    generate(f"color=c=0x{COLORS['purple']}:s=320x180:d=0.2", "-frames:v", "1", poster)
    page = Path(__file__).with_suffix(".html").read_bytes()
    page = page.replace(b"POSTER_DATA", base64.b64encode(poster.read_bytes()))
    return {name: directory / name for name in ("four.mp4", "large.mp4")}, page


class Reports:
    """Hold the page at each checkpoint while the main thread inspects Xvfb."""
    def __init__(self):
        self.pending = queue.Queue()

    def put(self, data):
        ready = threading.Event()
        self.pending.put((data, ready))
        if not ready.wait(20):
            raise TimeoutError("No acknowledgment of video checkpoint")


def matches(pixel, rgb):
    # Allow for YUV quantization and different software color converters.
    return len(pixel) >= 3 and all(abs(a - b) < 45 for a, b in zip(pixel, rgb))


def screen(browser, color, visible=True):
    from PIL import ImageGrab
    rgb = bytes.fromhex(COLORS[color])

    def correct_area():
        browser.alive()
        # A 512x288 video covers about 1024 points on a 12-pixel grid.
        # Requiring half its area avoids matches on incidental UI elements.
        image = ImageGrab.grab(xdisplay=os.environ["DISPLAY"])
        pixels = image.load()
        count = sum(matches(pixels[x, y], rgb)
                    for x in range(0, image.width, 12)
                    for y in range(0, image.height, 12))
        return count >= 512 if visible else count < 120

    harness["wait_until"](correct_area, f"{color} visible={visible} in Xvfb", timeout=6)


def check(browser, events):
    previous = (0, 0)
    resizes = 0
    for stage, color in STEPS:
        try:
            data, ready = events.pending.get(timeout=30)
        except queue.Empty as exc:
            browser.alive()
            raise TimeoutError(f"Missing video checkpoint {stage}") from exc
        try:
            if data.get("stage") != stage:
                raise RuntimeError(f"Expected {stage}, got {data!r}")
            if stage == "done":
                break
            if stage == "hide":
                browser.key("ctrl+t")
                screen(browser, "green", visible=False)
                continue
            if stage == "reveal":
                browser.key("ctrl+w")
            if stage == "detached":
                screen(browser, "blue", visible=False)
            else:
                screen(browser, color)
            if stage == "poster":
                continue

            print(stage, data["at"], data["frames"], "frames,", data["dropped"], "dropped", flush=True)
            rgb = bytes.fromhex(COLORS[color])
            if not matches(data["pixel"], rgb) or not data["paused"]:
                raise RuntimeError(f"Expected a paused {color} frame, got {data!r}")
            if data["size"] != ([640, 360] if stage == "resized" else [320, 180]):
                raise RuntimeError(f"Wrong intrinsic dimensions: {data!r}")
            if stage == "resized" and data["resizes"] <= resizes:
                raise RuntimeError("No resize event after replacing the source")
            resizes = data["resizes"]
            if stage == "ended":
                for snapshot in (data["endpoint"], data):
                    if not (snapshot and snapshot["paused"] and snapshot["ended"]
                            and snapshot["at"] == snapshot["duration"] == 6
                            and matches(snapshot["pixel"], rgb)):
                        raise RuntimeError(f"Lost the final frame or EOS state: {data!r}")
            counts = data["frames"], data["dropped"]
            if not 0 <= counts[1] <= counts[0] or (stage == "ended" and not counts[0]):
                raise RuntimeError(f"Invalid playback counters: {data!r}")
            if stage != "resized" and any(a < b for a, b in zip(counts, previous)):
                raise RuntimeError(f"Playback counters regressed from {previous}: {data!r}")
            previous = counts
        finally:
            ready.set()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.set_defaults(software=False)
    args = parser.parse_args()
    args.binary = args.binary.resolve(strict=True)
    if not shutil.which("ffmpeg"):
        parser.error("FFmpeg with libx264 is required")
    try:
        from PIL import features
    except ImportError:
        parser.error("Pillow is required")
    if not features.check_feature("xcb"):
        parser.error("Pillow with XCB support is required")
    harness["isolated_display"](parser)
    with tempfile.TemporaryDirectory(prefix="rub-frames-") as tmp:
        clips, page = fixtures(Path(tmp))
        events = Reports()
        profile = Path(tmp) / "profile"
        profile.mkdir(mode=0o700)
        browser = harness["Browser"](args, profile, None)
        browser.env.update(GST_AUDIO_SINK="fakesink", RUB_MUTE_AUDIO="1")
        handler = media_handler(clips, events, page)
        with ThreadingHTTPServer(("127.0.0.1", 0), handler) as server:
            server.origin = f"http://127.0.0.1:{server.server_port}"
            thread = threading.Thread(target=server.serve_forever, daemon=True)
            thread.start()
            try:
                with browser.running(server.origin + "/"):
                    check(browser, events)
                print("Passed video presentation, seeks, tab restore, canvas, EOS and resize")
            finally:
                server.shutdown()
                thread.join()


if __name__ == "__main__":
    main()
