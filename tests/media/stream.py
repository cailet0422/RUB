"""Loopback-only fMP4 playback test. The second half waits for the browser."""
import argparse
import re
import subprocess
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

ROOT = Path(__file__).resolve().parent
CLIPS = ("av1", "hvc1", "vvc1")
TYPES = {"mp4": "video/mp4", "webm": "video/webm", "m4a": "audio/mp4",
         "ogg": "audio/ogg", "mp3": "audio/mpeg", "flac": "audio/flac"}


def fragments(name):
    # Remux four copies of the bundled clip. No encoding, network or file output.
    data = subprocess.check_output([
        "ffmpeg", "-nostdin", "-v", "error", "-protocol_whitelist", "file",
        "-stream_loop", "3", "-i", str(ROOT / "fixtures" / (name + ".mp4")),
        "-map", "0:v:0", "-c", "copy", "-movflags", "+frag_keyframe+empty_moov+default_base_moof",
        "-f", "mp4", "pipe:1",
    ], timeout=15)
    # Walk top-level ISO BMFF boxes only. Split the known test clips on a
    # fragment boundary, never by searching for a byte sequence in a frame.
    starts = []
    position = 0
    while position < len(data):
        size = int.from_bytes(data[position:position + 4], "big")
        if size < 8 or position + size > len(data):
            raise ValueError("Unexpected MP4 box size")
        if data[position + 4:position + 8] == b"moof":
            starts.append(position)
        position += size
    if len(starts) < 4 or len(starts) % 2:
        raise ValueError(f"{name} did not yield an even number of fragments")
    split = starts[len(starts) // 2]
    return data[:split], data[split:]


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def file(self, path, mime):
        body = path.read_bytes()
        self.send_response(200)
        self.send_header("Content-Type", mime)
        self.send_header("Cache-Control", "no-store")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        if self.path == "/":
            self.file(ROOT / "stream.html", "text/html; charset=utf-8")
            return
        if self.path.split("?", 1)[0] == "/index.html":
            self.file(ROOT / "index.html", "text/html; charset=utf-8")
            return
        fixture = re.fullmatch(r"/fixtures/[a-z0-9]+\.([a-z0-9]+)", self.path)
        if fixture and fixture[1] in TYPES and (ROOT / self.path[1:]).is_file():
            self.file(ROOT / self.path[1:], TYPES[fixture[1]])
            return
        match = re.fullmatch(r"/(av1|hvc1|vvc1)/[0-9a-f]{32}\.mp4", self.path)
        if not match:
            self.send_error(404)
            return
        ready = threading.Event()
        with self.server.lock:
            pending = self.server.pending
            if len(pending) >= 4 or self.path in pending:
                self.send_error(409)
                return
            pending[self.path] = ready
        try:
            self.send_response(200)
            self.send_header("Content-Type", "video/mp4")
            self.send_header("Transfer-Encoding", "chunked")
            self.send_header("Cache-Control", "no-store")
            self.end_headers()
            first, second = self.server.clips[match[1]]
            self.chunk(first)
            if ready.wait(12):
                self.chunk(second)
            else:
                self.log_error("No playback progress before timeout: %s", match[1])
            self.chunk(b"")
        finally:
            with self.server.lock:
                pending.pop(self.path, None)

    def chunk(self, data):
        self.wfile.write(f"{len(data):x}\r\n".encode() + data + b"\r\n")
        self.wfile.flush()

    def do_POST(self):
        length = self.headers.get("Content-Length", "0")
        if (self.headers.get("Origin") != self.server.origin or not length.isdecimal()
                or len(length) > 4 or int(length) > 4096
                or (self.path not in ("/pass", "/fail") and int(length) != 0)):
            self.send_error(403)
            return
        with self.server.lock:
            ready = self.server.pending.get(self.path)
        if not ready and self.path not in ("/pass", "/fail"):
            self.send_error(404)
            return
        if int(length):
            self.log_message('MP4 stream results %s', self.rfile.read(int(length)).decode(errors='replace'))
        self.send_response(204)
        self.end_headers()
        if ready:
            ready.set()
        else:
            self.server.passed = self.path == "/pass"
            self.server.finished.set()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, default=8766)
    parser.add_argument("--once", action="store_true", help="exit after one report or after 90 s")
    args = parser.parse_args()
    with ThreadingHTTPServer(("127.0.0.1", args.port), Handler) as server:
        server.origin = f"http://127.0.0.1:{server.server_port}"
        server.clips = {name: fragments(name) for name in CLIPS}
        server.lock = threading.Lock()
        server.pending = {}
        server.finished = threading.Event()
        print(server.origin + "/", flush=True)
        if not args.once:
            server.serve_forever()
            return
        threading.Thread(target=server.serve_forever, daemon=True).start()
        passed = server.finished.wait(90) and server.passed
        server.shutdown()
        raise SystemExit(0 if passed else 1)


if __name__ == "__main__":
    main()
