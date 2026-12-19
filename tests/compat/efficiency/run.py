#!/usr/bin/env python3
"""Check presented pixels across tab switches and sample browser CPU and PSS."""
import argparse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import statistics
import subprocess
import sys
import tempfile
import threading
import time

from PIL import ImageGrab

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[1] / "tools"))
from memory import Browser, isolated_display, memory_kib, wait_until


class Site(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        data = b""
        if self.headers.get("Host") != self.server.host:
            return self.send_error(400)
        if self.path in self.server.paths:
            data = (HERE / "index.html").read_bytes()
        elif self.path in self.server.ready:
            self.server.ready[self.path].set()
        elif self.path == "/start":
            self.server.warm.set()
            if not self.server.release.wait(timeout=40):
                return self.send_error(503)
        elif self.path == "/done":
            self.server.done.set()
        elif self.path == "/failed":
            self.server.failed.set()
        else:
            return self.send_error(404)
        self.send_response(200)
        self.send_header("Content-Length", str(len(data)))
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        self.wfile.write(data)


def painted(tab, activity=None, resized=False):
    # Match an exact sequence of stripes, independent of toolbar height.
    screen = ImageGrab.grab(xdisplay=os.environ["DISPLAY"]).convert("RGB")
    x = screen.width // 2
    header = (tab * 16, 45, 194)
    for y in range(screen.height - 160):
        if screen.getpixel((x, y)) != header:
            continue
        if screen.getpixel((x, y + 39)) != header:
            return False
        if screen.getpixel((x, y - 1)) == (176, 34, 34):
            return False
        if screen.getpixel((x, y + 40)) != (45, 139, 219):
            return False
        if activity is None:
            return True
        footer = (100, 161, 59) if resized else (40, 199, 161)
        return (screen.getpixel((x, y + 100)) == activity and
                screen.getpixel((x, y + 140)) == footer)
    return False


def counters(pid):
    # Process-wide minflt, user time and system time. RUB runs in one process.
    stat = (Path("/proc") / str(pid) / "stat").read_bytes().rsplit(b") ", 1)[1].split()
    return int(stat[7]), int(stat[11]) + int(stat[12])


def check(browser, server):
    args, pid = browser.args, browser.process.pid

    def ready():
        if server.failed.is_set():
            raise AssertionError("A page could not set the expected DOM scroll offsets")
        return (browser.alive() and server.warm.is_set() and
                all(event.is_set() for event in server.ready.values()) and
                painted(args.tabs, (229, 144, 17)))

    def memory():
        # Anonymous resident pages exclude the large file-backed mappings that
        # can be shared with other test runs. Take both from one kernel sample.
        lines = (Path("/proc") / str(pid) / "smaps_rollup").read_text().splitlines()
        values = {name: int(kb) / 1024 for name, kb, _ in
                  (line.split() for line in lines if line.startswith(("Pss:", "Anonymous:")))}
        return values["Pss:"], values["Anonymous:"]

    def settled():
        samples = []
        # Give the asynchronous tab-close cleanup at least two 1 s ticks.
        for _ in range(5):
            time.sleep(0.5)
            samples.append(memory())
        return [round(statistics.median(group), 1) for group in zip(*samples[-3:])]

    wait_until(ready, "all page loads and the primary tab's scrolled pixels", timeout=35)
    if memory_kib(pid)[2] != 1:
        raise RuntimeError("Use RUB's default single-process mode")
    before_pss, before_anon = settled()
    faults, cpu = counters(pid)
    start = time.monotonic()
    server.release.set()
    samples = []
    while not server.done.wait(timeout=0.08):
        browser.alive()
        if time.monotonic() - start > 90:
            raise TimeoutError("The foreground animation did not complete")
        samples.append(memory())
    elapsed = time.monotonic() - start
    end_faults, end_cpu = counters(pid)
    samples.append(memory())
    final_color = (174, 63, 147)
    wait_until(lambda: browser.alive() and painted(args.tabs, final_color), "final frame")
    if args.tabs > 1:
        # The first view was hidden while its initial page and offsets arrived.
        for tab in (*range(1, args.tabs + 1), 1, args.tabs):
            browser.key(f"ctrl+{tab}")
            expected = final_color if tab == args.tabs else None
            wait_until(lambda: browser.alive() and painted(tab, expected), f"tab {tab} pixels")
    subprocess.run(["xdotool", "windowsize", "--sync", browser.window, "1037", "683"],
                   check=True, timeout=10)
    wait_until(lambda: browser.alive() and painted(args.tabs, final_color, resized=True), "resized tab")
    if args.tabs > 1:
        browser.close_tabs(args.tabs - 1)
        wait_until(lambda: browser.alive() and painted(1), "surviving tab")
    peak_pss, peak_anon = (round(max(group), 1) for group in zip(*samples))
    after_pss, after_anon = settled()
    return dict(software=args.software, tabs=args.tabs, scrollersPerBackgroundTab=args.scrollers,
                animationSteps=args.frames, cpuMs=round((end_cpu - cpu) * 1000 / os.sysconf("SC_CLK_TCK")),
                elapsedMs=round(1000 * elapsed), minorFaults=end_faults - faults,
                beforePssMiB=before_pss, sampledPeakPssMiB=peak_pss,
                afterResizeAndClosePssMiB=after_pss,
                beforeAnonMiB=before_anon, sampledPeakAnonMiB=peak_anon,
                afterResizeAndCloseAnonMiB=after_anon)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--software", action="store_true")
    parser.add_argument("--tabs", type=int, choices=range(1, 9), default=3)
    parser.add_argument("--scrollers", type=int, default=24)
    parser.add_argument("--frames", type=int, default=24)
    args = parser.parse_args()
    if not (1 <= args.scrollers <= 512 and 1 <= args.frames <= 600):
        parser.error("--scrollers must be 1–512 and --frames 1–600")
    args.binary = args.binary.resolve(strict=True)
    isolated_display(parser)
    with ThreadingHTTPServer(("127.0.0.1", 0), Site) as server, tempfile.TemporaryDirectory() as tmp:
        server.host = f"127.0.0.1:{server.server_port}"
        server.paths = [f"/{i}/{args.scrollers}/0" for i in range(1, args.tabs)]
        server.paths.append(f"/{args.tabs}/1/{args.frames}")
        server.ready = {f"/ready/{i}": threading.Event() for i in range(1, args.tabs + 1)}
        server.warm, server.release = threading.Event(), threading.Event()
        server.done, server.failed = threading.Event(), threading.Event()
        browser = Browser(args, Path(tmp), None)
        browser.env.update(GST_AUDIO_SINK="fakesink", RUB_MUTE_AUDIO="1", GSETTINGS_BACKEND="memory")
        worker = threading.Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            with browser.running(*(f"http://{server.host}{path}" for path in server.paths)):
                result = check(browser, server)
        finally:
            server.release.set()
            server.shutdown()
            worker.join()
    print(json.dumps(result))


if __name__ == "__main__":
    main()
