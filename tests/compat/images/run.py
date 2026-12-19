#!/usr/bin/env python3
"""Compare scripted image checks and displayed X11 pixels using loopback fixtures."""
import argparse
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import sys
import threading
import time

from PIL import ImageGrab
from fixtures import BLUE, GREEN, RED, YELLOW, extra_avif, images

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from harness import isolated_display, launch, wait_until


class FixtureServer(ThreadingHTTPServer):
    # Dozens of independent image requests can start in one event-loop turn.
    request_queue_size = 128


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        if self.path not in self.server.files:
            self.send_error(404)
            return
        mime, content = self.server.files[self.path]
        self.send_response(200)
        self.send_header("Content-Type", mime)
        self.send_header("Content-Length", str(len(content)))
        if self.path.startswith("/allowed."):
            self.send_header("Access-Control-Allow-Origin", self.server.main_origin)
        if self.path == "/allowed.mask.png":
            self.server.mask_headers = {
                "origin": self.headers.get("Origin") == self.server.main_origin,
                "cookie": "mask_credentials=" in self.headers.get("Cookie", ""),
            }
        if self.path == "/":
            if self.server.mask_tests:
                self.send_header("Set-Cookie", "mask_credentials=present; SameSite=Lax; Path=/")
            local_images = "'self' data:" if self.server.mask_tests else "'self'"
            self.send_header("Content-Security-Policy", "default-src 'self'; script-src 'unsafe-inline'; "
                             f"style-src 'unsafe-inline'; img-src {local_images} {self.server.image_origin}")
        self.end_headers()
        self.wfile.write(content)

    def do_POST(self):
        length = self.headers.get("Content-Length", "")
        if (self.path != "/results" or self.headers.get("Origin") != self.server.origin
                or not length.isdigit() or len(length) > 6 or not 1 <= int(length) <= 131072):
            self.send_error(403)
            return
        report = json.loads(self.rfile.read(int(length)))
        self.send_response(204)
        self.end_headers()
        self.server.report = report


def origin(image):
    # Locate the marker relative to the window frame, without assuming the
    # height of browser chrome or that the window is at the display origin.
    raw = image.tobytes()
    idx = raw.find(bytes((29, 123, 206)) * 16 + bytes((218, 49, 141)) * 16)
    if idx < 0 or idx % 3:
        raise RuntimeError("X11 calibration pixels not found")
    return idx // 3 % image.width, idx // 3 // image.width


def screen():
    return ImageGrab.grab(xdisplay=os.environ["DISPLAY"]).convert("RGB")


def near(a, b):
    return all(abs(x - y) <= 8 for x, y in zip(a, b))


