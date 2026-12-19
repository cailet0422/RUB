#!/usr/bin/env python3
"""Measure RUB process-tree memory during and after a 64 Mbit/s fMP4 stream on Linux."""
import argparse
import json
import os
from pathlib import Path
import shutil
import statistics
import subprocess
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

# Use the same profile isolation, X11 controls and process-tree accounting as
# the browser memory test. Avoid writing Python bytecode into the source tree.
sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
from memory import Browser, memory_kib

PAGE = b"""<!doctype html><meta charset="utf-8"><title>RUB media memory test</title>
<video muted playsinline></video>
<script>
let video = document.querySelector("video");
const report = path => fetch(path, {method: "POST"});
video.onerror = () => report("/fail");
video.onended = async () => {
  if (video.currentTime <= 8 || video.videoWidth !== 640) return report("/fail");
  video.removeAttribute("src");
  video.load();
  video.remove();
  video = null;
  await report("/removed");
  setTimeout(() => report("/pass"), 5000);
};
video.src = "/video.mp4";
video.play().catch(() => report("/fail"));
</script>"""


def make_clip(path):
    # CBR filler keeps the file large without requiring a high-resolution decoder.
    subprocess.run([
        "ffmpeg", "-nostdin", "-v", "error", "-f", "lavfi", "-i",
        "testsrc2=size=640x360:rate=25:duration=9", "-c:v", "libx264", "-threads:v", "1",
        "-preset", "ultrafast", "-pix_fmt", "yuv420p",
        "-x264-params", "nal-hrd=cbr:keyint=25:min-keyint=25:scenecut=0",
        "-b:v", "64M", "-minrate:v", "64M", "-maxrate:v", "64M", "-bufsize:v", "32M",
        "-movflags", "+empty_moov+frag_keyframe+default_base_moof", str(path),
    ], check=True, timeout=40)


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def do_GET(self):
        server = self.server
        if self.path == "/":
            self.send_response(200)
            self.send_header("Content-Type", "text/html")
            self.send_header("Content-Length", str(len(PAGE)))
            self.end_headers()
            self.wfile.write(PAGE)
            return
        if self.path != "/video.mp4":
            self.send_error(404)
            return
        if self.headers.get("Range") != "bytes=0-" or server.requested.is_set():
            server.invalid.set()
            self.send_error(409)
            return
        server.requested.set()
        self.send_response(server.cache_status or 200)
        self.send_header("Content-Type", "video/mp4")
        if server.cache_status:
            length = server.clip.stat().st_size
            self.send_header("Content-Length", str(length))
            if server.cache_status == 206:
                self.send_header("Content-Range", f"bytes 0-{length - 1}/{length}")
            self.send_header("Cache-Control", "public, max-age=3600")
        else:
            self.send_header("Transfer-Encoding", "chunked")
            self.send_header("Cache-Control", "no-store")
        self.end_headers()
        start = time.monotonic()
        with server.clip.open("rb") as source:
            while chunk := source.read(65536):
                if server.cache_status:
                    self.wfile.write(chunk)
                else:
                    self.wfile.write(f"{len(chunk):x}\r\n".encode() + chunk + b"\r\n")
                server.sent = source.tell()
                time.sleep(max(0, server.sent / 8_000_000 - (time.monotonic() - start)))
        if not server.cache_status:
            self.wfile.write(b"0\r\n\r\n")

    def do_POST(self):
        if (self.path not in ("/pass", "/fail", "/removed")
                or self.headers.get("Origin") != self.server.origin):
            self.send_error(403)
            return
        if self.path == "/removed":
            self.server.removed = time.monotonic()
        else:
            self.server.result = self.path
        self.send_response(204)
        self.end_headers()


def measure(args, server, profile):
    browser = Browser(args, profile, None)
    total = server.clip.stat().st_size
    samples = []
    detached = []
    with browser.running(server.origin + "/"):
        deadline = time.monotonic() + 45
        while not server.result and time.monotonic() < deadline:
            browser.alive()
            if 0 < server.sent < total:
                ratio = server.sent / total
                pss, rss, _ = memory_kib(browser.process.pid)
                samples.append((ratio, pss / 1024, rss / 1024))
            elif server.removed and time.monotonic() - server.removed >= 3:
                pss, _, _ = memory_kib(browser.process.pid)
                detached.append(pss / 1024)
            time.sleep(0.15)
    if server.result != "/pass" or server.sent != total or server.invalid.is_set() or not detached:
        raise RuntimeError("the video did not play to completion")

    def window(low, high):
        return round(statistics.median(pss for ratio, pss, _ in samples if low <= ratio < high), 1)

    return dict(binary=str(args.binary), transferred_mib=round(total / 2**20, 2),
                response=f"cacheable {server.cache_status}" if server.cache_status else "no-store chunked",
                pss_at_25_to_40_pct_mib=window(.25, .40), pss_at_80_to_95_pct_mib=window(.8, .95),
                pss_after_removal_mib=round(statistics.median(detached), 1),
                peak_pss_mib=round(max(row[1] for row in samples), 1),
                peak_rss_mib=round(max(row[2] for row in samples), 1), samples=len(samples))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--cache-status", type=int, choices=(200, 206),
                        help="serve a cacheable, known-length 200 or 206 instead of no-store chunked")
    args = parser.parse_args()
    args.binary = args.binary.resolve(strict=True)
    args.software = True
    if not sys.platform.startswith("linux") or not all(
            shutil.which(tool) for tool in ("xvfb-run", "xdotool", "xauth", "ffmpeg")):
        parser.error("Linux, Xvfb, xdotool, xauth and FFmpeg with libx264 are required")
    if os.environ.get("RUB_TEST_XVFB_PID") != str(os.getppid()):
        os.execvp("xvfb-run", ["xvfb-run", "-a", "-s", "-screen 0 1400x900x24",
                              "env", f"RUB_TEST_XVFB_PID={os.getpid()}", sys.executable, *sys.argv])
    with tempfile.TemporaryDirectory(prefix="rub-stream-") as folder:
        with ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
            server.origin = f"http://127.0.0.1:{server.server_port}"
            server.clip = Path(folder) / "video.mp4"
            make_clip(server.clip)
            server.cache_status = args.cache_status
            server.requested = threading.Event()
            server.invalid = threading.Event()
            server.removed = None
            server.sent = 0
            server.result = None
            thread = threading.Thread(target=server.serve_forever, daemon=True)
            thread.start()
            try:
                print(json.dumps(measure(args, server, Path(folder)), indent=2))
            finally:
                server.shutdown()
                thread.join()


if __name__ == "__main__":
    main()
