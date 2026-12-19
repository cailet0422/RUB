"""Serve local HLS VOD streams and verify Servo's request boundaries."""
import argparse
import subprocess
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

ROOT = Path(__file__).resolve().parent
MIME = "application/vnd.apple.mpegurl"


def mux(fmt, loops):
    with tempfile.TemporaryDirectory(prefix="rub-hls-") as folder:
        subprocess.run([
            "ffmpeg", "-nostdin", "-v", "error", "-protocol_whitelist", "file",
            "-stream_loop", str(loops), "-i", str(ROOT / "fixtures" / "avc1.mp4"),
            "-map", "0:v", "-map", "0:a", "-c", "copy", "-f", "hls", "-hls_time", "1.5",
            "-hls_list_size", "0", "-hls_playlist_type", "vod", "-hls_segment_type", fmt,
            "video.m3u8",
        ], cwd=folder, timeout=20, check=True)
        return {p.name: p.read_bytes() for p in Path(folder).iterdir() if p.is_file()}


def cases(other):
    ts = mux("mpegts", 1)
    mp4 = mux("fmp4", 3)
    data = {"/ok/ts.m3u8": ts.pop("video.m3u8")}
    data.update({"/ok/" + key: value for key, value in ts.items()})
    data.update({"/ok/frag/" + key: value for key, value in mp4.items()})
    data["/ok/master.m3u8"] = b"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=200000\nfrag/video.m3u8\n"
    data["/ok/cancel.ts"] = next(iter(ts.values()))
    head = "#EXTM3U\n#EXT-X-TARGETDURATION:2\n"
    for name, entry in {
        "cross": f"#EXTINF:1.5,\n{other}/never.ts\n",
        "redirect": "#EXTINF:1.5,\nredirect.ts\n",
        "policy": "#EXTINF:1.5,\n/blocked.ts\n",
        "encrypted": '#EXT-X-KEY:METHOD=AES-128,URI="/ok/never.key"\n#EXTINF:1.5,\nnever.ts\n',
        "live": "#EXTINF:1.5,\nnever.ts\n",
        "cancel": "#EXTINF:1.5,\ncancel.ts\n" * 12,
    }.items():
        end = "" if name == "live" else "#EXT-X-ENDLIST\n"
        data[f"/ok/{name}.m3u8"] = (head + entry + end).encode()
    return data


class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        server = self.server
        headers = []
        if self.path == "/":
            body, mime = (ROOT / "hls.html").read_bytes(), "text/html; charset=utf-8"
            headers = [
                ("Content-Security-Policy", f"media-src {server.origin}/ok/ {server.other}/"),
                ("Set-Cookie", "manifest=test; Path=/ok/master.m3u8"),
                ("Set-Cookie", "segment=test; Path=/ok/frag/"),
            ]
        elif self.path == "/ok/redirect.ts":
            self.send_response(302)
            self.send_header("Location", server.other + "/never.ts")
            self.end_headers()
            return
        elif self.path in server.data:
            body = server.data[self.path]
            mime = MIME if self.path.endswith(".m3u8") else (
                "video/mp2t" if self.path.endswith(".ts") else "video/mp4")
            if self.path.startswith("/ok/frag/"):
                cookie = self.headers.get("Cookie", "")
                if "segment=test" not in cookie or "manifest=test" in cookie:
                    server.invalid.set()
            if mime != MIME and self.headers.get("Sec-Fetch-Dest") != "video":
                server.invalid.set()
            if self.path == "/ok/cancel.ts":
                server.cancel_count += 1
        else:
            if self.path != "/favicon.ico":
                server.invalid.set()
            self.send_error(404)
            return
        self.send_response(200)
        self.send_header("Content-Type", mime)
        self.send_header("Cache-Control", "no-store")
        for name, value in headers:
            self.send_header(name, value)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        server = self.server
        if self.headers.get("Origin") != server.origin or self.path not in ("/pass", "/fail"):
            self.send_error(403)
            return
        server.passed = self.path == "/pass" and not server.invalid.is_set() and 0 < server.cancel_count < 12
        self.send_response(204 if server.passed else 409)
        self.end_headers()
        server.done.set()


class OtherOrigin(BaseHTTPRequestHandler):
    def do_GET(self):
        self.server.invalid.set()
        self.send_error(403)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, default=8767)
    parser.add_argument("--once", action="store_true")
    args = parser.parse_args()
    with ThreadingHTTPServer(("127.0.0.1", args.port), Handler) as site, \
            ThreadingHTTPServer(("127.0.0.1", 0), OtherOrigin) as other:
        site.origin = f"http://127.0.0.1:{site.server_port}"
        site.other = f"http://127.0.0.1:{other.server_port}"
        site.data = cases(site.other)
        site.cancel_count = 0
        site.invalid = other.invalid = threading.Event()
        site.done = threading.Event()
        print(site.origin + "/", flush=True)
        for server in (site, other):
            threading.Thread(target=server.serve_forever, daemon=True).start()
        passed = site.done.wait(90 if args.once else None) and site.passed
        site.shutdown()
        other.shutdown()
        raise SystemExit(0 if passed else 1)


if __name__ == "__main__":
    main()
