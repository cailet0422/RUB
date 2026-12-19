#!/usr/bin/env python3
"""Check presented pixels and sample resources held by HTML and offscreen canvases."""
import argparse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
from queue import Queue
import sys
import threading
import time
from urllib.parse import parse_qs, unquote, urlsplit

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from harness import capture_window, check_capture, isolated_display, launch, wait_until


class Site(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        if self.headers.get("Host") != self.server.host:
            return self.send_error(400)
        url = urlsplit(self.path)
        body = b""
        if url.path == "/":
            body = (HERE / "canvas_memory.html").read_bytes()
        elif url.path.startswith("/sample/"):
            params = parse_qs(url.query)
            elapsed = dict(elapsedMs=round(float(params["ms"][0]), 2))
            if self.server.dashboard:
                elapsed["twoFramesMs"] = round(float(params["frames"][0]), 2)
            release = threading.Event()
            self.server.pending.put((url.path.removeprefix("/sample/"), elapsed, release))
            if not release.wait(timeout=35):
                return self.send_error(503)
        elif url.path == "/failure":
            self.server.pending.put((unquote(url.query), 0, None))
        else:
            return self.send_error(404)
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Cache-Control", "no-store")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


def painted(color, dashboard):
    screen = capture_window().convert("RGB")
    x = screen.width // 2
    header = (177, 59, 146)
    for y in range(screen.height - (392 if dashboard else 152)):
        if screen.getpixel((x, y)) == header and screen.getpixel((x, y + 31)) == header:
            if dashboard:
                return all(screen.getpixel(((2 * col + 1) * screen.width // 6, y + 77 + row * 90)) == color
                           for row in range(4) for col in range(3))
            return screen.getpixel((x, y + 92)) == color
    return False


def heap_rss(proc):
    # The named main heap excludes anonymous mmap allocations and allocator
    # arenas. Measure total anonymous residency separately.
    active = False
    total = 0
    with (proc / "smaps").open("rb") as smaps:
        for line in smaps:
            if line.rstrip().endswith(b"[heap]"):
                active = True
            elif active and line.startswith(b"Rss:"):
                total += int(line.split()[1])
                active = False
    return round(total / 1024, 1)


def resources(pid):
    proc = Path("/proc") / str(pid)
    values = {}
    for line in (proc / "smaps_rollup").read_text().splitlines():
        if line.startswith(("Pss:", "Rss:", "Anonymous:", "Private_Clean:", "Private_Dirty:")):
            name, amount, _ = line.split()
            values[name] = round(int(amount) / 1024, 1)
    status = (proc / "status").read_text().splitlines()
    high_water = next(int(line.split()[1]) for line in status if line.startswith("VmHWM:"))
    stat = (proc / "stat").read_bytes().rsplit(b") ", 1)[1].split()
    return dict(anonMiB=values["Anonymous:"], pssMiB=values["Pss:"], rssMiB=values["Rss:"],
                privateMiB=round(values["Private_Clean:"] + values["Private_Dirty:"], 1),
                heapRssMiB=heap_rss(proc),
                peakRssMiB=round(high_water / 1024, 1), threads=int(stat[17]),
                minorFaults=int(stat[7]),
                cpuMs=round((int(stat[11]) + int(stat[12])) * 1000 / os.sysconf("SC_CLK_TCK")))


def check(browser, server, dashboard):
    background = (22, 40, 59)
    red = (212, 53, 16)
    green = (21, 186, 119)
    phases = dict(before=background, blank=background, patch=background, draw=red,
                  clear=background, sparse=background, redraw=green, resize=background, final=red)
    if dashboard:
        phases = dict(before=background, present=red, read=red, partial=green,
                      repaint=(17, 91, 207), overlay=red, resize=background)
    results = {}
    for expected, color in phases.items():
        name, elapsed, release = server.pending.get(timeout=40)
        if release is None:
            raise AssertionError(name)
        try:
            if name != expected:
                raise AssertionError((name, expected))
            start = time.monotonic()
            wait_until(lambda: browser.alive() and painted(color, dashboard), f"canvas pixels after {name}")
            if dashboard:
                elapsed["visibleMs"] = round(elapsed["twoFramesMs"] + 1000 * (time.monotonic() - start), 2)
            results[name] = dict(elapsed, **resources(browser.process.pid))
        finally:
            release.set()
    return results


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--count", type=int, default=12)
    parser.add_argument("--chart", action="store_true", help="add 32 bars to each first full draw")
    parser.add_argument("--dashboard", action="store_true", help="keep twelve charts visible together")
    args = parser.parse_args()
    if args.dashboard and (args.count != 12 or args.chart):
        parser.error("--dashboard uses a fixed 3 × 4 grid and already includes charts")
    if not sys.platform.startswith("linux") or not 1 <= args.count <= 64:
        parser.error("Use Linux with 1 to 64 canvases")
    check_capture(parser)
    isolated_display(parser)
    with ThreadingHTTPServer(("127.0.0.1", 0), Site) as server:
        server.host = f"127.0.0.1:{server.server_port}"
        server.pending = Queue()
        server.dashboard = args.dashboard
        worker = threading.Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            url = f"http://{server.host}/?count={args.count}" + ("&chart" if args.chart else "")
            if args.dashboard:
                url += "&dashboard"
            with launch(args.binary, url) as browser:
                samples = check(browser, server, args.dashboard)
                print(json.dumps(dict(count=args.count, chart=args.chart, dashboard=args.dashboard,
                                      samples=samples)))
        finally:
            server.shutdown()
            worker.join()


if __name__ == "__main__":
    main()
