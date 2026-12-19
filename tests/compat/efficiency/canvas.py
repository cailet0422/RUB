#!/usr/bin/env python3
"""Check clipped reads and writes and time small Canvas 2D pixel reads."""
import argparse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import statistics
import sys
import threading

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from harness import isolated_display, launch, wait_until


class Site(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        if self.headers.get("Host") != self.server.host:
            return self.send_error(400)
        if self.path == "/":
            data = (HERE / "canvas.html").read_bytes()
            mime = "text/html; charset=utf-8"
        elif self.path == "/axis.ttf":
            data = (HERE.parents[1] / "platform" / "axis.ttf").read_bytes()
            mime = "font/ttf"
        else:
            return self.send_error(404)
        self.send_response(200)
        self.send_header("Content-Type", mime)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_POST(self):
        length = self.headers.get("Content-Length", "")
        if (self.path != "/results" or self.headers.get("Host") != self.server.host or
                self.headers.get("Origin") != self.server.origin or not length.isdecimal() or
                len(length) > 6 or not 0 < int(length) <= 100_000):
            return self.send_error(400)
        result = json.loads(self.rfile.read(int(length)))
        self.send_response(204)
        self.end_headers()
        self.server.result = result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--text", action="store_true", help="measure and draw mixed-direction labels")
    parser.add_argument("--fonts", action="store_true")
    parser.add_argument("--transfer", action="store_true", help="check transferred ImageData buffers")
    parser.add_argument("--writes", action="store_true", help="exercise full canvas replacements")
    parser.add_argument("--incremental", action="store_true", help="draw between pixel readbacks")
    parser.add_argument("--crop", action="store_true", help="clip out-of-bounds drawImage sources")
    parser.add_argument("--gradients", action="store_true", help="check gradient stop interpolation")
    parser.add_argument("--shadows", action="store_true", help="check shadow alpha and compositing")
    parser.add_argument("--bench", action="store_true")
    parser.add_argument("--chromium", action="store_true")
    parser.add_argument("--limits", action="store_true", help="also check RUB's readback limits")
    parser.add_argument("--json", type=Path)
    args = parser.parse_args()
    if args.chromium and args.limits:
        parser.error("--limits checks RUB-specific allocation policy")
    isolated_display(parser)
    with ThreadingHTTPServer(("127.0.0.1", 0), Site) as server:
        server.host = f"127.0.0.1:{server.server_port}"
        server.origin = f"http://{server.host}"
        server.result = None
        worker = threading.Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            flags = (("bench", args.bench), ("limits", args.limits), ("fonts", args.fonts),
                     ("transfer", args.transfer), ("writes", args.writes),
                     ("incremental", args.incremental), ("crop", args.crop),
                     ("shadows", args.shadows), ("gradients", args.gradients),
                     ("text", args.text))
            url = server.origin + "/#" + "&".join(key for key, enabled in flags if enabled)
            with launch(args.binary, url, chromium=args.chromium) as browser:
                result = wait_until(lambda: browser.alive() and server.result, "canvas pixel results")
        finally:
            server.shutdown()
            worker.join()
    if "error" in result:
        raise RuntimeError(result["error"])
    cases = result["cases"]
    failed = [test["id"] for test in cases if not test["ok"]]
    print(f"{len(cases) - len(failed)}/{len(cases)} passed")
    for name in failed:
        print("FAIL", name)
    if args.bench:
        for field in ("timings", "writes", "updates", "sparse", "shadows", "labels", "longLines"):
            if field not in result:
                continue
            timings = result[field]
            timings["medianMs"] = statistics.median(timings["timesMs"])
            print(field, json.dumps(timings))
    if args.json:
        args.json.write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
    return bool(failed or not cases)


if __name__ == "__main__":
    sys.exit(main())
