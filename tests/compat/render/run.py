#!/usr/bin/env python3
"""Real CSSOM, geometry and synchronous style + layout throughput checks."""
import argparse
import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import queue
import sys
import threading
import time

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from harness import isolated_display, launch


class Site(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        if self.headers.get("Host") != self.server.host or self.path != "/":
            return self.send_error(404)
        data = (HERE / "index.html").read_bytes()
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(data)))
        self.send_header("Content-Security-Policy", "default-src 'self' 'unsafe-inline'")
        self.end_headers()
        self.wfile.write(data)

    def do_POST(self):
        size = self.headers.get("Content-Length", "")
        if (self.path != "/results" or self.headers.get("Host") != self.server.host
                or self.headers.get("Origin") != self.server.origin
                or not size.isdecimal() or len(size) > 6 or not 0 < int(size) < 120000):
            return self.send_error(400)
        self.server.results.put(json.loads(self.rfile.read(int(size))))
        self.send_response(204)
        self.end_headers()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--json", type=Path, required=True)
    parser.add_argument("--chromium", action="store_true")
    parser.add_argument("--bench", action="store_true", help="Also time repeated style/layout flushes")
    args = parser.parse_args()
    isolated_display(parser)
    with ThreadingHTTPServer(("127.0.0.1", 0), Site) as server:
        server.host = f"127.0.0.1:{server.server_port}"
        server.origin = "http://" + server.host
        server.results = queue.Queue()
        worker = threading.Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            url = server.origin + ("/#bench" if args.bench else "/")
            with launch(args.binary, url, chromium=args.chromium) as browser:
                deadline = time.monotonic() + (480 if args.bench else 45)
                while time.monotonic() < deadline:
                    browser.alive()
                    try:
                        result = server.results.get(timeout=.3)
                        break
                    except queue.Empty:
                        pass
                else:
                    raise TimeoutError("The page did not deliver a result")
        finally:
            server.shutdown()
            worker.join()
    with args.binary.open("rb") as binary:
        result["binarySha256"] = hashlib.file_digest(binary, "sha256").hexdigest()
    cases = result["cases"]
    failed = [row for row in cases if not row["ok"]]
    result.update(passed=len(cases) - len(failed), failed=len(failed))
    args.json.parent.mkdir(parents=True, exist_ok=True)
    args.json.write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
    for row in failed:
        print(row["id"], "expected", row["expected"], "saw", row.get("actual", "<undefined>"))
    for name, stats in result["timings"].items():
        print(name, stats["medianMs"], "ms", "checksum", stats["checksum"])
    print(result["passed"], "passed,", result["failed"], "failed")
    return bool(failed or not cases)


if __name__ == "__main__":
    sys.exit(main())
