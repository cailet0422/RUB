#!/usr/bin/env python3
"""Exercise RUB navigation with two local origins, an isolated profile and Xvfb."""
import argparse
import collections
import http.server
import json
from pathlib import Path
import runpy
import subprocess
import tempfile
import threading
import time

harness = runpy.run_path(str(Path(__file__).with_name("memory.py")))
Site = harness["Site"]


class Pages(Site):
    requests = collections.Counter()

    def do_POST(self):
        self.rfile.read(int(self.headers.get("Content-Length", 0)))
        self.do_GET()

    def do_GET(self):
        prefix, _, number = self.path.rpartition("/")
        if prefix != "/page" or len(number) != 1 or number not in "123456789":
            return super().do_GET()
        self.requests[self.command, int(number)] += 1
        extra = ""
        if number == "4":
            extra = """
            history.replaceState({n:0}, "", "#start");
            history.pushState({n:1}, "", "#one");
            history.pushState({n:2}, "", "#two");
            addEventListener("popstate", e => fetch("/ready/" + (20 + e.state.n)));
            """
        if number == "5":
            extra = "setTimeout(() => document.querySelector('form').submit(), 300);"
        data = f"""<!doctype html><title>Page {number} {self.command}</title>
        <form action="/page/6" method="POST"><input type="hidden" name="test" value="1"></form>
        <script>addEventListener("load", () => fetch("/ready/{number}")); {extra}</script>""".encode()
        self.send_response(200)
        self.send_header("Cache-Control", "no-store")
        self.send_header("Content-Type", "text/html")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


def check(browser, settle):
    def key(shortcut, delay=0.25):
        browser.key(shortcut)
        time.sleep(delay)

    def visit(target):
        key("ctrl+l", 0.8)
        address = browser.url(target) if isinstance(target, int) else target
        subprocess.run(["xdotool", "type", "--delay", "50", address], check=True, timeout=10)
        time.sleep(0.5)
        key("Return", settle)
        if isinstance(target, int):
            ready(target)

    def ready(page, count=1):
        harness["wait_until"](lambda: browser.alive() and Site.ready[page] >= count,
                              f"event {page}, count {count}", timeout=15)

    with browser.running(browser.url(1)):
        ready(1)
        time.sleep(2 * settle)
        visit("rub://newtab")
        visit(2)
        visit("rub://settings")
        key("alt+Left", settle)
        ready(2, 2)
        # The first focusable control frees eligible background tabs.
        # The server must see page 2 requested again on reactivation.
        key("shift+Escape", 2 * settle)
        key("Tab")
        key("Return", settle)
        key("ctrl+1", settle)
        ready(2, 3)
        key("alt+Left", settle)
        key("alt+Left", settle)
        ready(1, 2)
        key("alt+Right", settle)
        key("alt+Right", settle)
        ready(2, 4)
        key("alt+Right", settle)
        key("alt+Left", settle)
        ready(2, 5)
        print("Passed both directions through discarded tabs, internal pages and different origins", flush=True)

        # Start a fresh branch. The Forward button must now be disabled,
        # leaving four focus steps from the address bar to Back.
        visit(4)
        key("ctrl+l", 0.8)
        for _ in range(4):
            key("shift+Tab")
        key("shift+F10", settle)
        key("Down")
        key("Return", settle)
        ready(20)
        key("alt+Right", settle)
        ready(21)
        key("alt+Right", settle)
        ready(22)
        if Pages.requests["GET", 4] != 1:
            raise RuntimeError("Native pushState traversal reloaded the document")
        print("Passed history menu keyboard navigation and native popstate", flush=True)

        # Reopen a disposed POST result as a GET. Submit afresh on page 5,
        # then force Servo to evict the result from its live document cache.
        visit(5)
        ready(6)
        visit("rub://settings")
        key("alt+Left", settle)
        ready(6, 2)
        if Pages.requests["POST", 6] != 1 or Pages.requests["GET", 6] != 1:
            raise RuntimeError(f"Unexpected form resubmission after view replacement: {Pages.requests}")
        visit(5)
        ready(6, 3)
        for page in (7, 8, 9):
            visit(page)
        for _ in range(3):
            key("alt+Left", settle)
        time.sleep(settle)
    final = json.loads((browser.profile / "session.json").read_text())["windows"][0]["tabs"][0]
    if final["url"] != browser.url(6) or final["title"] != "Error loading page":
        raise RuntimeError(f"Expected the blocked resubmission notice, got {final!r}")
    if Pages.requests["POST", 6] != 2 or Pages.requests["GET", 6] != 1:
        raise RuntimeError(f"Unexpected network replay: {Pages.requests}")
    print("Passed replacement and native history without replaying POST")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--settle", type=float, default=2.0, help="seconds to allow for UI and internal page loads")
    parser.set_defaults(software=False)
    args = parser.parse_args()
    args.binary = args.binary.resolve(strict=True)
    harness["isolated_display"](parser)
    with tempfile.TemporaryDirectory(prefix="rub-history-") as directory, \
            http.server.ThreadingHTTPServer(("127.0.0.1", 0), Pages) as first, \
            http.server.ThreadingHTTPServer(("127.0.0.1", 0), Pages) as second:
        for server in (first, second):
            threading.Thread(target=server.serve_forever, daemon=True).start()

        def url(page):
            port = (second if page == 2 else first).server_port
            return f"http://127.0.0.1:{port}/page/{page}"

        browser = harness["Browser"](args, Path(directory), url)
        browser.settings.update(default_asked=True, search_engine="custom",
                                custom_search=f"http://127.0.0.1:{first.server_port}/search/%s")
        (browser.profile / "settings.json").write_text(json.dumps(browser.settings))
        try:
            check(browser, args.settle)
        finally:
            first.shutdown()
            second.shutdown()


if __name__ == "__main__":
    main()
