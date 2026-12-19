"""Loopback fixtures for native MediaSource. No network media or encoders."""
import argparse
import subprocess
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import urlsplit

from stream import CLIPS, fragments

ROOT = Path(__file__).resolve().parent


def fixtures():
    clips = {}
    for name in CLIPS:
        first, second = fragments(name)
        offset = 0
        while first[offset + 4:offset + 8] != b"moof":
            size = int.from_bytes(first[offset:offset + 4], "big")
            if size < 8 or offset + size > len(first):
                raise ValueError(f"Invalid fragmented MP4 {name}")
            offset += size
        clips[f"/{name}/init"] = first[:offset]
        clips[f"/{name}/first"] = first[offset:]
        clips[f"/{name}/second"] = second
    clips["/audio"] = subprocess.check_output([
        "ffmpeg", "-nostdin", "-v", "error", "-protocol_whitelist", "file",
        "-stream_loop", "3", "-i", str(ROOT / "fixtures" / "avc1.mp4"),
        "-map", "0:a:0", "-c", "copy", "-movflags", "+frag_keyframe+empty_moov+default_base_moof",
        "-f", "mp4", "pipe:1",
    ], timeout=15)
    clips["/webm"] = (ROOT / "fixtures" / "vp9.webm").read_bytes()
    return clips


class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        path = urlsplit(self.path).path
        if path in ("/", "/policy"):
            data = (ROOT / "mse.html").read_bytes()
            mime = "text/html; charset=utf-8"
        elif path in self.server.clips:
            data = self.server.clips[path]
            mime = "application/octet-stream"
        else:
            self.send_error(404)
            return
        self.send_response(200)
        self.send_header("Content-Type", mime)
        self.send_header("Content-Length", str(len(data)))
        self.send_header("Cache-Control", "no-store")
        if path == "/policy":
            self.send_header("Content-Security-Policy", "media-src 'none'")
        self.end_headers()
        self.wfile.write(data)

    def do_POST(self):
        if self.headers.get("Origin") != self.server.origin or self.path not in ("/fail", "/pass", "/step"):
            self.send_error(403)
            return
        length = int(self.headers.get("Content-Length", 0))
        if length < 0 or length > 2048:
            self.send_error(413)
            return
        self.log_message("MSE %r", self.rfile.read(length).decode("utf-8", "replace"))
        self.send_response(204)
        self.end_headers()
        if self.path != "/step":
            self.server.passed = self.path == "/pass"
            self.server.finished.set()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, default=8768)
    parser.add_argument("--once", action="store_true")
    args = parser.parse_args()
    with ThreadingHTTPServer(("127.0.0.1", args.port), Handler) as site:
        site.origin = f"http://127.0.0.1:{site.server_port}"
        site.clips = fixtures()
        site.finished = threading.Event()
        print(site.origin + "/", flush=True)
        if not args.once:
            site.serve_forever()
            return
        threading.Thread(target=site.serve_forever, daemon=True).start()
        passed = site.finished.wait(90) and site.passed
        site.shutdown()
        raise SystemExit(0 if passed else 1)


if __name__ == "__main__":
    main()
