#!/usr/bin/env python3
"""Measure CSS layout, hit testing and the pixels presented by RUB or Chromium."""
import argparse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import queue
import sys
import threading
import time

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from harness import isolated_display, launch, capture_window, check_capture, pointer, resize_window

FILES = {"/": ("text/html", "index.html"), "/layout.js": ("text/javascript", "layout.js"),
         "/vertical.html": ("text/html", "vertical.html"), "/metrics.ttf": ("font/ttf", "metrics.ttf")}
BLUE, GREEN, RED, ORANGE, BG = "1569d4", "18b875", "c42255", "fc8626", "f0f2f6"
# Sample interiors far from antialiased edges. Each group is one visual assertion.
PIXELS = {
    "flex": [(40, 52, BLUE), (65, 52, BG), (105, 52, GREEN)],
    "grid": [(110, 96, RED), (40, 140, BLUE), (71, 140, BG), (125, 140, GREEN)],
    "subgrid": [(244, 354, BLUE), (270, 354, BG), (320, 354, ORANGE),
                (382, 354, BG), (413, 354, GREEN)],
    "overflow": [(222, 66, ORANGE), (260, 64, BLUE), (298, 62, BG)],
    "rounded": [(352, 66, RED), (321, 35, BG)],
    "clip-path": [(456, 66, GREEN), (428, 66, BG)],
    "sticky": [(65, 198, RED), (65, 233, ORANGE)],
    "stacking": [(254, 162, RED), (287, 182, BLUE)],
    "fixed-transform": [(238, 249, BLUE), (274, 249, GREEN), (215, 249, BG)],
    "css-zoom": [(360, 250, RED), (427, 273, RED), (455, 260, BG)],
    "vertical-rl": [(535, 76, GREEN), (562, 76, BLUE)],
    "vertical-document": [(627, 196, GREEN), (651, 196, BLUE)],
}


