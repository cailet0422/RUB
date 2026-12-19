"""Exercise real Windows update controls on a disposable Actions runner."""
import ctypes
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time

from PIL import ImageGrab
import psutil
import win32api
import win32con
import win32gui
import win32process

STABLE = "69ebe6cf4b068c6f903f8c50cd50c4b919f66bd4957e0e3318da1c0e3b42f6fa"
BETA = "a0746d5565167cfced238021b41cd2d5ec98af12583544348d5789e27c81c888"
LIVE = False
screens = Path("screens").resolve()
screens.mkdir()
ctypes.windll.user32.SetProcessDPIAware()


def digest(path):
    with open(path, "rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def until(label, condition, timeout=60):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        try:
            if result := condition():
                return result
        except (OSError, json.JSONDecodeError, psutil.NoSuchProcess):
            pass
        time.sleep(0.35)
    raise RuntimeError("Timed out waiting for " + label)


def run(home):
    stable = Path("stable.exe").resolve(strict=True)
    beta = Path("beta/rub-beta.exe").resolve(strict=True)
    assert digest(stable) == STABLE and digest(beta) == BETA
    exe = home / "rub.exe"
    shutil.copyfile(stable, exe)
    profile, local = home / "profile", home / "local"
    profile.mkdir()
    local.mkdir()
    settings = profile / "settings.json"
    settings.write_text(json.dumps(dict(language="en", theme="light", auto_update=True,
        hw_accel=False, default_asked=True, ad_blocking=False, search_suggest=False, proxy_mode="direct")))
    env = dict(os.environ, LOCALAPPDATA=str(local), RUB_DATA_DIR=str(profile), RUB_LOG="1", RUB_UPDATE_TEST="1")
    for key in ["RUB_FAKE_VERSION", "GITHUB_TOKEN", "GH_TOKEN", "RUB_UI_DIR"]:
        env.pop(key, None)

    def selected():
        data = json.loads(settings.read_text(encoding="utf8"))
        assert data["auto_update"]
        return data.get("update_channel", "stable")

    def window(channel):
        candidates = []
        def visit(hwnd, _):
            if not win32gui.IsWindowVisible(hwnd):
                return True
            w, h = win32gui.GetClientRect(hwnd)[2:]
            if w < 650 or h < 450:
                return True
            pid = win32process.GetWindowThreadProcessId(hwnd)[1]
            try:
                proc = psutil.Process(pid)
                path = Path(proc.exe()).resolve()
            except (OSError, psutil.Error):
                return True
            if channel == "stable" and path == exe or (channel == "beta" and
                    path.name == "rub-engine.exe" and path.parent.parent == local / "RUB-runtime"):
                candidates.append((w * h, hwnd, proc))
            return True
        win32gui.EnumWindows(visit, None)
        return max(candidates)[1:] if candidates else None

    def opened(channel):
        hwnd, app = until(channel + " started", lambda: window(channel), 120)
        win32gui.SetWindowPos(hwnd, win32con.HWND_TOP, 0, 0, 1280, 820, win32con.SWP_SHOWWINDOW)
        time.sleep(4)
        assert selected() == channel
        print("Started", channel, app.name(), win32gui.GetClientRect(hwnd))
        return hwnd, app

    def capture(hwnd, label):
        assert win32gui.IsWindow(hwnd)
        image = ImageGrab.grab(window=hwnd).convert("RGB")
        image.save(screens / (label + ".png"))
        return image

    def click(hwnd, x, y):
        # Only the temporary RUB window and its own WebView2 descendants.
        location = win32gui.ClientToScreen(hwnd, (x, y))
        target = win32gui.WindowFromPoint(location)
        if target != hwnd and not win32gui.IsChild(hwnd, target):
            raise RuntimeError("Unexpected window over RUB")
        print("Click", x, y, win32gui.GetClassName(target))
        if location[0] < win32api.GetSystemMetrics(0) and location[1] < win32api.GetSystemMetrics(1):
            # Winit reacquires the actual cursor coordinates on button capture.
            win32api.SetCursorPos(location)
            time.sleep(.25)
            if win32api.GetCursorPos() != location or win32gui.WindowFromPoint(location) != target:
                raise RuntimeError("RUB no longer at expected position")
            capture(hwnd, "hover-" + str(x))
        cx, cy = win32gui.ScreenToClient(target, location)
        lp = win32api.MAKELONG(cx, cy)
        for m, w in [(win32con.WM_MOUSEMOVE, 0), (win32con.WM_LBUTTONDOWN, 1), (win32con.WM_LBUTTONUP, 0)]:
            win32gui.PostMessage(target, m, w, lp)
            time.sleep(.10)


    def primary(image):
        # Restrict to the update-version row, left of Check, above the
        # default browser setting. Ignore small decorations and switches.
        mask = image.crop((685, 285, 970, 415))
        pixels = mask.load()
        dense = []
        for y in range(mask.height):
            xs = []
            for x in range(mask.width):
                r, g, b = pixels[x, y]
                if g > r + 65 and b > r + 45 and g > 110:
                    xs.append(x)
            if len(xs) >= 40:
                dense.append((xs[0], xs[-1], y))
        if 12 <= len(dense) <= 38:
            return (685 + (min(p[0] for p in dense) + max(p[1] for p in dense)) // 2,
                    285 + (dense[0][2] + dense[-1][2]) // 2)

    def choose(hwnd, target):
        label = "select-" + target
        image = capture(hwnd, label)
        print(label, image.size, image.getpixel((490, 305)))
        click(hwnd, 1057 if target == "beta" else 993, 247 if target == "beta" else 279)
        time.sleep(3)
        capture(hwnd, label + "-selected")
        until("user channel " + target, lambda: selected() == target, 6)
        print("Confirmed user choice on disk", target)
        assert not list(home.glob(".rub-update-*")), "Unexpected silent channel switch"

    def switch(hwnd, app, target):
        label = "switch-" + target
        expected = STABLE if target == "stable" else BETA
        assert digest(exe) != expected
        before = exe.stat().st_ino
        xy = until("visible download control", lambda: primary(capture(hwnd, label + "-download")))
        time.sleep(15)  # allow the 14 s notification to close before clicking
        xy = until("settled download control", lambda: primary(capture(hwnd, label + "-settled")))
        click(hwnd, *xy)
        time.sleep(3)
        capture(hwnd, label + "-postclick")

        def staged():
            for p in home.glob(".rub-update-*/rub.exe"):
                if digest(p) == expected:
                    return p.stat().st_ino
        try:
            file_id = until("verified incoming " + target, staged, 150 if LIVE else 25)
        except RuntimeError:
            print("Update files", [(p.name, p.stat().st_size) for p in home.glob(".rub-update-*/*")])
            capture(hwnd, label + "-timeout")
            raise
        assert file_id and file_id != before
        time.sleep(17)
        assert exe.stat().st_ino == before, "Program replaced before restart click"
        print("Verified staged download, current file still in place")
        xy = until("visible restart control", lambda: primary(capture(hwnd, label + "-restart")))
        click(hwnd, *xy)
        assert app.wait(70) in (0, None)
        successor, next_app = opened(target)
        assert exe.stat().st_ino == file_id and digest(exe) == expected
        capture(successor, label + "-restarted")
        print("Verified restart and update to", target, expected)
        return successor, next_app

    def close(hwnd, app):
        win32gui.PostMessage(hwnd, win32con.WM_CLOSE, 0, 0)
        assert app.wait(40) in (0, None)

    def session():
        saved = json.loads((profile / "session.json").read_text(encoding="utf8"))["windows"]
        assert len(saved) == 1 and saved[0]["active"] == 1
        tabs = saved[0]["tabs"]
        assert len(tabs) == 2 and tabs[0]["url"].endswith("/bookmarks") and tabs[1]["url"].endswith("/settings#system")
        print("Verified restored tabs", [t["url"] for t in tabs])

    subprocess.Popen([str(exe), "rub://bookmarks", "rub://settings#system"], env=env, cwd=home)
    hwnd, app = opened("stable")
    choose(hwnd, "beta")
    if LIVE:
        hwnd, app = switch(hwnd, app, "beta")
    else:
        # No beta published yet. Verify the handoff and use the pinned test
        # binary for a live return to the published stable release.
        close(hwnd, app)
        assert digest(exe) == STABLE and selected() == "beta"
        session()
        shutil.copyfile(beta, exe)
        subprocess.Popen([str(exe), "--restore"], env=env, cwd=home)
        hwnd, app = opened("beta")
    choose(hwnd, "stable")
    hwnd, app = switch(hwnd, app, "stable")
    close(hwnd, app)
    session()
    assert selected() == "stable" and digest(exe) == STABLE
    print("Passed channel selector and stable recovery")


if __name__ == "__main__":
    assert os.environ.get("GITHUB_ACTIONS") == "true" and os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
    with tempfile.TemporaryDirectory(dir=os.environ["RUNNER_TEMP"], ignore_cleanup_errors=True) as root:
        run(Path(root).resolve(strict=True))
