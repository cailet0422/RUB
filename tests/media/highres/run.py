"""Test 10-bit MP4 at 1080p and 4K, or build an offline test for other machines."""
import argparse
import base64
import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import queue
import re
import sys
import tempfile
import threading
import time
from types import SimpleNamespace

HERE = Path(__file__).resolve().parent
NAMES = [f"{size}-{tag}.mp4" for size in ("1920x1080", "3840x2160")
         for tag in ("av01", "hvc1", "vvc1")]


def page(sources, automated, pixels=False):
    html = (HERE / "player.html").read_text(encoding="utf-8")
    if automated:
        html = html.replace("const automated = false", "const automated = true")
    else:
        html = html.replace("connect-src 'self'", "connect-src 'none'")
    if pixels:
        html = html.replace("const checkPixels = false", "const checkPixels = true")
    return html.replace("/*CLIPS*/{}", json.dumps(sources)).encode()


def handler(clips, events, html):
    class Site(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def do_POST(self):
            if self.path != "/progress" or self.headers.get("Origin") != self.server.origin:
                return self.send_error(403)
            size = self.headers.get("Content-Length", "")
            if not size.isdecimal() or not 0 < int(size) <= 8192:
                return self.send_error(413)
            try:
                event = json.loads(self.rfile.read(int(size)))
                if not isinstance(event, dict):
                    return self.send_error(400)
            except ValueError:
                return self.send_error(400)
            events.put(event)
            self.send_response(204)
            self.end_headers()

        def do_GET(self):
            source = clips.get(self.path[1:])
            if self.path == "/":
                body, mime = html, "text/html; charset=utf-8"
            elif source is not None:
                body, mime = source.read_bytes(), "video/mp4"
            else:
                return self.send_error(404)
            start, end = 0, len(body)
            requested = self.headers.get("Range")
            if requested:
                limits = re.fullmatch(r"bytes=(\d+)-(\d*)", requested)
                if not limits:
                    return self.send_error(416)
                start = int(limits[1])
                if limits[2]:
                    end = min(end, int(limits[2]) + 1)
                if start >= end:
                    return self.send_error(416)
                self.send_response(206)
                self.send_header("Content-Range", f"bytes {start}-{end - 1}/{len(body)}")
            else:
                self.send_response(200)
            self.send_header("Content-Type", mime)
            self.send_header("Content-Length", str(end - start))
            self.send_header("Accept-Ranges", "bytes")
            self.send_header("Cache-Control", "no-store")
            self.end_headers()
            try:
                self.wfile.write(body[start:end])
            except (BrokenPipeError, ConnectionResetError):
                pass

    return Site


def benchmark(binary, clips, pixels):
    sys.path.insert(0, str(HERE.parents[1] / "tools"))
    from memory import Browser, memory_kib

    html = page({name: "/" + name for name in clips}, True, pixels)
    rows, events = [], queue.Queue()
    site = handler(clips, events, html)
    with ThreadingHTTPServer(("127.0.0.1", 0), site) as server, tempfile.TemporaryDirectory() as tmp:
        server.origin = f"http://127.0.0.1:{server.server_port}"
        threading.Thread(target=server.serve_forever, daemon=True).start()
        browser = Browser(SimpleNamespace(binary=binary, software=False), Path(tmp), None)
        browser.env.update(GST_AUDIO_SINK="fakesink", RUB_MUTE_AUDIO="1")
        try:
            with browser.running(server.origin + "/"):
                deadline = time.monotonic() + len(clips) * 36 + 25
                peak, active = 0, None
                while time.monotonic() < deadline:
                    browser.alive()
                    if active is not None:
                        peak = max(peak, memory_kib(browser.process.pid)[0])
                    try:
                        event = events.get(timeout=0.15)
                    except queue.Empty:
                        continue
                    if event["phase"] == "done":
                        break
                    if event["phase"] == "load":
                        peak, active = 0, event["file"]
                    elif event["phase"] == "result" and event["file"] == active:
                        event["peakPssMiB"] = round(peak / 1024, 1)
                        event["sha256"] = hashlib.sha256(clips[active].read_bytes()).hexdigest()
                        rows.append(event)
                        print(active, event["reason"], event.get("dropped"), "/",
                              event.get("frames"), "peak MiB", event["peakPssMiB"], flush=True)
                        active = None
                    else:
                        raise RuntimeError(event)
                else:
                    raise TimeoutError(active)
        finally:
            server.shutdown()
    return rows


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("samples", type=Path)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--binary", type=Path, help="Run RUB in an isolated Linux desktop session")
    mode.add_argument("--offline", type=Path, help="Write a standalone HTML file with the six clips")
    parser.add_argument("--pixels", action="store_true", help="Read canvas pixels during playback")
    parser.add_argument("--json", type=Path, help="Save results as JSON")
    args = parser.parse_args()
    clips = {name: args.samples / name for name in NAMES}
    for path in clips.values():
        if not path.is_file() or not 0 < path.stat().st_size <= 16 * 1024**2:
            parser.error(f"Generate the 2-second test clips with generate.sh first ({path})")
    if args.offline:
        if args.pixels or args.json:
            parser.error("Use --pixels and --json with --binary")
        sources = {name: "data:video/mp4;base64," + base64.b64encode(p.read_bytes()).decode()
                   for name, p in clips.items()}
        args.offline.write_bytes(page(sources, False))
        return
    binary = args.binary.resolve(strict=True)
    rows = benchmark(binary, clips, args.pixels)
    if args.json:
        with binary.open("rb") as stream:
            digest = hashlib.file_digest(stream, "sha256").hexdigest()
        report = dict(sha256=digest, pixelReadback=args.pixels, results=rows)
        args.json.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    if [r["file"] for r in rows] != NAMES:
        raise RuntimeError("Some test clips were not returned")
    for row in rows:
        if (row["reason"] != "ended" or row["started"] is None or row["pos"] < 1.95
                or not row["file"].startswith(f"{row['w']}x{row['h']}-")
                or (args.pixels and (row["errors"] or row["hashes"] < 2))
                or not 0 <= row.get("dropped", -1) < row.get("frames", 0)):
            raise RuntimeError(row)


if __name__ == "__main__":
    main()
