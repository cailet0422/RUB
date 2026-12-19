#!/usr/bin/env python3
"""Exercise the desktop browser against an isolated HTTP origin on Linux."""
import argparse
from http.server import ThreadingHTTPServer
import json
from pathlib import Path
import runpy
import subprocess
import tempfile
import threading
import time

from fixtures import BINARY, Site

harness = runpy.run_path(str(Path(__file__).parent.parent / "tools/memory.py"))
until = harness["wait_until"]


def check(condition, message):
    if not condition:
        raise RuntimeError(message)


def read(path):
    try:
        return json.loads(path.read_text())
    except (FileNotFoundError, json.JSONDecodeError):
        return {}


class Desktop(harness["Browser"]):
    def configure(self, **options):
        self.settings.update(options)
        (self.profile / "settings.json").write_text(json.dumps(self.settings))

    def hit(self, path, times=1, method="GET"):
        until(lambda: self.alive() and Site.hits[method, path] >= times, f"{method} {path} x {times}")
        time.sleep(self.args.settle)

    def tap(self, x, y):
        # Coordinates relative to the window (independent of the Xvfb size).
        self.alive()
        subprocess.run(["xdotool", "windowfocus", "--sync", self.window, "mousemove", "--window",
                        self.window, str(x), str(y), "click", "1"], check=True, timeout=5)

    def expect_download(self, path, state="done"):
        def item():
            for entry in read(self.profile / "downloads.json").get("items", []):
                if entry["url"] == self.url(path) and entry["state"] == state:
                    return entry

        row = until(lambda: self.alive() and item(), f"{path} {state}", timeout=12)
        output = Path(row["path"])
        if state == "done":
            check(output.parent == self.downloads, f"Wrong download folder {output}")
            check(output.read_bytes() == BINARY, f"Download content mismatch {output}")
            check(output.name.startswith("한글"), f"Extended filename lost {output.name}")
        else:
            check(not output.exists(), "Incomplete download published")
        time.sleep(self.args.settle)
        return output

    def page_color(self, expected, x=640, y=420):
        # import returns exactly one 8-bit RGB pixel from the visible window.
        def match():
            self.alive()
            pixel = subprocess.check_output(["import", "-window", self.window, "-crop", f"1x1+{x}+{y}",
                                             "-depth", "8", "rgb:-"], timeout=5)
            return len(pixel) == 3 and all(abs(a - b) < 10 for a, b in zip(pixel, expected))
        until(match, f"pixel ({x},{y}) == {expected}", timeout=20)

    def documents(self):
        self.downloads = self.profile / "downloads"
        self.downloads.mkdir()
        self.configure(download_dir=str(self.downloads), default_asked=True)
        with self.running(self.url("/")):
            self.hit("/subresource")
            check(not list(self.downloads.iterdir()), "Subresource initiated a download")
            self.tap(640, 158)
            self.hit("/form", method="POST")
            first = self.expect_download("/form")
            check(Site.hits["POST", "/form"] == 1 and not Site.hits["GET", "/form"],
                  "POST attachment replayed")
            self.tap(640, 398)
            self.hit("/short")
            self.expect_download("/short", "failed")
            self.tap(640, 478)
            self.hit("/redirect")
            self.hit("/attachment")
            second = self.expect_download("/attachment")
            check(first != second and first.read_bytes() == BINARY, "Overwrote a previous download")
            check(Site.hits["GET", "/attachment"] == 1, "Attachment requested twice")
            print("Passed authenticated POST, filename, redirect and truncated body checks", flush=True)
            self.tap(640, 318)
            self.hit("/file.pdf")
            self.page_color((255, 0, 0))
            self.tap(710, 212)
            self.page_color((0, 0, 255))
            time.sleep(self.args.settle)
        session = read(self.profile / "session.json")
        check("rub-pdf-" not in json.dumps(session), f"Leaked temporary path {session}")
        tabs = session["windows"][0]["tabs"]
        check(tabs[0]["url"] == self.url("/file.pdf"), f"Saved an internal URL {tabs}")
        with self.running("--restore"):
            self.hit("/file.pdf", 2)
            self.page_color((255, 0, 0))
        print("Passed two-page PDF rendering, external URL persistence and restore", flush=True)
        with self.running(self.url("/auto")):
            self.hit("/auto")
            time.sleep(1)
            check(set(self.downloads.iterdir()) == {first, second}, "Unprompted download")
        print("Passed unsolicited download check", flush=True)

    def theme(self):
        self.configure(default_asked=True, theme="light", force_dark_web=True)
        with self.running(self.url("/bright")):
            self.hit("/bright")
            self.page_color((0, 0, 0))
            self.page_color((255, 0, 0), 100, 204)
        with self.running(self.url("/native-dark")):
            self.hit("/native-dark")
            self.page_color((23, 69, 46))
            self.page_color((255, 0, 0), 100, 204)
        self.configure(force_dark_web=False)
        with self.running(self.url("/bright")):
            self.hit("/bright", 2)
            self.page_color((255, 255, 255))
        print("Passed forced dark mode, native dark preference and unfiltered canvas", flush=True)

    def tools(self):
        self.configure(default_asked=True)
        page = Path(__file__).parent.parent / "tools/dom.cjs"
        Site.tools = subprocess.check_output(["node", page], timeout=15) + b"""
          <script>addEventListener("load",() => fetch("/report/tools", {
            method: "POST", body: JSON.stringify({title:document.title, detail:document.getElementById("output").textContent})
          }));</script>"""
        with self.running(self.url("/tools")):
            report = until(lambda: self.alive() and Site.reports.get("/report/tools"), "DOM regression page")
            check(report["title"].endswith(" passed") and report["detail"].startswith("Passed"), str(report))
            print(report["title"], flush=True)

    def layout(self):
        self.configure(default_asked=True, force_dark=False)
        with self.running(self.url("/layout.html")):
            report = until(lambda: self.alive() and Site.reports.get("/report/layout"), "CSS metrics")
            print("CSS layout", report, flush=True)
            check(report["ratio"] == [320, 180] and report["resized"] == [160, 90], "CSS aspect ratio")
            check(report["narrow"][0] == 30 and report["wide"][0] == 90, "Variable font metrics")
            self.page_color((255, 0, 0), x=800)
            self.page_color((0, 255, 255), x=1110)
            print("Passed CSS dimensions, font variations and backdrop compositing", flush=True)

    def scroll(self):
        self.configure(default_asked=True, force_dark_web=False, show_bookmark_bar=True)
        with self.running(self.url("/scroll.html")):
            def report(phase):
                return until(lambda: self.alive() and Site.reports.get("/report/scroll/" + phase),
                             "scroll report " + phase, timeout=18)

            def verify(index, name, position):
                # A blank 64x44 magenta button. Check the actual color at the
                # center returned by layout, then send a native pointer click.
                x, y = round(position[2]) + 32, 114 + round(position[3]) + 22
                self.page_color((210, 17, 188), x, y)
                self.tap(x, y)
                hit = report("click-" + str(index))
                check(hit == {"id": name, "tag": "BUTTON"}, f"Expected {name}, got {hit}")

            result = report("ready")
            print("Scroll clamping", result, flush=True)
            check(result["initial"][0][1] - result["clamped"][0][1] == 85, "Vertical clamp")
            check(result["initial"][1][1] > 0 == result["clamped"][1][1], "Back to top")
            check(result["initial"][2][0] - result["clamped"][2][0] == 70, "Horizontal clamp")
            check(result["clamped"] == result["restored"] == result["final"], "Lost synchronous clamp")
            for i, name in enumerate(("vertical", "zero", "horizontal")):
                verify(i + 1, name, result["final"][i])

            subprocess.run(["xdotool", "mousemove", "--window", self.window, "980", "270",
                            "click", "--repeat", "2", "--delay", "60", "4"], check=True, timeout=6)
            wheel = report("wheel")
            print("Native wheel", wheel, flush=True)
            movement = result["final"][3][1] - wheel["position"][1]
            check(wheel["count"] and movement > 0 and movement == abs(wheel["delta"]), f"Wheel delta lost {wheel}")
            verify(4, "wheel", wheel["position"])
            print("Passed vertical, horizontal, zero and wheel offsets with native hit testing", flush=True)

    def platform(self):
        self.configure(default_asked=True, webrtc_data_channels=False)
        with self.running(self.url("/platform.html")):
            result = until(lambda: self.alive() and Site.reports.get("/report/web"), "web APIs", timeout=40)
            print(json.dumps(result, ensure_ascii=False), flush=True)
            for key in ("storage", "idb", "wasm", "simd", "compression", "urlpattern", "webcrypto", "worker", "offscreen", "audio"):
                check(result.get(key) is True, f"{key} failed {result.get(key)}")
            check(result["platform"]["WebGL 2"], "WebGL 2 readback failed")
            check(result["wgsl"].get("result") == [7, 14, 21, 28], "WebGPU compute failed")
            check(not result["platform"]["WebRTC"], "Unexpected access to ICE candidates")
        self.configure(webrtc_data_channels=True)
        with self.running(self.url("/webrtc.html")):
            report = until(lambda: self.alive() and Site.reports.get("/report/rtc"), "WebRTC loopback", timeout=50)
            check(report["status"] == "PASS", f"WebRTC failure {report}")
            print("Passed opt-in WebRTC data channel loopback", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--settle", type=float, default=1.2)
    parser.add_argument("--only", choices=["platform", "documents", "tools", "theme", "layout", "scroll"])
    parser.set_defaults(software=False)
    args = parser.parse_args()
    args.binary = args.binary.resolve(strict=True)
    harness["isolated_display"](parser)
    with ThreadingHTTPServer(("127.0.0.1", 0), Site) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            for test in (["platform", "documents", "tools", "theme", "layout", "scroll"] if not args.only else [args.only]):
                with tempfile.TemporaryDirectory(prefix="rub-desktop-") as directory:
                    browser = Desktop(args, Path(directory), lambda path: f"http://127.0.0.1:{server.server_port}{path}")
                    getattr(browser, test)()
        finally:
            server.shutdown()


if __name__ == "__main__":
    main()
