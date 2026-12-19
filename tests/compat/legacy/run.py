#!/usr/bin/env python3
"""Run legacy-layout and byte-decoding fixtures on an isolated local display."""
import argparse
import base64
import http.server
import json
from pathlib import Path
import sys
import threading

sys.dont_write_bytecode = True
HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from harness import isolated_display, launch, wait_until
import fixtures

PIXEL = base64.b64decode("R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw==")


class Site(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def answer(self, mime, data):
        self.send_response(200)
        self.send_header("Content-Type", mime)
        self.send_header("Content-Length", str(len(data)))
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        self.wfile.write(data)

    def echo(self, query):
        name = self.path.split("?", 1)[0].removeprefix("/echo/")
        if not name.startswith("form-kr-") or "/case/" + name not in self.server.pages:
            self.send_error(404)
            return
        self.answer("text/html; charset=utf-8", fixtures.reply(name, self.command, query))

    def do_GET(self):
        if self.path == "/probe.js":
            self.answer("text/javascript; charset=utf-8", (HERE / "probe.js").read_bytes())
        elif self.path.startswith("/echo/") and "?" in self.path:
            self.echo(self.path.split("?", 1)[1].encode("ascii"))
        elif self.path in fixtures.STYLES:
            self.answer(*fixtures.STYLES[self.path])
        elif self.path == "/empty.xml":
            self.answer("application/xml", b'<?xml version="1.0"?><root><item>XML</item></root>')
        elif self.path == "/empty":
            self.answer("text/html", b"<!doctype html><title>Empty frame</title>")
        elif self.path == "/frame?a=1":
            self.answer("text/html", b"""<!doctype html><title>Frame response</title>
                <script>if (parent !== window) parent.postMessage("result", location.origin);
                else fetch("/report/case/named-frame", {method:"POST",body:JSON.stringify([
                  {test:"target", expected:"frame", actual:"top", passed:false}
                ])});</script>""")
        elif self.path in ("/legacy.js", "/charset.js"):
            variable = "inheritedScript" if self.path == "/legacy.js" else "charsetScript"
            self.answer("text/javascript", f'window.{variable}="한글 뷁";'.encode("cp949"))
        elif self.path == "/pixel.gif":
            self.answer("image/gif", PIXEL)
        elif self.path in self.server.pages:
            self.answer(*self.server.pages[self.path])
        else:
            self.send_error(404)

    def do_POST(self):
        page = self.path.removeprefix("/report")
        size = int(self.headers.get("Content-Length", "0"))
        if self.path.startswith("/echo/") and 0 < size < 2048:
            self.echo(self.rfile.read(size))
            return
        if (self.path != "/report" + page or page not in self.server.pages or not 0 < size < 65536
                or self.headers.get("Origin") != self.server.origin):
            self.send_error(400)
            return
        rows = json.loads(self.rfile.read(size))
        if not rows or not isinstance(rows, list):
            self.send_error(400)
            return
        self.server.results[page] = rows
        self.answer("text/plain", self.server.follow[page].encode("ascii"))


def run(args, server):
    server.origin = f"http://127.0.0.1:{server.server_port}"
    server.results = {}
    server.pages = {"/case/" + name: data for name, data in fixtures.build().items()}
    pages = list(server.pages)
    server.follow = dict(zip(pages, pages[1:] + [""]))
    threading.Thread(target=server.serve_forever, daemon=True).start()
    try:
        with launch(args.binary, server.origin + pages[0], chromium=args.chromium) as browser:
            for page in pages:
                wait_until(lambda: browser.alive() and page in server.results, page)
    finally:
        server.shutdown()
        cases = []
        for page in pages:
            checks = server.results.get(page, [{"test": "missing report", "passed": False}])
            for check in checks:
                case = dict(id="legacy/" + page.split("/")[-1] + "/" + check["test"], ok=check["passed"],
                            actual=check.get("actual", check.get("error")), expected=check.get("expected"))
                if "elapsed_ms" in check:
                    case["elapsed_ms"] = check["elapsed_ms"]
                cases.append(case)
        failed = [case for case in cases if not case["ok"]]
        result = dict(binary=str(args.binary), pages=len(pages), passed=len(cases) - len(failed), failed=len(failed), cases=cases)
        if args.json:
            args.json.write_text(json.dumps(result, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
        for error in failed:
            print(json.dumps(error, ensure_ascii=False))
        print(f"{len(cases) - len(failed)}/{len(cases)} passed, {len(failed)} failed on {len(pages)} pages")
    return int(bool(failed))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--json", type=Path)
    parser.add_argument("--chromium", action="store_true", help="compare against local Chromium")
    args = parser.parse_args()
    args.binary = args.binary.resolve(strict=True)
    isolated_display(parser)
    with http.server.ThreadingHTTPServer(("127.0.0.1", 0), Site) as server:
        return run(args, server)


if __name__ == "__main__":
    raise SystemExit(main())
