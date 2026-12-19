"""Loopback playback-quality test with byte-seekable, 12-frame MP4 fixtures."""
import argparse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import re
import threading


ROOT = Path(__file__).resolve().parent
FILES = {"/": "quality.html", "/video.mp4": "fixtures/avc1.mp4", "/other.mp4": "fixtures/hvc1.mp4"}


class Site(BaseHTTPRequestHandler):
    def do_GET(self):
        name = FILES.get(self.path)
        if not name:
            self.send_error(404)
            return
        body = (ROOT / name).read_bytes()
        start, stop = 0, len(body)
        if "Range" in self.headers:
            match = re.fullmatch(r"bytes=(\d+)-(\d*)", self.headers["Range"])
            if not match:
                self.send_error(416)
                return
            start = int(match[1])
            if match[2]:
                stop = min(stop, int(match[2]) + 1)
            if start >= stop:
                self.send_error(416)
                return
            self.send_response(206)
            self.send_header("Content-Range", f"bytes {start}-{stop - 1}/{len(body)}")
        else:
            self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8" if self.path == "/" else "video/mp4")
        self.send_header("Accept-Ranges", "bytes")
        self.send_header("Content-Length", str(stop - start))
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        try:
            self.wfile.write(body[start:stop])
        except (ConnectionResetError, BrokenPipeError):
            pass  # Replacing src cancels any outstanding read.

    def do_POST(self):
        if self.headers.get("Origin") != self.server.origin or self.path not in ("/pass", "/fail"):
            self.send_error(403)
            return
        body = self.rfile.read(min(2048, int(self.headers.get("Content-Length", "0"))))
        self.log_message("Quality %r", body.decode("utf-8", "replace"))
        self.server.passed = self.path == "/pass"
        self.send_response(204)
        self.end_headers()
        self.server.done.set()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, default=8770)
    parser.add_argument("--once", action="store_true")
    args = parser.parse_args()
    with ThreadingHTTPServer(("127.0.0.1", args.port), Site) as site:
        site.origin = f"http://127.0.0.1:{site.server_port}"
        site.done = threading.Event()
        print(site.origin + "/", flush=True)
        threading.Thread(target=site.serve_forever, daemon=True).start()
        passed = site.done.wait(80 if args.once else None) and site.passed
        site.shutdown()
        raise SystemExit(0 if passed else 1)


if __name__ == "__main__":
    main()
