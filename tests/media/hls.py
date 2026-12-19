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
    return data, ranged(data, ts, mp4, other)


def ranged(data, ts, mp4, other):
    # Non-media bytes before and after the requested windows catch a client
    # that feeds the entire representation to the player on a 200 response.
    paths = {}
    head = "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-TARGETDURATION:2\n"
    end = "#EXT-X-ENDLIST\n"
    for name, mode, source in [
        ("range-ts", "partial", ts),
        ("range-mp4", "partial", mp4),
        ("range-full", "full", mp4),
    ]:
        body = bytearray(b"unused prefix")
        ranges = []
        path = f"/ok/frag/{name},video.mp4" if source is mp4 else "/ok/range.ts"
        playlist = head
        if source is mp4:
            init = source["init.mp4"]
            ranges.append((len(body), len(init)))
            playlist += f'#EXT-X-MAP:BYTERANGE="{len(init)}@{len(body)}",URI="{path}"\n'
            body.extend(init)
        for i, key in enumerate(sorted(k for k in source if k.endswith((".ts", ".m4s")))):
            part = source[key]
            offset = "" if i % 2 else f"@{len(body)}"
            playlist += f"#EXTINF:1.5,\n#EXT-X-BYTERANGE:{len(part)}{offset}\n{path}\n"
            ranges.append((len(body), len(part)))
            body.extend(part)
        data[f"/ok/{name}.m3u8"] = (playlist + end).encode()
        paths[path] = (bytes(body) + b"suffix", ranges, mode)

    never = "#EXTINF:1.5,\nnever.ts\n"
    first = "#EXTINF:1.5,\n#EXT-X-BYTERANGE:"
    for name, entry in {
        "no-offset": first + "188\nnever.ts\n",
        "other-file": first + "188@0\nnever.ts\n" + first + "188\nchanged.ts\n",
        "too-big": first + "16777217@0\nnever.ts\n",
        "overflow": first + "188@18446744073709551615\nnever.ts\n",
        "bad-map": '#EXT-X-MAP:URI="never.mp4",BYTERANGE="128"\n' + never,
        "cross-range": first + f"188@4\n{other}/never.ts\n",
        "policy-range": first + "188@4\n/blocked.ts\n",
    }.items():
        data[f"/ok/{name}.m3u8"] = (head + entry + end).encode()

    # Every invalid response must end the fetch immediately. A fallback
    # request or fetching the following segment fails the server-side check.
    for mode in ("shifted", "bad-total", "duplicate", "short", "no-size",
                 "short-full", "redirect-map", "wrong-map"):
        is_map = mode.endswith("-map")
        path = f"/ok/{mode}.bin"
        payload = mp4["init.mp4"] if is_map else ts["video0.ts"]
        interval = f"{len(payload)}@17"
        entry = (f'#EXT-X-MAP:URI="{path}",BYTERANGE="{interval}"\n' if is_map
                 else first + interval + "\n" + path + "\n")
        data[f"/ok/{mode}.m3u8"] = (head + entry + never + end).encode()
        paths[path] = (bytes(17) + payload + bytes(10), [(17, len(payload))], mode)
    return paths


def range_response(handler):
    server, path = handler.server, handler.path
    body, ranges, mode = server.ranges[path]
    index = server.requests[path]
    server.requests[path] += 1
    expected = ranges[index % len(ranges)]
    start, count = expected
    last = start + count - 1
    if (handler.headers.get_all("Range") != [f"bytes={start}-{last}"]
            or handler.headers.get("Accept-Encoding") != "identity"
            or handler.headers.get("Sec-Fetch-Dest") != "video"
            or (mode not in ("partial", "full") and index > 0)):
        server.invalid.set()
        handler.send_error(400)
        return
    if path.startswith("/ok/frag/"):
        cookie = handler.headers.get("Cookie", "")
        if "segment=test" not in cookie or "manifest=test" in cookie:
            server.invalid.set()
    if mode == "redirect-map":
        handler.send_response(302)
        handler.send_header("Location", server.other + "/never.mp4")
        handler.end_headers()
        return
    if mode in ("full", "short-full"):
        handler.send_response(200)
        if mode == "short-full":
            body = body[:last]
    else:
        handler.send_response(206)
        total = last if mode == "bad-total" else len(body)
        offset = int(mode in ("shifted", "wrong-map"))
        value = f"bytes {start + offset}-{last + offset}/{total}"
        handler.send_header("Content-Range", value)
        if mode == "duplicate":
            handler.send_header("Content-Range", value)
        body = body[start:last + 1]
    handler.send_header("Content-Type", "video/mp4" if path.endswith(".mp4") else "video/mp2t")
    handler.send_header("Cache-Control", "no-store")
    if mode != "no-size":
        handler.send_header("Content-Length", str(len(body)))
    handler.end_headers()
    if mode == "short":
        body = body[:-188]
    try:
        handler.wfile.write(body)
    except (BrokenPipeError, ConnectionResetError):
        # A header rejection can close the socket before the body arrives.
        pass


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
        elif self.path in server.ranges:
            return range_response(self)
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
        expected = all(server.requests[path] >= len(ranges)
                       for path, (_, ranges, _) in server.ranges.items())
        self.log_message("Range requests %r", server.requests)
        body = self.rfile.read(min(int(self.headers.get("Content-Length", 0)), 2048))
        if body:
            self.log_message("Failed checks %r", body.decode("utf-8", "replace"))
        server.passed = (self.path == "/pass" and expected and not server.invalid.is_set()
                         and 0 < server.cancel_count < 12)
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
        site.data, site.ranges = cases(site.other)
        site.requests = dict.fromkeys(site.ranges, 0)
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
