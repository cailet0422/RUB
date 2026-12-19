#!/usr/bin/env python3
"""Check CSS scroll snap geometry, DOM scrolling, wheel input and presented pixels."""
import argparse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import queue
import subprocess
import sys
import threading

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from harness import isolated_display, launch, wait_until


class Site(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        if self.path != "/":
            return self.send_error(404)
        page = (HERE / "index.html").read_bytes()
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Cache-Control", "no-store")
        self.send_header("Content-Length", str(len(page)))
        self.end_headers()
        self.wfile.write(page)

    def do_POST(self):
        if self.path not in ("/ready", "/results") or self.headers.get("Origin") != self.server.origin:
            return self.send_error(403)
        size = self.headers.get("Content-Length", "")
        if not size.isdecimal() or not 0 < int(size) <= 65536:
            return self.send_error(413)
        try:
            data = json.loads(self.rfile.read(int(size)))
        except ValueError:
            return self.send_error(400)
        self.server.messages.put((self.path, data))
        self.send_response(204)
        self.end_headers()


def inspect(browser, messages):
    from PIL import ImageGrab

    def capture():
        browser.alive()
        return ImageGrab.grab(xdisplay=os.environ["DISPLAY"])

    def marker():
        image = capture()
        offset = image.tobytes().find(bytes.fromhex("f62ee0") * 32)
        if offset < 0 or offset % 3:
            return None
        y, x = divmod(offset // 3, image.width)
        return x, y

    path, data = messages.get(timeout=30)
    if path != "/ready":
        raise RuntimeError(data)
    x, y = wait_until(marker, "the wheel scroller")
    subprocess.run(["xdotool", "windowfocus", "--sync", browser.window, "mousemove",
                    "--sync", str(x + 70), str(y + 60), "click", "1", "click", "5"], check=True, timeout=5)
    path, cases = messages.get(timeout=30)
    if path != "/results" or not isinstance(cases, list) or not cases:
        raise RuntimeError(cases)
    screen = capture()
    actual = [bytes(screen.getpixel((x + 30, y + v))).hex() for v in (6, 148)]
    expected = ["20a96e", "20a96e"]
    cases.append(dict(id="wheel.paint", actual=actual, expected=expected, ok=actual == expected))
    return cases


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--chromium", action="store_true")
    parser.add_argument("--json", type=Path)
    parser.add_argument("--extended", action="store_true", help="also check resnap events and competing targets")
    args = parser.parse_args()
    isolated_display(parser)
    with ThreadingHTTPServer(("127.0.0.1", 0), Site) as server:
        server.origin = f"http://127.0.0.1:{server.server_port}"
        server.messages = queue.Queue()
        worker = threading.Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            url = server.origin + ("/#extended" if args.extended else "/")
            with launch(args.binary, url, chromium=args.chromium) as browser:
                cases = inspect(browser, server.messages)
        finally:
            server.shutdown()
            worker.join()
    failed = [row for row in cases if not row["ok"]]
    report = dict(binary=str(args.binary), cases=cases, passed=len(cases) - len(failed), failed=len(failed))
    if args.json:
        args.json.parent.mkdir(parents=True, exist_ok=True)
        args.json.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    for row in failed:
        print(row["id"], "expected", row["expected"], "observed", row["actual"])
    print(report["passed"], "passed,", report["failed"], "failed")
    return bool(failed)


if __name__ == "__main__":
    sys.exit(main())