class Site(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        if self.path not in FILES:
            return self.send_error(404)
        mime, name = FILES[self.path]
        body = (HERE / name).read_bytes()
        self.send_response(200)
        self.send_header("Content-Type", mime + "; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        if self.path != "/results" or self.headers.get("Origin") != self.server.origin:
            return self.send_error(403)
        size = self.headers.get("Content-Length", "")
        if not size.isdecimal() or not 0 < int(size) < 65536:
            return self.send_error(413)
        try:
            result = json.loads(self.rfile.read(int(size)))
            if not isinstance(result, dict):
                return self.send_error(400)
        except ValueError:
            return self.send_error(400)
        resume = threading.Event()
        self.server.steps.put((result, resume))
        self.send_response(204 if resume.wait(15) else 408)
        self.end_headers()


def capture(browser, paint):

    # The page waits for this capture (up to 15 s). Let software renderers
    # finish a slow first frame without accepting an earlier stage's pixels.
    deadline = time.monotonic() + 8
    while time.monotonic() < deadline:
        browser.alive()
        image = capture_window()
        data = image.tobytes()
        if image.mode != "RGB":
            raise RuntimeError("Expected an RGB capture")
        if bytes.fromhex(paint) * 9 not in data:
            time.sleep(0.08)
            continue
        anchors = []
        for color in ("fe03f8", "0bf4d1", "eeb409"):
            pos = data.find(bytes.fromhex(color) * 9)
            if pos < 0 or pos % 3:
                break
            top, left = divmod(pos // 3, image.width)
            anchors.append((left, top))
        else:
            (left, top), (right, _), (_, bottom) = anchors
            sx, sy = (right - left) / 480, (bottom - top) / 300
            return image, left - round(16 * sx), top - round(16 * sy), sx, sy
        time.sleep(0.08)
    raise RuntimeError("No window frame containing all three CSS reference marks")


def inspect(browser, steps, report):
    cases = report["cases"]
    views = report["viewports"]

    def check(name, actual, expected, ok):
        cases.append(dict(id=name, actual=actual, expected=expected, ok=ok))

    stages = ("initial", "narrow", "wide", "zoom", "reset", "done")
    if report["extended"]:
        stages = ("focus", *stages)
    for name in stages:
        try:
            result, resume = steps.get(timeout=30)
        except queue.Empty as exc:
            browser.alive()
            raise TimeoutError("No results for " + name) from exc
        try:
            if result.get("stage") != name:
                raise RuntimeError(result)
            if name == "done":
                break
            if name == "focus":
                _, left, top, sx, sy = capture(browser, result["paint"])
                pointer(browser, left + round(550 * sx), top + round(100 * sy))
                continue
            cases.extend(result["cases"])
            width, height, dpr = result["viewport"]
            image, left, top, sx, sy = capture(browser, result["paint"])
            views[name] = dict(width=width, height=height, dpr=dpr, scale=[sx, sy])
            if name != "initial":
                target = 1.1 if name == "zoom" else 1
                check("dpr." + name, dpr, target, abs(dpr - target) < 0.001)
                check("scale." + name, [sx, sy], [target, target],
                      all(abs(s - target) < 0.012 for s in (sx, sy)))
            if name in ("zoom", "reset"):
                target_width = views["wide"]["width"] / target
                check("resize." + name, width, round(target_width, 2), abs(width - target_width) <= 1)
            groups = PIXELS.copy() if name in ("initial", "zoom") else {}
            changed = name in ("narrow", "zoom")
            groups["has"] = [(49, 354, ORANGE if changed else BLUE), (156, 354, RED if changed else GREEN)]
            groups["media"] = [(365, 153, ORANGE if name == "narrow" else BLUE),
                               (445, 153, ORANGE if name == "narrow" else BG)]
            if report["extended"]:
                groups["subgrid-clamp"] = [(500, 354, BLUE if changed else ORANGE),
                                           (590, 354, ORANGE if changed else BLUE)]
                groups["flow-switch"] = [(652, 354, GREEN if changed else ORANGE),
                                         (684, 354, ORANGE if changed else GREEN)]
                clip_masks = [
                    ("polygon", "0100" if changed else "1010"),
                    ("winding", "1111" if changed else "1101"),
                    ("shape", "1011"), ("subpaths", "1100"),
                    ("nested", "1011" if changed else "1010"),
                    ("empty", "1111" if changed else "0000"),
                    ("svg-relative", "0100" if changed else "1011"),
                    ("svg-local", "1101"),
                ]
                for n, (kind, mask) in enumerate(clip_masks):
                    points = [(8, 22), (56, 22), (24, 28), (28, 55)]
                    groups["clip-" + kind] = [
                        (24 + 76 * n + (96 if n >= 6 else 0) + u, 392 + v, GREEN if bit == "1" else BG)
                        for (u, v), bit in zip(points, mask, strict=True)
                    ]
                for index, (kind, points) in enumerate([
                    ("grid", [(42, 16, BLUE), (24, 34, RED), (42, 34, BLUE), (42, 4, BG), (6, 34, BG)]
                     if changed else [(26, 8, BLUE), (8, 26, RED), (26, 26, RED), (26, 56, BG), (60, 26, BG)]),
                    ("inset", [(26, 3, BG), (26, 10, BLUE), (26, 26, BLUE if changed else BG),
                               (42, 26, BG if changed else RED)]),
                    ("flex-row", [(26, 8, BLUE), (26, 44, BLUE), (8, 26, RED)]),
                    ("flex-column", [(8, 26, RED), (44, 26, RED), (26, 8, BLUE)]),
                    ("rtl", [(48, 26, BG), (4, 26, RED), (26, 8, BLUE), (26, 44, BLUE if changed else BG)]),
                    ("occupied", [(26, 8, BLUE), (26, 44, BLUE if changed else BG)]),
                ]):
                    groups["gaps-" + kind] = [(24 + 76 * index + x, 470 + y, color)
                                               for x, y, color in points]
                groups["column-split"] = [(605, 513, GREEN), (668, 511, GREEN),
                                          (640, 530, BG if changed else GREEN), (681, 530, BG)]
                groups["column-wrap"] = [(514, 514, BLUE), (546, 532, BLUE), (490, 523, RED),
                                          (514, 523, BG if changed else RED)]
                auto = [RED, BLUE, RED, BLUE] if changed else [BLUE, GREEN, RED, ORANGE]
                for index, colors in enumerate([auto, auto[::-1], [GREEN, ORANGE] * 2]):
                    groups["gap-pattern-" + str(index)] = [
                        (498 + index * 84 + i * 16, 484, color) for i, color in enumerate(colors)]
                if name != "narrow":
                    groups["isolated-cap"] = [
                        (790, 268 + y, color) for y, color in
                        [(2, BLUE), (9, BLUE), (14, BG if changed else BLUE), (18, BG),
                         (45, BG), (49, BG if changed else BLUE), (55, BLUE), (62, BLUE)]]
                    groups["junction-width"] = [
                        (876, 268 + y, color) for y, color in
                        [(11, BLUE), (20, BLUE), (23, BLUE if changed else BG),
                         (35, BLUE), (44, BLUE), (47, BG if changed else BLUE), (59, BLUE)]]
                    colors = {"initial": [GREEN, BG, BG], "wide": [BG, BG, GREEN],
                              "zoom": [GREEN, GREEN, BG], "reset": [GREEN, GREEN, BG]}
                    groups["selection"] = [
                        (770 + (12 + i * 24 if name == "reset" else 20),
                         148 + (20 if name == "reset" else 12 + i * 24), color)
                        for i, color in enumerate(colors[name])]
                    # The larger first glyph in "Ax" distinguishes the two
                    # rotations. Sample inside the ink and in the empty sides.
                    for i in range(4):
                        points = ([(32, 10, BLUE), (32, 32, BG), (15, 32, BLUE), (19, 52, BG)]
                                  if i < 3 else
                                  [(8, 10, BG), (8, 32, BLUE), (18, 10, BLUE), (19, 52, BG)])
                        groups["axis-" + str(i)] = [(770 + i * 64 + x, 50 + y, color)
                                                   for x, y, color in points]
                if name in ("initial", "zoom"):
                    groups["last-baseline"] = [(504, 408, ORANGE), (504, 436, RED)]
            for label, points in groups.items():
                actual = [image.getpixel((left + round(px * sx), top + round(py * sy)))
                          for px, py, _ in points]
                expected = [color for _, _, color in points]
                ok = all(all(abs(a - b) <= 3 for a, b in zip(pixel, bytes.fromhex(color)))
                         for pixel, color in zip(actual, expected))
                check(f"pixel.{name}.{label}", [bytes(pixel).hex() for pixel in actual], expected, ok)
            if name in ("initial", "narrow"):
                size = ["760", "660"] if name == "initial" else ["1260", "800"]
                resize_window(browser, *size)
            elif name == "wide":
                pointer(browser, left + 550, top + 100)
                browser.key("ctrl+equal")
            elif name == "zoom":
                browser.key("ctrl+0")
        finally:
            resume.set()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--chromium", action="store_true")
    parser.add_argument("--extended", action="store_true",
                        help="also check grid limits, baseline fallbacks and live writing modes")
    parser.add_argument("--json", type=Path)
    args = parser.parse_args()
    check_capture(parser)
    isolated_display(parser)
    report = {"binary": str(args.binary), "engine": "chromium" if args.chromium else "rub",
              "extended": args.extended,
              "cases": [], "viewports": {}}
    with ThreadingHTTPServer(("127.0.0.1", 0), Site) as server:
        server.origin = f"http://127.0.0.1:{server.server_port}"
        server.steps = queue.Queue()
        worker = threading.Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            url = server.origin + ("/#extended" if args.extended else "/")
            with launch(args.binary, url, chromium=args.chromium) as browser:
                inspect(browser, server.steps, report)
        finally:
            server.shutdown()
            worker.join()
    failed = [row for row in report["cases"] if not row["ok"]]
    report.update(passed=len(report["cases"]) - len(failed), failed=len(failed))
    if args.json:
        args.json.parent.mkdir(parents=True, exist_ok=True)
        args.json.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    for row in failed:
        print(row["id"], "expected", row["expected"], "observed", row["actual"])
    print(report["passed"], "passed,", report["failed"], "failed")
    return bool(failed)


if __name__ == "__main__":
    sys.exit(main())
