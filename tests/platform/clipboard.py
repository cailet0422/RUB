#!/usr/bin/env python3
"""Check native text copy, denied web access and Ctrl+C/V in a fresh Xvfb.

Usage: python3 -B tests/platform/clipboard.py target/debug/rub
Requires Linux, xvfb-run, xauth, xdotool and tkinter. Never use a real display.
"""
import argparse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import runpy
import subprocess
import tempfile
import threading
import tkinter as tk
from urllib.parse import urlsplit

harness = runpy.run_path(str(Path(__file__).parents[1] / "tools" / "memory.py"))
DENIED = "NotAllowedError"
PAGE = Path(__file__).with_suffix(".html").read_bytes()
FRAME = b"""<!doctype html><style>*{margin:0}button{width:100%;height:80px}</style>
<button>Try both clipboard objects</button>
<script>
document.querySelector('button').onclick = () => {
  const attempt = clip => clip.writeText('frame').then(()=>'ok', err=>err.name);
  Promise.all([attempt(navigator.clipboard), attempt(parent.navigator.clipboard)])
    .then(values => parent.report('frame', values));
};
</script>"""
INSECURE = b"""<!doctype html><script>
fetch('/report/insecure', {method:'POST', body:JSON.stringify([
  isSecureContext, typeof navigator.clipboard, typeof Clipboard
])});
</script>"""


class Site(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def reply(self, page=b""):
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(page)))
        self.end_headers()
        self.wfile.write(page)

    def do_GET(self):
        # For the insecure-origin check this server is a closed proxy. No DNS
        # lookup or network forwarding is performed for the reserved .test host.
        path = urlsplit(self.path).path
        self.reply({"/": PAGE, "/frame": FRAME, "/insecure": INSECURE}.get(path, b""))

    def do_POST(self):
        path = urlsplit(self.path).path
        length = int(self.headers.get("Content-Length", "0"))
        if not path.startswith("/report/") or not 0 < length < 1024:
            return self.send_error(400)
        self.server.results[path[8:]] = json.loads(self.rfile.read(length))
        self.reply()


def check(args, server, root, profile):
    browser = harness["Browser"](args, profile, None)
    port = server.server_port
    browser.settings.update(default_asked=True)
    settings = profile / "settings.json"
    settings.write_text(json.dumps(browser.settings))

    # A private selection owner detects unexpected native clipboard reads,
    # even if the page receives an error after the request has already run.
    requests = []

    def requested(*_):
        requests.append(True)
        return "private fixture"

    for kind in ("UTF8_STRING", "STRING"):
        root.selection_handle(requested, selection="CLIPBOARD", type=kind)
    root.selection_own(selection="CLIPBOARD")
    root.update()

    def wait(predicate, label):
        def poll():
            root.update()
            return browser.alive() and predicate()
        harness["wait_until"](poll, label, timeout=15)

    def expect(name, expected):
        wait(lambda: name in server.results, name)
        result = server.results[name]
        if result != expected:
            raise RuntimeError(f"{name}: {result!r}, expected {expected!r}")

    def tap(row):
        subprocess.run(["xdotool", "windowfocus", "--sync", browser.window, "mousemove",
                        "--window", browser.window, "180", str(158 + 80 * row), "click", "1"],
                       check=True, timeout=5)

    def clipboard_is(expected):
        def matches():
            try:
                return root.clipboard_get(type="UTF8_STRING") == expected
            except tk.TclError:
                return False
        wait(matches, "native X11 clipboard update")

    with browser.running(f"http://127.0.0.1:{port}/"):
        expect("ready", [True, "object", DENIED, DENIED, False, False, False, True])
        tap(0)
        expect("denied", [DENIED] * 7)
        expect("later", DENIED)
        tap(1)
        expect("frame", [DENIED, DENIED])
        if root.selection_own_get(selection="CLIPBOARD") != root or requests:
            raise RuntimeError("Denied actions touched the test clipboard")
        tap(2)
        expect("copied", [True, True, "ok", DENIED, DENIED])
        clipboard_is("RUB 복사 ✓")
        tap(3)
        browser.key("shift+Return")
        expect("modifier", DENIED)
        clipboard_is("RUB 복사 ✓")
        browser.key("Return")
        expect("enter", "ok")
        clipboard_is("RUB enter")
        browser.key("space")
        expect("space", "ok")
        clipboard_is("RUB space")
        tap(4)
        browser.key("ctrl+a")
        browser.key("ctrl+c")
        expect("shortcut", DENIED)
        clipboard_is("Ctrl+C in RUB")
        tap(5)
        browser.key("ctrl+v")
        expect("pasted", True)
        server.results.pop("blurred", None)
        browser.key("ctrl+l")
        expect("blurred", [False, DENIED])
        clipboard_is("Ctrl+C in RUB")
    browser.settings.update(proxy_mode="manual", proxy_host="127.0.0.1",
                            proxy_scheme="http", proxy_port=str(port))
    settings.write_text(json.dumps(browser.settings))
    with browser.running("http://clipboard.rub.test/insecure"):
        expect("insecure", [False, "undefined", "undefined"])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.set_defaults(software=False)
    args = parser.parse_args()
    args.binary = args.binary.resolve(strict=True)
    harness["isolated_display"](parser)
    # Tk must only be initialized after creating the private X11 display.
    root = tk.Tk()
    root.withdraw()
    with tempfile.TemporaryDirectory(prefix="rub-clipboard-") as directory, \
            ThreadingHTTPServer(("127.0.0.1", 0), Site) as server:
        server.results = {}
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            check(args, server, root, Path(directory))
            print("Passed native clipboard, permission, isolation and shortcut checks")
        finally:
            root.destroy()
            server.shutdown()
            thread.join()


if __name__ == "__main__":
    main()
