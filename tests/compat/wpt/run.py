#!/usr/bin/env python3
"""Exercise unmodified static WPT files and exact-match visual references on X11."""
import argparse
import base64
from collections import Counter
import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import mimetypes
import os
from pathlib import Path, PurePosixPath
import queue
import re
import sqlite3
import sys
import threading
import time
from urllib.parse import parse_qs, unquote, urlsplit

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from harness import isolated_display, launch

REVISION = "985fa51c79f7b1faa7f6140e8b6f7d9fbbc73a0d"
TYPES = {".js": "text/javascript", ".mjs": "text/javascript", ".woff": "font/woff",
         ".woff2": "font/woff2", ".ttf": "font/ttf", ".otf": "font/otf",
         ".xhtml": "application/xhtml+xml", ".svg": "image/svg+xml", ".ttc": "font/collection",
         ".webm": "video/webm", ".mp4": "video/mp4", ".oga": "audio/ogg"}
EXT = set("html htm js mjs xhtml xml css json svg svgz woff woff2 otf jpg jpeg gif png webp ttf txt ico avif apng ttc webm mp4 oga".split())


class Files:
    def __init__(self, root):
        self.root = root.resolve(strict=True)
        self.local = threading.local()

    def get(self, name, *, embedded_png=False):
        if (not name or "\\" in name or "\0" in name or ".." in name.split("/") or
                name.startswith("/") or (not embedded_png and name.rsplit(".", 1)[-1] not in EXT)):
            return None
        if self.root.is_file():
            if not hasattr(self.local, "db"):
                self.local.db = sqlite3.connect(self.root.as_uri() + "?mode=ro&immutable=1", uri=True)
            row = self.local.db.execute("select body from files where path=?", (name,)).fetchone()
            return row[0] if row else None
        try:
            path = (self.root / name).resolve(strict=True)
            if path.is_relative_to(self.root) and path.is_file() and path.stat().st_size < 2**21:
                return path.read_bytes()
        except (OSError, ValueError):
            pass
        return None


def cases(path, files, match, limit):
    result = []
    for line in path.read_text(encoding="utf-8").splitlines():
        if not line or line.startswith("#"):
            continue
        names = line.split()
        if not re.search(match, names[0]):
            continue
        if len(names) not in (1, 2) or not all(files.get(name) is not None for name in names):
            raise ValueError(f"Unknown WPT path or reference in {line}")
        body = files.get(names[0])
        item = {"url": "/" + names[0], "timeout": 65000 if b'content="long"' in body else 14000}
        if len(names) == 2:
            item["ref"] = "/" + names[1]
        result.append(item)
    if not result:
        raise ValueError("No matching tests")
    return result[:limit]


