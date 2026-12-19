"""Native input and capture for RUB's existing tests on a disposable Windows runner."""
from contextlib import contextmanager
import ctypes
import json
import os
from pathlib import Path
import sys
import tempfile
import time
from urllib.parse import urlsplit

import psutil
from PIL import ImageGrab
import win32api
import win32con
import win32gui
import win32process

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import windows_memory as jobs
from memory import wait_until

active = None


@contextmanager
def fit_hosted_desktop():
    if os.name != "nt" or os.environ.get("GITHUB_ACTIONS") != "true" or os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted":
        raise RuntimeError("Desktop configuration requires a disposable hosted test runner")
    ctypes.windll.user32.SetProcessDPIAware()

    def size():
        return tuple(win32api.GetSystemMetrics(k) for k in (0, 1))

    # Window capture returns white pixels for the part of a GPU-backed window
    # falling outside the 1024x768 desktop. Leave the RUB window and all
    # fixture and reference coordinates unchanged. Do not persist the mode.
    initial = size()
    print("Test desktop before capture", initial, flush=True)
    if initial[0] >= 1344 and initial[1] >= 900:
        yield
        return
    modes = []
    for i in range(512):
        try:
            m = win32api.EnumDisplaySettings(None, i)
        except win32api.error:
            break
        if m.BitsPerPel == 32 and m.PelsWidth >= 1344 and m.PelsHeight >= 900:
            modes.append(m)
    for mode in sorted(modes, key=lambda m: m.PelsWidth * m.PelsHeight):
        if win32api.ChangeDisplaySettings(mode, win32con.CDS_FULLSCREEN) == win32con.DISP_CHANGE_SUCCESSFUL:
            break
    else:
        raise RuntimeError("No display mode fits the complete test window")
    try:
        print("Unclipped test desktop", size(), flush=True)
        if size()[0] < 1344 or size()[1] < 900:
            raise RuntimeError("Display was not resized")
        yield
    finally:
        if win32api.ChangeDisplaySettings(None, 0) != win32con.DISP_CHANGE_SUCCESSFUL:
            raise RuntimeError("Unable to restore the default test desktop")
        print("Test desktop restored", size(), flush=True)


def isolated_display(parser):
    if os.name != "nt" or os.environ.get("GITHUB_ACTIONS") != "true" or os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted":
        parser.error("Only the hosted Windows test desktop may receive inputs")
    ctypes.windll.user32.SetProcessDPIAware()


def capture_window():
    browser = wait_until(lambda: active, "test window", 10)
    return ImageGrab.grab(window=browser.handle()).convert("RGB")


