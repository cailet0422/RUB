#!/usr/bin/env python3
"""Check CSS scroll snap geometry, DOM scrolling, wheel input and presented pixels."""
import argparse
from contextlib import ExitStack
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import queue
import subprocess
import sys
import threading

DIRECT_MODES = ("preferred", "adoption", "adoption_cost", "imports", "constructed", "svg_style", "svg_root", "inline_style", "svg_scroll", "svg_path", "svg_range", "svg_box", "svg_bench", "svg_text", "wrapping", "svg", "caret", "hits", "range", "anchor", "geometry", "lookup", "measure", "smooth")
HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from harness import isolated_display, launch, capture_window, pointer, wait_until


class Site(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        if self.path == "/image-only.ttf":
            self.server.image_font_requested.set()
            return self.send_error(404)
        if self.path == "/":
            page = (HERE / self.server.page).read_bytes()
            if self.server.page in ("imports.html", "preferred.html"):
                page = page.replace(b"FOREIGN_ORIGIN", self.server.foreign_origin.encode("ascii"))
            content_type = "text/html; charset=utf-8"
        elif self.path == "/imports/quirks.html":
            page = b'<title>Quirks mode</title><body id="target">sample'
            content_type = "text/html; charset=utf-8"
        elif self.path == "/imports/plain-redirect.css":
            self.send_response(302)
            self.send_header("Location", self.server.local_origin + "/imports/plain.txt")
            self.end_headers()
            return
        elif self.path == "/imports/plain.txt":
            page = b"#target { color: purple }"
            content_type = "text/plain"
        elif self.path == "/imports/entry.css":
            page = b'@import "colors.css";'
            content_type = "text/css"
        elif self.path == "/imports/colors.css":
            page = b"#target { color:rgb(110,90,70) }"
            content_type = "text/css"
        elif self.path == "/imports/conditional.css":
            page = b".conditional { padding:5px }"
            content_type = "text/css"
        elif self.path == "/imports/remote-root.css":
            page = f'@import "{self.server.local_origin}/imports/conditional.css";'.encode("ascii")
            content_type = "text/css"
        elif self.path == "/imports/local-root.css":
            page = f'@import "{self.server.foreign_origin}/imports/foreign.css";'.encode("ascii")
            content_type = "text/css"
        elif self.path == "/imports/blocked.css":
            self.server.blocked_request.set()
            return self.send_error(404)
        elif self.path == "/imports/foreign.css":
            page = b".external { padding:7px }"
            content_type = "text/css"
        elif self.path == "/imports/redirect.css":
            self.send_response(302)
            self.send_header("Location", self.server.foreign_origin + "/imports/foreign.css")
            self.end_headers()
            return
        elif self.path == "/style-import.css":
            page = b"#sample { padding-top:18px }"
            content_type = "text/css"
        elif self.path in ("/metrics.ttf", "/water.ttf", "/hidden.ttf") and self.server.page == "svg_range.html":
            page = (HERE.parent / "layout" / "metrics.ttf").read_bytes()
            content_type = "font/ttf"
        else:
            return self.send_error(404)
        self.send_response(200)
        self.send_header("Content-Type", content_type)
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


def inspect(browser, messages, args):

    def capture():
        browser.alive()
        return capture_window()

    def marker():
        image = capture()
        offset = image.tobytes().find(bytes.fromhex("f62ee0") * 32)
        if offset < 0 or offset % 3:
            return None
        y, x = divmod(offset // 3, image.width)
        return x, y

    timed = args.smooth or args.measure or args.range or args.hits
    path, data = messages.get(timeout=100 if timed else 60 if args.lookup else 30)
    if any(getattr(args, mode) for mode in DIRECT_MODES):
        if path != "/results" or not isinstance(data, list) or not data:
            raise RuntimeError(data)
        for row in data:
            if "iterations" in row and "ms" in row:
                print(f"{row['id']:18} {row['iterations']:5} iterations  {row['ms']:.3f} ms")
        return data
    if path != "/ready":
        raise RuntimeError(data)
    target = ("the SVG shape" if args.svg_hits or args.svg_paint else "the image map" if args.maps else
              "the fragment link" if args.history else "the wheel scroller")
    x, y = wait_until(marker, target)
    if args.svg_paint:
        rows = []
        for step in range(2):
            if path != "/ready" or data.get("step") != step:
                raise RuntimeError(data)
            for name in ("unchanged", "fontScope"):
                rows.append(dict(id=f"{step}.{name}", actual=data[name], expected=True, ok=data[name] is True))
            if step:
                def changed():
                    image = capture()
                    return image if bytes(image.getpixel((x + 8, y + 8))).hex() == "0899d5" else None
                image = wait_until(changed, "the updated chart")
            else:
                image = capture()

            def check(name, px, py, expected):
                actual = bytes(image.getpixel((x + px, y + py))).hex()
                close = all(abs(a - b) <= 1 for a, b in zip(bytes.fromhex(actual), bytes.fromhex(expected)))
                rows.append(dict(id=f"{step}.{name}", actual=actual, expected=expected, ok=close))

            check("control", 70, 20, "e2a215")
            check("class", 120, 20, "7c35ba" if step else "c44427")
            check("currentColor", 170, 20, "1769ca")
            check("group", 220, 20, "c44427" if step else "a22ed5")
            check("explicit", 270, 20, "e2a215")
            check("display", 320, 20, "e2a215" if step else "ffffff")
            check("visibility", 370, 20, "e2a215" if step else "ffffff")
            check("opacity", 420, 20, "808080")
            check("gradient", 470, 20, "00a184")
            check("stroke", 55, 62, "15803b")
            check("inline", 60, 230, "00a184")
            check("style.edited", 170, 230, "007633" if step else "ad2545")
            check("style.media", 220, 230, "9c2545" if step else "e2a215")
            check("style.type", 270, 230, "e2a215")
            check("style.disabled", 320, 230, "e2a215" if step else "2839ab")
            check("image.isolated", 410, 150, "1769ca")
            for key, top, color, low, high in [
                    ("glyphs", 75, "1769ca" if step else "b02048", 65 if step else 650, 630 if step else 4000),
                    ("text.control", 135, "12804a", 650, 4000)]:
                ink = image.crop((x, y + top, x + 250, y + top + 50)).tobytes().count(bytes.fromhex(color))
                rows.append(dict(id=f"{step}.{key}", actual=ink, expected=[low, high], ok=low <= ink <= high))
            if step == 0:
                pointer(browser, x + 20, y + 20)
                path, data = messages.get(timeout=45)
        return rows
    if args.maps or args.history or args.svg_hits:
        pointer(browser, x + 20, y + 20)
        path, data = messages.get(timeout=45)
        if path != "/results" or not isinstance(data, list) or not data:
            raise RuntimeError(data)
        return data
    if args.chain:
        count = 0
        while path == "/ready":
            if not isinstance(data, dict) or data.get("key") not in ("wheel", "space") or count >= 40:
                raise RuntimeError(data)
            # A DOM reset may precede the compositor's next frame. Wait for
            # the actual child under the cursor before injecting any event.
            xy = x + 65 + count, y + 75
            color = "20a96e" if data.get("frame") else "2965ce"
            wait_until(lambda: bytes(capture().getpixel(xy)).hex() == color, "the input target")
            # Move on every step, including between two consecutive wheel events.
            pointer(browser, *xy, wheel=data["key"] == "wheel")
            if data["key"] == "space":
                if os.name == "nt":
                    browser.key("space")
                else:
                    subprocess.run(["xdotool", "key", "space"], timeout=5, check=True)
            count += 1
            path, data = messages.get(timeout=20)
        if path != "/results" or not isinstance(data, list) or not data:
            raise RuntimeError(data)
        return data
    pointer(browser, x + 70, y + 60, wheel=True)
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
    modes = parser.add_mutually_exclusive_group()
    modes.add_argument("--extended", action="store_true", help="also check resnap events and competing targets")
    modes.add_argument("--chain", action="store_true", help="test overscroll with wheel and keyboard input")
    modes.add_argument("--lookup", action="store_true", help="time offset and transform queries on sibling frames")
    modes.add_argument("--smooth", action="store_true", help="check smooth scrolling, cancellation and events")
    modes.add_argument("--history", action="store_true", help="check same-document history and scroll restoration")
    modes.add_argument("--range-extended", action="store_true", help="also probe orthogonal inline blocks, bidi overrides and sideways text")
    modes.add_argument("--range", action="store_true", help="check DOM range geometry and caret positions")
    modes.add_argument("--hits", action="store_true", help="check point queries and table hit testing")
    modes.add_argument("--caret", action="store_true", help="check document caret queries and shadow boundaries")
    modes.add_argument("--maps", action="store_true", help="check image map queries and trusted mouse targets")
    modes.add_argument("--svg-paint", action="store_true", help="check inline SVG raster colors and glyph sizes after a real click")
    modes.add_argument("--svg-hits", action="store_true", help="check inline SVG queries and trusted mouse targets")
    modes.add_argument("--svg-scroll", action="store_true", help="check SVG targets in nested scroll containers")
    modes.add_argument("--svg-style", action="store_true", help="check SVG stylesheets, CSSOM, media and CSP")
    modes.add_argument("--adoption", action="store_true", help="check adopted stylesheets across documents")
    modes.add_argument("--adoption-cost", action="store_true", help="time adopted stylesheet append and removal")
    modes.add_argument("--preferred", action="store_true", help="check stylesheet set selection and import types")
    modes.add_argument("--constructed", action="store_true", help="check constructed CSSStyleSheet replacements and adoption")
    modes.add_argument("--imports", action="store_true", help="check nested imports and origin restrictions across loopback ports")
    modes.add_argument("--inline-style", action="store_true", help="check style element ownership, imports and CSSOM")
    modes.add_argument("--svg-root", action="store_true", help="check physical SVG size and writing mode inheritance")
    modes.add_argument("--svg-box", action="store_true", help="check inline SVG client rectangles and caret placement")
    modes.add_argument("--svg-bench", action="store_true", help="check chart hits and report cold and repeated hit costs")
    modes.add_argument("--svg-range", action="store_true", help="check SVG font demand and rendered text ranges")
    modes.add_argument("--svg-path", action="store_true", help="check text on SVG paths and selection boundaries")
    modes.add_argument("--svg-text", action="store_true", help="check SVG text metrics and character geometry")
    modes.add_argument("--svg", action="store_true", help="check SVG fill and stroke containment")
    modes.add_argument("--wrapping", action="store_true", help="check emergency text wrapping and measure reflow")
    modes.add_argument("--anchor", action="store_true", help="check scroll anchoring and its suppression")
    modes.add_argument("--geometry", action="store_true", help="check offset parents and CSSOM geometry")
    modes.add_argument("--measure", action="store_true", help="time anchoring and inline offset queries")
    args = parser.parse_args()
    if args.range_extended:
        args.range = args.extended = True
    isolated_display(parser)
    with ThreadingHTTPServer(("127.0.0.1", 0), Site) as server, ExitStack() as stack:
        if args.imports or args.preferred:
            foreign = stack.enter_context(ThreadingHTTPServer(("127.0.0.1", 0), Site))
            server.foreign_origin = f"http://127.0.0.1:{foreign.server_port}"
            foreign.local_origin = f"http://127.0.0.1:{server.server_port}"
            server.blocked_request = threading.Event()
            thread = threading.Thread(target=foreign.serve_forever, daemon=True)
            thread.start()
            stack.callback(thread.join)
            stack.callback(foreign.shutdown)
        server.origin = f"http://127.0.0.1:{server.server_port}"
        server.page = next((name + ".html" for name in (*DIRECT_MODES, "chain", "history", "maps", "svg_hits", "svg_paint")
                            if getattr(args, name)), "index.html")
        server.image_font_requested = threading.Event()
        server.messages = queue.Queue()
        worker = threading.Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            url = server.origin + ("/#extended" if args.extended else "/#initial" if args.history else "/")
            with launch(args.binary, url, chromium=args.chromium) as browser:
                cases = inspect(browser, server.messages, args)
        finally:
            server.shutdown()
            worker.join()
    if args.imports:
        blocked = server.blocked_request.is_set()
        cases.append(dict(id="supports.network", actual=blocked, expected=False, ok=not blocked))
    if args.svg_paint:
        fetched = server.image_font_requested.is_set()
        cases.append(dict(id="font.network", actual=fetched, expected=False, ok=not fetched))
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