def frame_pixels(marker):
    from PIL import ImageGrab
    im = ImageGrab.grab(xdisplay=os.environ["DISPLAY"]).convert("RGB")
    target = bytes((23, 171, 203)) * 1024
    offset = im.tobytes().find(target)
    if offset < 0 or offset % 3:
        raise RuntimeError("The page marker is not visible")
    y, x = divmod(offset // 3, im.width)
    # A stable previous pair must never stand in for an upcoming one.
    if y < 4 or im.getpixel((x + 11, y - 2)) != (79, marker & 255, marker >> 8):
        return None
    y += 6
    if x + 1024 > im.width or y + 420 > im.height:
        raise RuntimeError("WPT viewport is clipped")
    return im.crop((x, y, x + 1024, y + 420))


def capture(entry, save, marker):
    from PIL import ImageChops
    # A load event and two rAFs do not guarantee that the compositor
    # has already presented an asynchronously rasterized image to X11.
    # Sample the whole pair together. Do not retry only mismatches.
    if type(marker) is not int or not 1 <= marker <= 65535:
        raise ValueError("Invalid pair marker")
    previous = frame_pixels(marker)
    for attempt in range(1, 13):
        time.sleep(.08)
        pair = frame_pixels(marker)
        if previous is not None and pair is not None and ImageChops.difference(previous, pair).getbbox() is None:
            # Wait longer for an unpainted frame. Even after waiting, do
            # not count a completely white pair as an affirmative pass.
            if pair.getextrema() != ((255, 255),) * 3:
                break
            if attempt >= 6:
                return dict(type="blank", samples=attempt + 1)
        previous = pair
    else:
        return dict(type="error", message="Reference pair did not settle")
    a = pair.crop((0, 0, 512, 420))
    b = pair.crop((512, 0, 1024, 420))
    diff = ImageChops.difference(a, b)
    bounds = diff.getbbox()
    record = dict(type="visual", samples=attempt + 1, ok=bounds is None, bounds=bounds,
                  hashes=[hashlib.sha256(pic.tobytes()).hexdigest() for pic in (a, b)])
    if bounds:
        channels = diff.split()
        merged = ImageChops.lighter(ImageChops.lighter(channels[0], channels[1]), channels[2])
        record.update(pixels=512 * 420 - merged.histogram()[0], maximum=merged.getextrema()[1])
        if save:
            save.mkdir(parents=True, exist_ok=True)
            name = re.sub(r"[^a-zA-Z0-9_.-]", "_", entry["url"])[-144:] + ".png"
            pair.save(save / name)
    return record


class LoopbackServer(ThreadingHTTPServer):
    # A page can request several stylesheets, fonts and testharness.js at once.
    request_queue_size = 128


class Site(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def send_bytes(self, mime, data, *, status=200, nosniff=False):
        self.send_response(status)
        if nosniff:
            self.send_header("X-Content-Type-Options", "nosniff")
        self.send_header("Content-Type", mime)
        self.send_header("Content-Length", str(len(data)))
        self.send_header("Cache-Control", "no-store")
        self.send_header("Content-Security-Policy",
                         "default-src 'self' blob: data: 'unsafe-inline' 'unsafe-eval'; "
                         "connect-src 'self'; form-action 'self'; object-src 'none'")
        self.end_headers()
        try:
            self.wfile.write(data)
        except (BrokenPipeError, ConnectionResetError):
            pass

    def do_GET(self):
        if self.headers.get("Host") != self.server.host:
            return self.send_error(403)
        path = unquote(urlsplit(self.path).path)
        if path == "/_rub_/":
            return self.send_bytes("text/html; charset=utf-8", (HERE / "driver.html").read_bytes())
        if path == "/_rub_/queue":
            return self.send_bytes("application/json", json.dumps(self.server.items).encode())
        if path == "/resources/testharnessreport.js":
            return self.send_bytes("text/javascript", (HERE / "report.js").read_bytes())
        # These five pinned WPT support routes are simple, deterministic
        # responses. Never execute scripts supplied by the checkout.
        if path == "/encoding/resources/json-charset.py":
            query = parse_qs(urlsplit(self.path).query)
            mime = query.get("type", ["application/json"])[0]
            if "charset" in query:
                mime += ";charset=" + query["charset"][0]
            if not re.fullmatch(r"[a-zA-Z0-9/+.=_;-]{1,96}", mime):
                return self.send_error(400)
            return self.send_bytes(mime, '{"text":"☃é"}'.encode(), nosniff=True)
        if path in ("/html/syntax/charset/resources/bogus-charset-http.py",
                    "/html/syntax/charset/resources/bogus-charset-http-valid-meta.py"):
            prefix = b"<meta charset=windows-1251>" if path.endswith("-valid-meta.py") else b""
            return self.send_bytes("text/html;charset=this-is-not-a-charset", prefix + b"\xa2\n")
        if path == "/html/semantics/text-level-semantics/the-a-element/a-download-404.py":
            return self.send_bytes("text/html", b"Some content for the masses." * 100, status=404)
        if path == ("/html/semantics/embedded-content/the-img-element/"
                    "404-response-with-actual-image-data.py"):
            source = self.server.files.get(path[1:], embedded_png=True) or b""
            data = re.search(rb'decodebytes\(b"([A-Za-z0-9+/=]+)"\)', source)
            if not data:
                self.server.missing.add(path)
                return self.send_error(404)
            return self.send_bytes("image/png", base64.b64decode(data[1]), status=404)
        body = self.server.files.get(path[1:])
        if body is None:
            if path != "/favicon.ico":
                self.server.missing.add(path[:240])
            return self.send_error(404)
        mime = TYPES.get(PurePosixPath(path).suffix) or mimetypes.guess_type(path)[0]
        self.send_bytes(mime or "application/octet-stream", body)

    def do_POST(self):
        if self.headers.get("Host") != self.server.host or self.headers.get("Origin") != self.server.origin:
            return self.send_error(403)
        if self.path not in ("/_rub_/start", "/_rub_/result", "/_rub_/done", "/_rub_/error"):
            return self.send_error(404)
        size = self.headers.get("Content-Length", "")
        if not size.isdecimal() or len(size) > 7 or not 0 < int(size) <= 4_000_000:
            return self.send_error(413)
        try:
            data = json.loads(self.rfile.read(int(size)))
            if not isinstance(data, dict):
                return self.send_error(400)
        except ValueError:
            return self.send_error(400)
        if data.get("result", {}).get("type") == "capture":
            try:
                data["result"] = capture({"url": data["path"]}, self.server.save, data["result"]["marker"])
            except Exception as e:
                data["result"] = {"type": "error", "message": str(e)}
        data["missing"] = sorted(self.server.missing)
        self.server.missing.clear()
        self.server.received.put((self.path[7:], data))
        self.send_bytes("text/plain", b"ok")


def summarize(events):
    totals = Counter()
    for event in events:
        r = event["result"]
        if r["type"] == "script":
            totals["harness_pages"] += 1
            totals["harness_errors"] += int(r["status"] != 0 or not r["rows"])
            for _, status, _ in r["rows"]:
                totals[{0: "pass", 1: "fail", 2: "timeout", 3: "not_run", 4: "precondition"}.get(status, "unknown")] += 1
        elif r["type"] == "visual":
            totals["visual_pass" if r["ok"] else "visual_fail"] += 1
        else:
            totals["driver_" + r["type"]] += 1
        if event.get("missing"):
            totals["missing_assets"] += 1
    return dict(totals)


def run_batch(args, server, events, report):
    start = len(events)
    with launch(args.binary, server.origin + "/_rub_/", chromium=args.chromium) as browser:
        last = time.monotonic()
        while time.monotonic() - last < 90:
            browser.alive()
            try:
                key, msg = server.received.get(timeout=.35)
            except queue.Empty:
                continue
            last = time.monotonic()
            if key == "start":
                # Outer chrome may settle at a different height. The driver
                # uses fixed-size frames and checks for clipping before capture.
                report.setdefault("window", msg)
                if (msg["dpr"] != 1 or msg["width"] < 1048 or msg["height"] < 626 or
                        msg["userAgent"] != report["window"]["userAgent"]):
                    raise RuntimeError(f"Unexpected browser window {msg}")
                report.setdefault("viewports", []).append([start, msg["width"], msg["height"]])
            elif key == "result":
                entry = server.items[len(events) - start]
                if msg["path"] != entry["url"]:
                    raise RuntimeError("Unexpected result order")
                if "ref" in entry:
                    msg["ref"] = entry["ref"]
                events.append(msg)
                if len(events) % 100 == 0:
                    print(len(events), report["planned"], summarize(events), flush=True)
            elif key == "done" and len(events) == start + len(server.items):
                return
            else:
                raise RuntimeError(f"Unexpected driver event {key} {str(msg)[:240]}")
        if args.save:
            from PIL import ImageGrab
            args.save.mkdir(parents=True, exist_ok=True)
            ImageGrab.grab(xdisplay=os.environ["DISPLAY"]).save(args.save / f"stall-{len(events)}.png")
        raise TimeoutError(f"No reply after {len(events)} cases")


def run(args, files, items):
    events = []
    revision = REVISION if files.get("resources/testharness.js") is not None else "local"
    report = {"wpt": revision, "capture": "marked-pair-80ms-v4", "engine": "chromium" if args.chromium else "rub",
              "cases": events, "planned": len(items), "batchSize": args.batch_size,
              "suiteSha256": hashlib.sha256(json.dumps(items, sort_keys=True).encode()).hexdigest()}
    with args.binary.open("rb") as binary:
        report["binarySha256"] = hashlib.file_digest(binary, "sha256").hexdigest()
    args.json.parent.mkdir(parents=True, exist_ok=True)
    if args.resume:
        previous = json.loads(args.json.read_text(encoding="utf-8"))
        for key, expected in report.items():
            if key != "cases" and previous.get(key) != expected:
                raise ValueError(f"Cannot resume with a different {key}")
        saved = previous["cases"]
        if len(saved) > len(items) or any(
            event["path"] != item["url"] or event.get("ref") != item.get("ref")
            for event, item in zip(saved, items)
        ):
            raise ValueError("Checkpoint does not match the suite's page order")
        events.extend(saved)
        for key in ("window", "viewports"):
            if key in previous:
                report[key] = previous[key]
        report["summary"] = summarize(events)
        print("Resuming after", len(events), "pages", flush=True)
    while len(events) < len(items):
        start = len(events)
        with LoopbackServer(("127.0.0.1", 0), Site) as server:
            server.items = items[start:start + args.batch_size]
            server.files = files
            server.host = f"127.0.0.1:{server.server_port}"
            server.origin = "http://" + server.host
            server.save = args.save
            server.received = queue.Queue()
            server.missing = set()
            worker = threading.Thread(target=server.serve_forever, daemon=True)
            worker.start()
            try:
                run_batch(args, server, events, report)
            except (TimeoutError, RuntimeError) as exc:
                # Only recover failures *inside* an active suite. Do not
                # turn a broken harness, profile or startup failure into
                # hundreds of apparent browser conformance failures.
                if (not args.continue_on_error or "window" not in report
                        or len(events) >= start + len(server.items)
                        or not str(exc).startswith(("No reply after ", "Browser exited unexpectedly"))):
                    raise
                if start > 0 and len(events) == start and events[-1]["result"]["type"] == "interrupted":
                    raise
                item = items[len(events)]
                events.append({"path": item["url"], "ref": item.get("ref"),
                               "missing": sorted(server.missing),
                               "result": {"type": "interrupted", "message": str(exc)[:240]}})
                print("Interrupted", item["url"], str(exc)[:240], flush=True)
            finally:
                server.shutdown()
                worker.join()
                report["summary"] = summarize(events)
                report["complete"] = len(events) == len(items)
                checkpoint = args.json.with_suffix(args.json.suffix + ".tmp")
                checkpoint.write_text(json.dumps(report, ensure_ascii=True) + "\n", encoding="utf-8")
                checkpoint.replace(args.json)
    print(report["engine"], len(events), report["summary"], flush=True)
    if report["summary"].get("driver_interrupted"):
        raise SystemExit(2)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--root", type=Path, required=True, help="Pinned WPT checkout or verified fixture database")
    parser.add_argument("--json", type=Path, required=True)
    parser.add_argument("--resume", action="store_true",
                        help="Continue from the last completed batch of an identical run")
    parser.add_argument("--suite", type=Path, default=HERE / "cases.txt")
    parser.add_argument("--save", type=Path, help="Write side-by-side pairs on visual mismatch")
    parser.add_argument("--match", default=".")
    parser.add_argument("--limit", type=int)
    parser.add_argument("--chromium", action="store_true")
    parser.add_argument("--batch-size", type=int, default=160, help="Pages per fresh profile")
    parser.add_argument("--continue-on-error", action="store_true",
                        help="Record an interrupted page and continue in a fresh profile, exiting 2 at the end")
    args = parser.parse_args()
    if args.batch_size < 1:
        parser.error("Batch size must be positive")
    isolated_display(parser)
    files = Files(args.root)
    items = cases(args.suite, files, args.match, args.limit)
    run(args, files, items)


if __name__ == "__main__":
    main()
