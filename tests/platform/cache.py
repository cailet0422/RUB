#!/usr/bin/env python3
"""Run the packaged engine against cacheable bodies on an isolated loopback origin."""
import argparse
from collections import Counter
import http.server
import json
from pathlib import Path
import runpy
import tempfile
import threading
import time

harness = runpy.run_path(str(Path(__file__).parents[1] / "tools" / "memory.py"))
MIB = 1024 * 1024
PAGE = b"""<!doctype html><title>HTTP memory budget</title>
<script>
async function read(path, expected=4*1024*1024, variant, active) {
    const headers = variant ? {'X-Sample': variant} : {};
    const bytes = new Uint8Array(await (active || await fetch('/'+path, {headers})).arrayBuffer());
    const tag = variant ? variant.charCodeAt(0) : 90;
    if (bytes.length !== expected || bytes[0] !== tag || bytes[bytes.length-1] !== tag)
        throw Error('wrong body '+path+' '+bytes.length);
}
(async () => {
    await read("small", 4096);
    await read("small", 4096);
    await read("never", 4096);
    await read("never", 4096);
    await fetch("/measure/before");
    for (let i=0; i<20; ++i) {
        await read("payload/"+i);
        await read("small", 4096);
    }
    await fetch("/measure/after");
    await read("payload/19");
    await read("payload/0");
    await read("big", 9*1024*1024);
    await read("big", 9*1024*1024);
    for (const id of ["A", "B", "C", "C", "A"]) await read("variant", 4194304, id);
    // A URL can only be reused once its cacheability headers are known.
    const pending = await fetch("/slow");
    await Promise.all([read("slow", 4*1024*1024, null, pending), read("slow"), read("slow")]);
    await fetch("/done");
})().catch(error => fetch("/failed?"+encodeURIComponent(error)));
</script>"""


class Site(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        path = self.path[1:]
        variant = self.headers.get("X-Sample")
        with self.server.lock:
            self.server.requests[path + (variant or "")] += 1
        size = {"big": 9 * MIB, "small": 4096, "never": 4096}.get(path, 4 * MIB)
        kind, body = "application/octet-stream", None
        if not path:
            kind, body = "text/html", PAGE
        elif path.startswith("measure/"):
            phase = path.split("/")[1]
            self.server.browser.sample(phase)
            body = b"ok"
        elif path.startswith(("done", "failed", "favicon")):
            body = b"ok"
        cache = "no-store" if body is not None or path == "never" else "max-age=3600"
        self.send_response(200)
        self.send_header("Content-Type", kind)
        self.send_header("Cache-Control", cache)
        self.send_header("Content-Length", str(len(body) if body is not None else size))
        if variant:
            self.send_header("Vary", "X-Sample")
        self.end_headers()
        if body is not None:
            self.wfile.write(body)
        else:
            block = (variant or "Z").encode("ascii") * min(size, 65536)
            if path == "slow":
                time.sleep(0.3)
            for _ in range(size // len(block)):
                self.wfile.write(block)
        if path.startswith(("done", "failed")):
            self.server.done.set()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--report-only", action="store_true", help="measure an older build without eviction checks")
    parser.set_defaults(settle=2, software=False)
    args = parser.parse_args()
    args.binary = args.binary.resolve(strict=True)
    harness["isolated_display"](parser)
    with tempfile.TemporaryDirectory(prefix="rub-cache-") as tmp:
        with http.server.ThreadingHTTPServer(("127.0.0.1", 0), Site) as server:
            url = f"http://127.0.0.1:{server.server_port}/"
            server.lock = threading.Lock()
            server.requests = counts = Counter()
            server.done = threading.Event()
            server.browser = browser = harness["Browser"](args, Path(tmp), lambda n: url)
            thread = threading.Thread(target=server.serve_forever, daemon=True)
            thread.start()
            try:
                with browser.running(url):
                    harness["wait_until"](lambda: browser.alive() and server.done.is_set(), "cache load", 90)
            finally:
                server.shutdown()
                thread.join()
    print(json.dumps(dict(requests=counts, samples=browser.samples)), flush=True)
    assert counts["done"] == 1, counts
    assert counts["small"] == 1 and counts["never"] == 2, counts
    assert counts["payload/19"] == counts["variantC"] == counts["slow"] == 1, counts
    if not args.report_only:
        assert counts["payload/0"] == counts["big"] == counts["variantA"] == 2, counts


if __name__ == "__main__":
    main()
