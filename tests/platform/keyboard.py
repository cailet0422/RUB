#!/usr/bin/env python3
"""Test Hangul input and address shortcuts on a private Linux X11 display.

Usage: python3 -B tests/platform/keyboard.py target/debug/rub
Requires xvfb-run, xauth, xmodmap and xdotool.
"""
import argparse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import runpy
import shutil
import signal
import subprocess
import tempfile
import threading
from urllib.parse import parse_qs, urlsplit

harness = runpy.run_path(str(Path(__file__).parents[1] / "tools" / "memory.py"))
PAGE = """<!doctype html><meta charset=utf-8>
<style>input{width:95%;height:90vh}</style><input id=field autofocus>
<script>
function report(path, value) { fetch('/'+path+'?q='+encodeURIComponent(value)); }
let live = location.pathname === '/';
field.onclick = () => report('focus', document.activeElement === field);
field.oninput = () => {
  if (live && field.value === '한글abc') {
    live = false;
    report('input', field.value);
  }
};
field.onkeydown = e => {
  if (!live && (e.key.length === 1 || e.key === 'Enter')) report('key', e.key);
};
window.onload = () => report('ready', location.pathname);
</script>""".encode()


class Site(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        request = urlsplit(self.path)
        page = PAGE if request.path in ("/", "/search") else b""
        if request.query:
            self.server.events.append((request.path, parse_qs(request.query).get("q", [""])[0]))
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(page)))
        self.end_headers()
        self.wfile.write(page)


def check(args, server, profile):
    browser = harness["Browser"](args, profile, None)
    base = f"http://127.0.0.1:{server.server_port}"
    browser.settings.update(default_asked=True, search_engine="custom", custom_search=base + "/search?q=%s")
    (profile / "settings.json").write_text(json.dumps(browser.settings))

    def wait(predicate, name):
        harness["wait_until"](lambda: browser.alive() and predicate(), name, timeout=15)

    def xd(*commands):
        subprocess.run(["xdotool", *commands], check=True, timeout=5)

    def focus():
        server.events.clear()
        xd("windowfocus", "--sync", browser.window, "mousemove", "--window", browser.window,
           "400", "300", "click", "1")
        wait(lambda: ("/focus", "true") in server.events, "page input focus")

    def expect_search(source, text):
        wait(lambda: any(path in ("/key", "/search") for path, _ in server.events),
             "keyboard input delivery")
        observed = [(path, value) for path, value in server.events if path in ("/key", "/search")]
        if observed != [("/search", text)]:
            raise RuntimeError(f"{source} misdirected or lost input: {observed!r}")
        wait(lambda: ("/ready", "/search") in server.events, "search page")

    with browser.running(base + "/"):
        wait(lambda: ("/ready", "/") in server.events, "first page")
        # Keep the Unicode keysyms mapped for the whole test. xdotool type
        # otherwise removes them before asynchronous XKB clients can read them.
        subprocess.run(["xmodmap", "-e", "keycode 8 = UD55C", "-e", "keycode 93 = UAE00"],
                       check=True, timeout=5)
        focus()
        xd("type", "--delay", "100", "한글abc")
        wait(lambda: ("/input", "한글abc") in server.events, "page Hangul input")
        for index, shortcut in enumerate(("ctrl+l", "ctrl+t")):
            focus()
            # Queue an entire native input batch in this test's private Xvfb.
            # Only pause the browser process created by this context manager.
            browser.process.send_signal(signal.SIGSTOP)
            try:
                xd("key", "--delay", "0", shortcut, "UD55C", "UAE00", "a", "b", "c", str(index), "Return")
            finally:
                browser.process.send_signal(signal.SIGCONT)
            expect_search(shortcut, "한글abc" + str(index))
        # A pointer focus must still select the whole URL and allow editing.
        focus()
        xd("mousemove", "--window", browser.window, "551", "59", "click", "1")
        xd("key", "--delay", "80", "m", "o", "u", "s", "e", "Home", "Delete", "End", "x", "Return")
        expect_search("mouse", "ousex")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.set_defaults(software=False)
    args = parser.parse_args()
    args.binary = args.binary.resolve(strict=True)
    if not shutil.which("xmodmap"):
        parser.error("xmodmap is required")
    harness["isolated_display"](parser)
    with tempfile.TemporaryDirectory(prefix="rub-keyboard-") as directory, \
            ThreadingHTTPServer(("127.0.0.1", 0), Site) as server:
        server.events = []
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            check(args, server, Path(directory))
            print("Passed Hangul, Ctrl+L/T input isolation and address editing")
        finally:
            server.shutdown()
            thread.join()


if __name__ == "__main__":
    main()
