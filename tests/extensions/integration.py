#!/usr/bin/env python3
"""Exercise the actual RUB extension UI in a temporary Linux profile and Xvfb."""
import argparse
import http.server
import json
from pathlib import Path
import runpy
import shutil
import subprocess
import tempfile
import threading
import time

HERE = Path(__file__).resolve().parent
harness = runpy.run_path(str(HERE.parent / "tools" / "memory.py"))
wait_until = harness["wait_until"]


class Pages(harness["Site"]):
    events = []

    def do_GET(self):
        if self.path.startswith("/rub-extension-fixture/"):
            data = b"""<!doctype html><title>Checking fixture</title><script>
            addEventListener('load', () => setTimeout(() => {
              const el = document.documentElement;
              const css = getComputedStyle(el).getPropertyValue('--rub-test').trim();
              const seen = [el.dataset.rubTest || 'none', css || 'none', typeof window.chrome,
                            typeof window.browser, typeof window.BRRR].join(',');
              fetch('/event/' + seen);
            }, 1500));
            </script>"""
        elif self.path.startswith("/event/"):
            self.events.append(self.path[len("/event/"):])
            data = b"ok"
        else:
            return super().do_GET()
        self.send_response(200)
        self.send_header("Cache-Control", "no-store")
        self.send_header("Content-Type", "text/html")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


def check(browser, settle):
    profile = browser.profile
    ext_id = "a" * 32
    package = profile / "extensions" / "fixture"
    registry = profile / "extensions.json"
    approval = profile / "extension-permissions" / (ext_id + ".json")
    session = profile / "session.json"
    shutil.copytree(HERE / "fixture", package)
    # Start with the packaged test fixture disabled, as in an existing profile.
    # The host's genuine consent and keyboard handlers perform activation.
    item = dict(servo_approved=False, id=ext_id, dir="fixture", source="local", name="RUB fixture",
                version="1.0", popup="popup.html", options="options.html", newtab="options.html",
                installed=1, enabled=False)
    registry.write_text(json.dumps({"items": [item]}))
    browser.settings.update(default_asked=True, pinned_extensions=[ext_id], search_engine="custom",
                            custom_search=browser.url("search/%s"))
    (profile / "settings.json").write_text(json.dumps(browser.settings))

    def enabled():
        record = json.loads(registry.read_text())["items"][0]
        return record["enabled"] and record["servo_approved"]

    def key(shortcut, delay=0.4):
        browser.key(shortcut)
        time.sleep(delay)

    def click(x, y):
        # Fixed 1400x900 isolated display. English defaults put the first card
        # at the left, with the pinned action beside the address bar.
        browser.alive()
        subprocess.run(["xdotool", "mousemove", str(x), str(y), "click", "1"], timeout=5, check=True)
        time.sleep(settle)

    def expect_page(number, expected):
        wait_until(lambda: browser.alive() and len(Pages.events) >= number, "fixture page event")
        if Pages.events[-1] != expected:
            raise RuntimeError(f"Unexpected site-visible API, script order or stylesheet: {Pages.events}")

    def visit(path):
        key("ctrl+l", 0.8)
        subprocess.run(["xdotool", "type", "--delay", "50", browser.url(path)], timeout=10, check=True)
        time.sleep(0.6)
        key("Return")

    def expect_saved(count):
        tabs = json.loads(session.read_text())["windows"][0]["tabs"]
        if not any(t["title"] == f"Saved popup views {count}" for t in tabs):
            raise RuntimeError(f"Expected saved counter {count}, got {tabs}")

    with browser.running("rub://extensions"):
        time.sleep(3 * settle)
        click(484, 499)
        key("Escape", settle)
        if enabled() or approval.exists():
            raise RuntimeError("Cancelled review activated an extension")
        click(484, 499)
        key("Tab")
        key("Return", settle)
        wait_until(lambda: browser.alive() and approval.is_file() and enabled(), "extension approval")
        print("Passed cancellation and keyboard consent", flush=True)
        click(1146, 103)
        key("Escape")
        key("ctrl+t", settle)
        click(1146, 103)
        key("Escape", settle)
        key("ctrl+t", settle)
        visit("allowed")
        expect_page(1, "start-end-idle,matched,undefined,undefined,undefined")
        visit("skip/excluded")
        expect_page(2, "none,none,undefined,undefined,undefined")
    expect_saved(2)
    print("Passed popup, new tab, cross-document storage updates and site restrictions", flush=True)

    with browser.running("rub://extensions"):
        time.sleep(3 * settle)
        key("ctrl+t", settle)
    expect_saved(2)
    saved = session.read_bytes()
    with browser.running("--incognito", browser.url("private")):
        expect_page(3, "none,none,undefined,undefined,undefined")
    if session.read_bytes() != saved or not enabled():
        raise RuntimeError("Private browsing changed the regular session or approval")
    print("Passed persistent storage and private-window isolation", flush=True)

    with browser.running("rub://extensions"):
        time.sleep(3 * settle)
        key("ctrl+t", settle)
        key("ctrl+1", settle)
        click(484, 499)
        wait_until(lambda: browser.alive() and not approval.exists() and not enabled(), "extension disable")
    tabs = json.loads(session.read_text())["windows"][0]["tabs"]
    if len(tabs) != 2 or any(t["url"] != "https://rub.invalid/extensions" for t in tabs):
        raise RuntimeError(f"Extension tab left active after disabling: {tabs}")
    print("Passed disable and disposal of package documents")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--settle", type=float, default=3.0, help="seconds per UI operation on the isolated display")
    parser.set_defaults(software=False)
    args = parser.parse_args()
    args.binary = args.binary.resolve(strict=True)
    harness["isolated_display"](parser)
    with tempfile.TemporaryDirectory(prefix="rub-extension-") as directory, \
            http.server.ThreadingHTTPServer(("127.0.0.1", 0), Pages) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()

        def url(path):
            return f"http://127.0.0.1:{server.server_port}/rub-extension-fixture/{path}"

        browser = harness["Browser"](args, Path(directory), url)
        try:
            check(browser, args.settle)
        finally:
            server.shutdown()


if __name__ == "__main__":
    main()
