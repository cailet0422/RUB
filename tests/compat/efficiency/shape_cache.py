#!/usr/bin/env python3
"""Measure Canvas shaping CPU and retained memory on Linux with Xvfb."""
import argparse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import sys
import threading

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from harness import isolated_display, launch, wait_until


def counters(pid):
    proc = Path("/proc") / str(pid)
    rss_kib = next(int(s.split()[1]) for s in (proc / "smaps_rollup").read_text().splitlines()
                   if s.startswith("Anonymous:"))
    times = {}
    for tid in (proc / "task").iterdir():
        try:
            name = (tid / "comm").read_text().strip()
            times[(int(tid.name), name)] = int((tid / "schedstat").read_text().split()[0])
        except FileNotFoundError:
            continue
    return rss_kib, times


class Site(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        if self.path != "/" or self.headers.get("Host") != self.server.host:
            return self.send_error(404)
        data = (HERE / "shape_cache.html").read_bytes()
        self.send_response(200)
        self.send_header("Content-Type", "text/html;charset=utf-8")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_POST(self):
        length = self.headers.get("Content-Length", "")
        if (self.path != "/sample" or self.headers.get("Host") != self.server.host or
                self.headers.get("Origin") != self.server.origin or not length.isdecimal() or
                len(length) > 5 or not 0 < int(length) <= 1024):
            return self.send_error(400)
        row = json.loads(self.rfile.read(int(length)))
        if not self.server.initialized.wait(5):
            return self.send_error(500)
        rss, times = counters(self.server.pid)
        row["anonMiB"] = round(rss / 1024, 2)
        if self.server.previous:
            delta = {k: v - self.server.previous[k] for k, v in times.items()
                     if k in self.server.previous}
            row["scriptMs"] = round(sum(v for (_, name), v in delta.items()
                                        if name.startswith("Script#")) / 1e6, 2)
            row["cpuMs"] = round(sum(delta.values()) / 1e6, 2)
        self.server.previous = times
        self.server.results.append(row)
        self.send_response(204)
        self.end_headers()


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("binary", type=Path)
    p.add_argument("--stress", action="store_true")
    p.add_argument("--count", type=int, default=1024)
    p.add_argument("--length", type=int, default=2048)
    args = p.parse_args()
    if not (32 <= args.count <= 4096 and 16 <= args.length <= 4096):
        p.error("use 32–4096 rows of 16–4096 letters")
    isolated_display(p)
    with ThreadingHTTPServer(("127.0.0.1", 0), Site) as server:
        server.host = f"127.0.0.1:{server.server_port}"
        server.origin = "http://" + server.host
        server.previous = {}
        server.initialized = threading.Event()
        server.results = []
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            args_fragment = f"stress&count={args.count}&length={args.length}" if args.stress else ""
            with launch(args.binary, server.origin + "/#" + args_fragment) as browser:
                server.pid = browser.process.pid
                server.initialized.set()
                wait_until(lambda: browser.alive() and server.results and
                           server.results[-1]["phase"] in {"done", "error"},
                           "Canvas shape cache", timeout=90)
                if server.results[-1]["phase"] == "error":
                    raise RuntimeError(server.results[-1]["sum"])
        finally:
            server.shutdown()
            thread.join()
        print(json.dumps(server.results))


if __name__ == "__main__":
    main()