def check_screen(browser, report, screenshot):
    if report["dpr"] != 1:
        raise RuntimeError("Display samples require CSS pixels at DPR 1")
    time.sleep(.4)
    image = screen()
    if screenshot:
        image.save(screenshot)
    anchor = origin(image)
    positions = report.pop("positions")
    cases = report["cases"]

    def sample(name, u, v):
        left, top, width, height = positions[name]
        return image.getpixel((round(anchor[0] + left + u * width), round(anchor[1] + top + v * height)))

    points = [(.25, .25), (.75, .25), (.25, .75), (.75, .75)]
    black = (9, 11, 13)
    displayed = [
        ("normal", points, [RED, GREEN, BLUE, YELLOW]),
        ("contain", [(.25, .1), (.25, .35), (.75, .65), (.75, .9)], [black, RED, YELLOW, black]),
        ("left", points, [RED, RED, BLUE, BLUE]),
        ("right", points, [GREEN, GREEN, YELLOW, YELLOW]),
        ("invert", [points[0]], [(31, 223, 191)]),
        ("gray", [points[0]], [(75, 75, 75)]),
        ("svg", points, [RED, GREEN, BLUE, YELLOW]),
        ("meet", [(.25, .1), (.25, .35), (.75, .65), (.75, .9)], [black, RED, YELLOW, black]),
        ("slice", points, [GREEN, GREEN, YELLOW, YELLOW]),
        ("bottom", [(.25, .1), (.25, .35), (.25, .60), (.75, .90)], [black, black, RED, YELLOW]),
        ("blend-svg", [points[0]], [(125, 38, 23)]),
        ("blend", [points[0]], [(125, 38, 23)]),
        ("image-set", points, [RED, GREEN, BLUE, YELLOW]),
        ("orient", points, [BLUE, RED, YELLOW, GREEN]),
        ("avif", points, [RED, GREEN, BLUE, YELLOW]),
        ("use", [points[0], points[1]], [black, GREEN]),
        ("filtered", [points[0]], [(0, 255, 0)]),
    ]
    if "length-preview" in positions:
        displayed.append(("length-preview", points, [RED, GREEN, RED, GREEN]))
    if "gradient-inline-linear" in positions:
        for source in ("inline", "css", "url"):
            bg = black if source == "inline" else (255, 255, 255)
            mix = tuple(round((a + b) / 2) for a, b in zip(bg, RED))
            displayed.extend([
                ("gradient-" + source + "-linear", [(.1, .5), (.5, .5), (.9, .5)], [RED, mix, bg]),
                ("gradient-" + source + "-radial", [(.5, .5), (.75, .5), (.96, .5)], [RED, mix, bg]),
            ])
        white = (255, 255, 255)
        displayed.extend([
            ("gradient-reverse", points, [white, RED, white, RED]),
            ("gradient-vertical", points, [RED, RED, white, white]),
            ("gradient-repeat", [(.125, .5), (.375, .5), (.625, .5), (.875, .5)], [RED, white, RED, white]),
            ("gradient-diagonal", [(.1, .1), (.9, .9)], [RED, white]),
            ("gradient-ellipse", [(.25, .5), (.25, .75), (.75, .5)], [RED, white, white]),
            ("gradient-oversized", points, [RED] * 4),
        ])
    if "ctm-preview" in positions:
        displayed.append(("ctm-preview", points, [black, GREEN, black, GREEN]))
    if "sprite-rect" in positions:
        displayed.extend([
            ("sprite-rect", points, [black, GREEN, black, GREEN]),
            ("sprite-xlink", points, [GREEN, black, GREEN, black]),
            ("sprite-nested", points, [black, GREEN, black, GREEN]),
            ("sprite-symbol", points, [GREEN, GREEN, black, black]),
            ("sprite-live", points, [GREEN] * 4),
            ("sprite-cycle", points, [GREEN] * 4),
        ])
    if "mask-png" in positions:
        report["observations"]["maskFragment"] = [sample("mask-fragment", x, y) for x, y in points]
        white = (255, 255, 255)
        left = [RED, white, RED, white]
        for name in ("png", "svg", "webkit", "allowed", "data", "variable"):
            displayed.append(("mask-" + name, points, left))
        displayed.extend([
            ("mask-partial", points, [(239, 143, 159)] * 4),
            ("mask-position", [(.25, .25), (.62, .75), (.88, .75)], [white, RED, white]),
            ("mask-contain", [(.25, .1), (.25, .5), (.75, .5), (.25, .9)], [white, RED, white, white]),
            ("mask-cover", points, [RED] * 4),
            ("mask-mirror", points, [white, RED, white, RED]),
            ("mask-error", points, [white] * 4),
            ("mask-oversized", points, [RED] * 4),
            ("mask-blocked", points, [white] * 4),
            ("mask-child", points, [GREEN, white, GREEN, white]),
            ("mask-pseudo", points, [GREEN, black, GREEN, black]),
        ])
    if "geometry-preview" in positions:
        displayed.append(("geometry-preview", [(.25, .25), (.5, .25), (.75, .25), (.5, .75)],
                          [GREEN, RED, GREEN, black]))
    if "shadow-preview" in positions:
        displayed.append(("shadow-preview", points, [RED, GREEN, RED, GREEN]))
    if "live-use" in positions:
        displayed.extend([
            ("live-use", points, [GREEN] * 4),
            ("live-child", points, [GREEN] * 4),
            ("live-root", points, [GREEN] * 4),
            ("live-fill", points, [GREEN] * 4),
            ("live-style", points, [GREEN] * 4),
            ("live-offset", points, [black, RED, black, RED]),
            ("live-gradient", [(.75, .5), (.95, .5)], [RED, GREEN]),
        ])
    for name, coords, expected in displayed:
        actual = [sample(name, x, y) for x, y in coords]
        cases.append(dict(id="display-" + name, ok=all(near(a, e) for a, e in zip(actual, expected)),
                          actual=actual, expected=expected))

    observed = {key: set() for key in ("gif", "apng", "webp")}
    for _ in range(16):
        browser.alive()
        image = screen()
        for key in observed:
            observed[key].add(sample(key, .5, .5))
        time.sleep(.11)
    for key, colors in observed.items():
        expected = [RED, GREEN]
        ok = all(any(near(c, ref) for c in colors) for ref in expected)
        cases.append(dict(id="animate-" + key, ok=ok, actual=sorted(colors), expected=expected))


