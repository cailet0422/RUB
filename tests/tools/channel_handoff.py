#!/usr/bin/env python3
"""Exercise Stable → Beta → Stable with one temporary profile and a fresh Xvfb.

Run with the path to a Linux stable RUB executable and the Servo beta executable.
Only the channel selector is clicked. A channel change can check GitHub for
release metadata. No release is downloaded or installed. Each handoff launches
the supplied executable with --restore. Optional screenshots require ImageMagick.
"""
import argparse
import http.server
import json
import os
from pathlib import Path
import runpy
import shutil
import subprocess
import tempfile
import threading
import time


harness = runpy.run_path(str(Path(__file__).with_name("memory.py")))
Site = harness["Site"]
wait_until = harness["wait_until"]


def check(args, profile, server):
    def page(number):
        return f"http://127.0.0.1:{server.server_port}/page/{number}"

    def instance(binary):
        browser = harness["Browser"](argparse.Namespace(binary=binary, software=False), profile, page)
        browser.env.pop("RUB_UPDATE_TEST", None)
        browser.env.pop("RUB_FAKE_VERSION", None)
        browser.env.update(RUB_LOG="1", GSETTINGS_BACKEND="memory")
        return browser

    stable = instance(args.stable)
    stable.env.update(WEBKIT_DISABLE_DMABUF_RENDERER="1")
    if args.stable_lib_dir:
        old = stable.env.get("LD_LIBRARY_PATH")
        lib_dir = str(args.stable_lib_dir.resolve(strict=True))
        stable.env["LD_LIBRARY_PATH"] = lib_dir + (os.pathsep + old if old else "")
    if args.stable_webkit_dir:
        stable.env["WEBKIT_EXEC_PATH"] = str(args.stable_webkit_dir.resolve(strict=True))
    beta = instance(args.beta)
    settings = profile / "settings.json"
    session = profile / "session.json"
    # Start with a pre-channel profile. Automatic updates must never opt this
    # user into a beta release. RUB_DATA_DIR prevents executable replacement.
    stable.settings.update(language="ko", theme="light", default_asked=True, auto_update=True)
    settings.write_text(json.dumps(stable.settings))

    def selected():
        saved = json.loads(settings.read_text())
        if saved.get("auto_update") is not True:
            raise RuntimeError("Handoff unexpectedly disabled automatic updates")
        return saved.get("update_channel")

    def capture(name):
        if args.artifacts:
            subprocess.run(["import", "-window", "root", str(args.artifacts / (name + ".png"))],
                           check=True, timeout=10)

    def choose(browser, channel):
        # The Korean defaults on the isolated 1400x900 display put the two
        # channel buttons at the top right of the Updates section.
        x = "1116" if channel == "beta" else "1056"
        subprocess.run(["xdotool", "mousemove", x, "303", "click", "1"], check=True, timeout=5)
        wait_until(lambda: browser.alive() and selected() == channel, "channel selection " + channel, timeout=10)
        time.sleep(args.settle)

    def launch(name, browser, current, target, *argv):
        before = Site.ready[1]
        with browser.running(*argv):
            time.sleep(3 * args.settle)
            if selected() != current and not (name == "1-stable" and selected() is None):
                raise RuntimeError(f"Expected {current} on launch, got {selected()}")
            for index, section in enumerate(("web", "bookmarks", "settings"), 1):
                browser.key(f"ctrl+{index}")
                if index == 1:
                    wait_until(lambda: browser.alive() and Site.ready[1] > before, "loopback page")
                time.sleep(args.settle)
                capture(f"{name}-{section}")
            if target != current:
                choose(browser, target)
                capture(f"{name}-switched")

        if selected() != target:
            raise RuntimeError(f"Expected saved channel {target}, got {selected()}")
        if Site.ready[1] - before != 1:
            raise RuntimeError(f"{name} loaded the loopback page {Site.ready[1] - before} times")
        windows = json.loads(session.read_text())["windows"]
        if len(windows) != 1 or windows[0]["active"] != 2:
            raise RuntimeError(f"Unexpected active tab or window count: {windows}")
        origin = "rub://app" if browser is stable else "https://rub.invalid"
        expected = [(page(1), "RUB memory test 1"), (origin + "/bookmarks", "북마크"),
                    (origin + "/settings#system", "설정")]
        actual = [(tab["url"], tab["title"]) for tab in windows[0]["tabs"]]
        if actual != expected:
            raise RuntimeError(f"{name} restored {actual}, expected {expected}")
        if args.artifacts:
            shutil.copyfile(session, args.artifacts / f"{name}-session.json")
        print(f"Passed {name} with all three tabs and {target} selected", flush=True)

    launch("1-stable", stable, "stable", "beta", page(1), "rub://bookmarks", "rub://settings#system")
    launch("2-beta", beta, "beta", "stable", "--restore")
    launch("3-stable", stable, "stable", "stable", "--restore")
    saved = session.read_bytes()
    for name, browser in [("stable", stable), ("beta", beta)]:
        with browser.running("--incognito", "rub://settings#system"):
            time.sleep(3 * args.settle)
            capture(name + "-private")
        if selected() != "stable" or session.read_bytes() != saved:
            raise RuntimeError(f"{name} private browsing changed the normal profile")
    print("Passed private-window isolation on both builds")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("stable", type=Path, help="Linux stable RUB executable")
    parser.add_argument("beta", type=Path, help="Linux Servo beta RUB executable")
    parser.add_argument("--settle", type=float, default=2.5, help="seconds per UI operation")
    parser.add_argument("--artifacts", type=Path, help="new directory for screenshots and session JSON files")
    parser.add_argument("--stable-lib-dir", type=Path, help="optional stable-only library search directory")
    parser.add_argument("--stable-webkit-dir", type=Path, help="optional WebKitGTK helper executable directory")
    args = parser.parse_args()
    args.stable = args.stable.resolve(strict=True)
    args.beta = args.beta.resolve(strict=True)
    if args.stable.samefile(args.beta):
        parser.error("Provide two distinct executables")
    if args.settle <= 0:
        parser.error("--settle must be positive")
    if args.artifacts and not shutil.which("import"):
        parser.error("--artifacts needs ImageMagick's import command")
    harness["isolated_display"](parser)
    if args.artifacts:
        args.artifacts.mkdir(parents=True)
    with tempfile.TemporaryDirectory(prefix="rub-channel-") as directory, \
            http.server.ThreadingHTTPServer(("127.0.0.1", 0), Site) as server:
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            check(args, Path(directory), server)
        finally:
            server.shutdown()
            thread.join()


if __name__ == "__main__":
    main()
