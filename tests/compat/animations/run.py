#!/usr/bin/env python3
"""Exercise native CSS/Web Animations and compare X11 pixels to CSS geometry."""
import argparse
import http.server
import json
import os
from pathlib import Path
import sys
import threading
import time

from PIL import ImageGrab

sys.dont_write_bytecode = True
HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from harness import isolated_display, launch, wait_until


ACCENTS = {5: (183, 17, 77), 6: (10, 90, 30), 7: (104, 22, 166)}


def rendered_position(phase, components):
    """Find the colored track origin and the painted block, independent of window chrome."""
    image = ImageGrab.grab(xdisplay=os.environ["DISPLAY"]).convert("RGB")
    marker, paint = (21 + phase, 37, 199), (197, 41, 23)
    for y in range(0, image.height, 8):
        row = image.crop((0, y, image.width, y + 1))
        data = list(row.get_flattened_data() if hasattr(row, "get_flattened_data") else row.getdata())
        if marker not in data:
            continue
        x = data.index(marker)
        if data[x:x + 16] != [marker] * 16:
            continue
        if not components and phase in (8, 9):
            return list(data[x + 32])
        if not components and phase in ACCENTS:
            # Read all four native controls relative to the fresh frame marker.
            top = y
            while top and image.getpixel((x, top - 1)) == marker:
                top -= 1
            x += 16
            painted = []
            for left, right in [(0, 32), (32, 64), (64, 176), (176, 320)]:
                part = image.crop((x + left, top, x + right, top + 48))
                colors = dict((color, count) for count, color in part.getcolors(8000))
                painted.append(colors.get(ACCENTS[phase], 0) >= 4)
            return painted
        offsets = [i for i, rgb in enumerate(data[x + 16:x + 336]) if rgb == paint]
        return [offsets[0], len(offsets)] if offsets else "missing block"
    return "missing marker"


class Site(http.server.BaseHTTPRequestHandler):
    def answer(self, mime, body):
        self.send_response(200)
        self.send_header("Content-Type", mime)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *args):
        pass

    def do_GET(self):
        if self.path == "/":
            page = "components.html" if self.server.components else "probe.html"
            return self.answer("text/html; charset=utf-8", (HERE / page).read_bytes())
        if self.path == "/activate" and self.server.components:
            if not self.server.ready.wait(timeout=20):
                return self.send_error(503)
            # This runs only on the test's private Xvfb display. No key
            # names, URLs or arbitrary commands come from page content.
            self.server.browser.key("space")
            return self.answer("text/plain", b"ok")
        if self.path in {f"/frame/{n}" for n in range(1, 14)}:
            # Wait for the *marker*, never for an expected test result.
            phase = int(self.path.rpartition("/")[-1])
            deadline = time.monotonic() + 8
            while True:
                position = rendered_position(phase, self.server.components)
                if position != "missing marker" or time.monotonic() >= deadline:
                    return self.answer("application/json", json.dumps(position).encode())
                time.sleep(.05)
        self.send_error(404)

    def do_POST(self):
        length = int(self.headers.get("Content-Length", 0))
        if self.path != "/results" or not 0 < length <= 256_000:
            return self.send_error(400)
        self.server.cases = json.loads(self.rfile.read(length))
        self.answer("text/plain", b"ok")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--chromium", action="store_true")
    parser.add_argument("--components", action="store_true", help="exercise keyboard-operated CSS UI")
    parser.add_argument("--json", type=Path)
    args = parser.parse_args()
    isolated_display(parser)
    with http.server.ThreadingHTTPServer(("127.0.0.1", 0), Site) as server:
        server.cases = None
        server.components = args.components
        server.ready = threading.Event()
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            url = f"http://127.0.0.1:{server.server_port}/"
            with launch(args.binary, url, chromium=args.chromium) as browser:
                server.browser = browser
                server.ready.set()
                cases = wait_until(lambda: browser.alive() and server.cases, "animation probes", timeout=75)
        finally:
            server.shutdown()
    failed = [case for case in cases if not case["ok"]]
    if args.json:
        args.json.write_text(json.dumps(dict(cases=cases, passed=len(cases) - len(failed),
                                             failed=len(failed)), indent=2) + "\n")
    for case in failed:
        print(json.dumps(case))
    print(f"{len(cases) - len(failed)}/{len(cases)} passed, {len(failed)} failed")
    return int(bool(failed))


if __name__ == "__main__":
    sys.exit(main())