class Browser:
    def __init__(self, job, env, engine="rub-engine.exe"):
        self.engine = engine
        self.job = job
        self.env = env

    def first_window(self):
        pids = set(jobs.members(self.job))
        windows = []
        def visit(hwnd, _):
            if win32gui.IsWindowVisible(hwnd):
                pid = win32process.GetWindowThreadProcessId(hwnd)[1]
                if pid in pids:
                    w, h = win32gui.GetClientRect(hwnd)[2:]
                    if w > 600 and h > 400:
                        try:
                            if psutil.Process(pid).name().lower() == self.engine:
                                windows.append((w*h, hwnd, pid))
                        except psutil.NoSuchProcess:
                            pass
            return True
        win32gui.EnumWindows(visit, None)
        return max(windows)[1:] if windows else None

    def handle(self):
        if (not win32gui.IsWindow(self.window)
                or win32process.GetWindowThreadProcessId(self.window)[1] != self.pid
                or self.pid not in jobs.members(self.job)):
            raise RuntimeError("Test window closed")
        return self.window

    def alive(self):
        return bool(self.handle())

    def resize(self, width, height):
        win32gui.SetWindowPos(self.handle(), win32con.HWND_TOP, 0, 0, int(width), int(height), win32con.SWP_SHOWWINDOW)

    def click(self, x, y, *, wheel=False):
        hwnd = self.handle()
        origin = win32gui.GetWindowRect(hwnd)
        xy = origin[0] + x, origin[1] + y
        if win32gui.WindowFromPoint(xy) != hwnd:
            raise RuntimeError("Expected the test window under pointer")
        win32api.SetCursorPos(xy)
        time.sleep(.15)
        lp = win32api.MAKELONG(*win32gui.ScreenToClient(hwnd, xy))
        for msg, w in [(win32con.WM_MOUSEMOVE, 0), (win32con.WM_LBUTTONDOWN, 1), (win32con.WM_LBUTTONUP, 0)]:
            if win32gui.WindowFromPoint(xy) != self.handle():
                raise RuntimeError("Test window no longer at requested coordinates")
            win32gui.PostMessage(hwnd, msg, w, lp)
            time.sleep(.08)
        if wheel:
            win32gui.PostMessage(self.handle(), win32con.WM_MOUSEWHEEL, win32api.MAKELONG(0, 0x10000-120),
                                 win32api.MAKELONG(*xy))

    def key(self, name):
        codes = {"space": 0x20, "ctrl+equal": 0xbb, "ctrl+0": 0x30,
                 "ctrl+1": 0x31, "x": 0x58}
        hwnd = self.handle()
        if win32gui.GetForegroundWindow() != hwnd:
            win32gui.SetForegroundWindow(hwnd)
            wait_until(lambda: win32gui.GetForegroundWindow() == self.handle(), "test window foreground", 5)
        ctrl = name.startswith("ctrl+")
        def press(code, up):
            if not up and win32gui.GetForegroundWindow() != self.handle():
                raise RuntimeError("Refusing focus change during key press")
            win32api.keybd_event(code, win32api.MapVirtualKey(code, 0),
                                 win32con.KEYEVENTF_KEYUP if up else 0, 0)
        try:
            if ctrl:
                press(win32con.VK_CONTROL, False)
            press(codes[name], False)
            time.sleep(.065)
        finally:
            press(codes[name], True)
            if ctrl:
                press(win32con.VK_CONTROL, True)


@contextmanager
def launch(binary, url, *, chromium=False):
    global active
    parsed = urlsplit(url)
    if (parsed.scheme != "http" or parsed.hostname != "127.0.0.1" or not parsed.port
            or parsed.username or parsed.password or active is not None):
        raise ValueError("Expected one test on loopback")
    if os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted":
        raise RuntimeError("Run on a disposable hosted runner")
    with tempfile.TemporaryDirectory(dir=os.environ["RUNNER_TEMP"], ignore_cleanup_errors=True) as root:
        profile = Path(root) / "Data"
        profile.mkdir()
        (profile / "settings.json").write_text(json.dumps(jobs.SETTINGS), encoding="utf-8")
        env = dict(os.environ, RUB_DATA_DIR=str(profile), LOCALAPPDATA=str(Path(os.environ["RUNNER_TEMP"]) / "rub-check-runtime"),
                   RUB_MUTE_AUDIO="1", GST_AUDIO_SINK="fakesink")
        Path(env["LOCALAPPDATA"]).mkdir(exist_ok=True)
        for key in ("RUB_UI_DIR","RUB_FAKE_VERSION","RUB_UPDATE_TEST","GH_TOKEN","GITHUB_TOKEN"):
            env.pop(key,None)
        binary = Path(binary).resolve(strict=True)
        engine = "rub-engine.exe"
        options = [url]
        if chromium:
            from harness import chromium_options
            engine = binary.name.lower()
            if engine not in ("chrome.exe", "chromium.exe"):
                raise ValueError("Expected a Chromium test binary")
            options = chromium_options(profile, url)
        with jobs.session(engine) as job:
            browser = Browser(job, env, engine)
            jobs.launch(job, binary, options, env, root)
            browser.window, browser.pid = wait_until(browser.first_window, engine, 70)
            active = browser
            try:
                yield browser
            finally:
                active = None