@contextmanager
def serve(files):
    with FixtureServer(("127.0.0.1", 0), Handler) as server:
        server.origin = f"http://127.0.0.1:{server.server_port}"
        server.files = files
        server.report = None
        worker = threading.Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            yield server
        finally:
            server.shutdown()
            worker.join()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--chromium", action="store_true")
    parser.add_argument("--json", type=Path)
    parser.add_argument("--mask-gradients", action="store_true",
                        help="Compare inline SVG, SVG URL and CSS linear and radial masks")
    parser.add_argument("--css-masks", action="store_true",
                        help="Check alpha masking with CSS and CORS")
    parser.add_argument("--svg-coordinates", action="store_true",
                        help="Check SVG matrices, nested viewports and screen-space points")
    parser.add_argument("--svg-sprites", action="store_true",
                        help="Check same-document SVG sprites, live references and cycles")
    parser.add_argument("--svg-bbox", action="store_true",
                        help="Check local SVG bounding boxes, mutations and cyclic references")
    parser.add_argument("--svg-lengths", action="store_true",
                        help="Check SVG length wrapper identity, unit conversion and mutation")
    parser.add_argument("--svg-geometry", action="store_true",
                        help="Check path lengths, distance sampling and visible SVG markers")
    parser.add_argument("--canvas-shadows", action="store_true",
                        help="Check shadow color, opacity, clipping, blur and source preservation")
    parser.add_argument("--svg-dom", action="store_true",
                        help="Exercise live SVG attributes, DOM mutation and repaint")
    parser.add_argument("--extended-avif", type=Path, metavar="FFMPEG",
                        help="Generate additional AVIF cases using this FFmpeg executable")
    parser.add_argument("--screenshot", type=Path)
    args = parser.parse_args()
    isolated_display(parser)
    files = images()
    extra = extra_avif(files, args.extended_avif.resolve(strict=True)) if args.extended_avif else []
    remote = {}
    for ext in ("png", "svg", "avif"):
        remote["/quad." + ext] = remote["/allowed." + ext] = files["/quad." + ext]
    remote["/mask.png"] = remote["/allowed.mask.png"] = files["/mask.png"]
    with serve(files) as server, serve(remote) as other:
        other.main_origin = server.origin
        server.image_origin = other.origin
        server.mask_tests = args.css_masks or args.mask_gradients
        other.mask_headers = None
        page = (HERE / "index.html").read_text(encoding="utf-8")
        page = page.replace("/*extended-avif*/ []", json.dumps(extra))
        if args.mask_gradients:
            script = (HERE / "mask-gradients.js").read_text(encoding="utf-8")
            page = page.replace("/*mask-gradient-checks*/", script)
        if args.css_masks:
            page = page.replace("/*mask-checks*/", (HERE / "masks.js").read_text(encoding="utf-8"))
        if args.svg_coordinates:
            page = page.replace("/*coordinate-checks*/", (HERE / "coordinates.js").read_text(encoding="utf-8"))
        if args.svg_sprites:
            page = page.replace("/*sprite-checks*/", (HERE / "sprites.js").read_text(encoding="utf-8"))
        if args.svg_bbox:
            page = page.replace("/*bbox-checks*/", (HERE / "bbox.js").read_text(encoding="utf-8"))
        if args.svg_lengths:
            page = page.replace("/*length-checks*/", (HERE / "lengths.js").read_text(encoding="utf-8"))
        if args.svg_geometry:
            page = page.replace("/*geometry-checks*/", (HERE / "geometry.js").read_text(encoding="utf-8"))
        if args.canvas_shadows:
            page = page.replace("/*shadow-checks*/", (HERE / "shadow-checks.js").read_text(encoding="utf-8"))
        if args.svg_dom:
            page = page.replace("/*svg-dom-checks*/", (HERE / "svg-dom.js").read_text(encoding="utf-8"))
        files["/"] = ("text/html; charset=utf-8", page.replace("__OTHER_ORIGIN__", other.origin).encode())
        with launch(args.binary, server.origin + "/", chromium=args.chromium) as browser:
            report = wait_until(lambda: browser.alive() and server.report, "script results", timeout=36)
            if "error" in report:
                raise RuntimeError(report["error"])
            check_screen(browser, report, args.screenshot)
            if args.css_masks:
                expected = {"origin": True, "cookie": False}
                report["cases"].append(dict(id="request-mask-anonymous",
                                            ok=other.mask_headers == expected,
                                            actual=other.mask_headers, expected=expected))
    report["binary"] = str(args.binary)
    report["passed"] = sum(entry["ok"] for entry in report["cases"])
    report["failed"] = len(report["cases"]) - report["passed"]
    for entry in report["cases"]:
        if entry["id"].startswith("request-"):
            entry["kind"] = "request"
        elif entry["id"].startswith(("display-", "animate-")):
            entry["kind"] = "display"
        else:
            entry["kind"] = "script"
        if not entry["ok"]:
            print("FAIL", entry["id"], entry["actual"], file=sys.stderr)
    print(f'Images: {report["passed"]} passed, {report["failed"]} failed', file=sys.stderr)
    output = json.dumps(report, indent=2) + "\n"
    if args.json:
        args.json.write_text(output, encoding="utf-8")
    else:
        print(output, end="")
    return int(bool(report["failed"]))


if __name__ == "__main__":
    sys.exit(main())
