#!/usr/bin/env python3
"""Measure anonymous resident memory across three Canvas FontFace tabs."""
import argparse
from http.server import ThreadingHTTPServer
import json
from pathlib import Path
import statistics
import subprocess
import sys
import threading
import time

from canvas import Site

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from harness import isolated_display, launch, wait_until


class FontSite(Site):
    def do_GET(self):
        if self.headers.get("Host") != self.server.host:
            return self.send_error(400)
        if self.path == "/" or self.path.startswith("/fonts?"):
            data = (HERE / "font_memory.html").read_bytes()
            mime = "text/html; charset=utf-8"
        elif self.path == "/font.ttf":
            data = self.server.font
            mime = "font/ttf"
        else:
            return self.send_error(404)
        self.send_response(200)
        self.send_header("Content-Type", mime)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


def sample(browser):
    rollup = Path("/proc") / str(browser.process.pid) / "smaps_rollup"
    samples = []
    for _ in range(5):
        time.sleep(0.5)
        browser.alive()
        lines = rollup.read_text().splitlines()
        kb = next(int(line.split()[1]) for line in lines if line.startswith("Anonymous:"))
        samples.append(kb / 1024)
    return round(statistics.median(samples[-3:]), 1)


def check(browser, server, draw):
    def report():
        result = wait_until(lambda: browser.alive() and server.result, "font test result")
        if "error" in result:
            raise RuntimeError(result["error"])
        return result

    def closed_count():
        browser.alive()
        try:
            return len(json.loads((browser.profile / "recently-closed.json").read_text()))
        except (FileNotFoundError, json.JSONDecodeError):
            return 0

    if not report().get("ready"):
        raise RuntimeError("Expected the warm-up page to load first")
    before = sample(browser)
    sums = []
    for i in range(1, 4):
        server.result = None
        url = f"{server.origin}/fonts?round={i}&draw={int(draw)}"
        browser.check_binary()
        subprocess.run([browser.args.binary, url], env=browser.env,
                       check=True, stdout=subprocess.DEVNULL, timeout=20)
        result = report()
        widths = result["widths"]
        sums.append(result["sum"])
        if (result["round"] != i or len(widths) != 16 or len(set(widths)) != 1 or
                widths[0] <= 0 or bool(sums[-1]) != draw or len(set(sums)) > 1):
            raise AssertionError(result)
        active = sample(browser)
        browser.key("ctrl+w")
        wait_until(lambda: closed_count() == i, f"closing tab {i}")
        closed = sample(browser)
        print(json.dumps(dict(round=i, draw=draw, checksum=sums[-1], beforeAnonMiB=before,
                              activeAnonMiB=active, closedAnonMiB=closed,
                              retainedAnonMiB=round(closed - before, 1))), flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--measure-only", action="store_true", help="skip fillText and strokeText")
    args = parser.parse_args()
    isolated_display(parser)
    with ThreadingHTTPServer(("127.0.0.1", 0), FontSite) as server:
        server.host = f"127.0.0.1:{server.server_port}"
        server.origin = f"http://{server.host}"
        server.font = Path("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf").read_bytes()
        server.result = None
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            with launch(args.binary, server.origin + "/") as browser:
                check(browser, server, not args.measure_only)
        finally:
            server.shutdown()
            thread.join()


if __name__ == "__main__":
    main()
