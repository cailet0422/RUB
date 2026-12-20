"""Exercise real Windows update controls on a disposable Actions runner."""
import ctypes
from contextlib import contextmanager, nullcontext
import hashlib
import json
import os
from pathlib import Path
import shutil
import sys
import subprocess
import tempfile
import time

from PIL import ImageGrab
import psutil
import win32api
import win32con
import win32gui
import win32process

STABLE = "dd44a87e74eb85aa0272a65c3799a8213c3b32a1f6a10fa10eb2731b8273bb4a"
BETA = "bc064b657b5b6ba8687bb301b20801c242e3bf7269e5af862a60385ecadb2b5d"
BETA_ZIP = "f670c24a88d631952af154f17c3d89504f3a832be418d8ccc6b4e41b147756a1"
LIVE = False
screens = Path("screens").resolve()
screens.mkdir(exist_ok=True)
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


def seed_profile(path):
    url = "https://example.org/rub-profile"
    item = dict(type="url", id=13, title="자료 · λ", url=url)
    group = dict(type="folder", id=12, title="채널 전환", children=[item])
    data = dict(next_id=15, bar=dict(type="folder", id=1, title="Bookmarks", children=[group]),
                other=dict(type="folder", id=2, title="Other", children=[]))
    (path / "bookmarks.json").write_text(json.dumps(data))
    visits = dict(entries=[dict(url=url, title="자료 · λ", visits=7, last=int(time.time()*1000))])
    (path / "history.json").write_text(json.dumps(visits))
    downloads = dict(next_id=8, items=[], labels=[dict(name="문서", color="#009988")])
    (path / "downloads.json").write_text(json.dumps(downloads))
    settings = path / "settings.json"
    values = json.loads(settings.read_text(encoding="utf8"))
    values.update(tab_sleep_minutes=11, tab_discard_minutes=53, mouse_gestures=False,
                  translate_target="fr", tab_keep_awake_sites=["example.org"])
    settings.write_text(json.dumps(values))

def verify_profile(path):
    read = lambda name: json.loads((path / (name + ".json")).read_text(encoding="utf8"))
    settings = read("settings")
    assert settings["tab_sleep_minutes"] == 11 and settings["tab_discard_minutes"] == 53
    assert not settings["mouse_gestures"] and settings["translate_target"] == "fr"
    assert settings["tab_keep_awake_sites"] == ["example.org"]
    item = read("bookmarks")["bar"]["children"][0]["children"][0]
    assert item["title"] == "자료 · λ" and item["url"] == "https://example.org/rub-profile"
    assert any(row["url"] == item["url"] and row["visits"] == 7 for row in read("history")["entries"])
    assert any(label["name"] == "문서" for label in read("downloads")["labels"])
    print("Verified browser preferences, Unicode bookmarks, visit count and download label")


def installer_check(home):
    """Only run on a fresh disposable Windows runner with the pinned setup."""
    import winreg
    from zipfile import ZipFile

    assert os.environ["RUNNER_OS"] == "Windows"
    version = "0.5.0-beta.2"
    setup = Path(f"beta/RUB-Setup-v{version}-windows-x64.exe").resolve(strict=True)
    portable = Path(f"beta/RUB-v{version}-portable-windows-x64.zip").resolve(strict=True)
    assert digest(setup) == BETA and digest(portable) == BETA_ZIP
    key = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\RUB"
    shortcuts = [Path(os.environ["APPDATA"]) / "Microsoft/Windows/Start Menu/Programs/RUB.lnk",
                 Path(os.environ["USERPROFILE"]) / "Desktop/RUB.lnk"]
    target = Path(os.environ["LOCALAPPDATA"]) / "Programs/RUB"
    exe = target / "rub.exe"

    def registered():
        try:
            with winreg.OpenKey(winreg.HKEY_CURRENT_USER, key) as hive:
                return {k: winreg.QueryValueEx(hive, k)[0] for k in
                        ("DisplayVersion", "InstallLocation", "QuietUninstallString")}
        except FileNotFoundError:
            return None

    assert not registered() and not target.exists() and not any(p.exists() for p in shortcuts)
    local = home / "local"
    local.mkdir()
    profile = home / "test-profile"
    profile.mkdir()
    settings = profile / "settings.json"
    marker = '{"language":"en","update_channel":"beta","auto_update":false}'
    settings.write_text(marker)
    env = dict(os.environ, RUB_DATA_DIR=str(profile), LOCALAPPDATA=str(local))
    for name in ["GITHUB_TOKEN", "GH_TOKEN", "RUB_UPDATE_TEST", "RUB_UI_DIR", "RUB_FAKE_VERSION"]:
        env.pop(name, None)
    # dirs::data_local_dir uses the Windows Known Folder. The child engine
    # unpacks into the separate LOCALAPPDATA in this test's temp directory.
    def verify(path):
        assert digest(path) == BETA
        probe = subprocess.run([str(path), "--rub-update-probe", version], cwd=path.parent, env=env, timeout=90)
        assert probe.returncode == 73, ("version probe", probe.returncode)

    with ZipFile(portable) as archive:
        sources = {p.replace("\\", "/"): p for p in archive.namelist()}
        assert "RUB/RUB-portable.txt" in sources
        source = archive.read(sources["RUB/SOURCE.txt"]).decode().strip()
        assert source == "https://github.com/cailet0422/RUB/tree/" + os.environ["BETA_SHA"]
        folder = home / "테스트 RUB portable"
        folder.mkdir()
        for name in ("rub.exe", "RUB-portable.txt"):
            with archive.open(sources["RUB/" + name]) as stream, (folder / name).open("xb") as output:
                shutil.copyfileobj(stream, output)
        verify(folder / "rub.exe")
    assert not registered() and not target.exists()
    print("Verified portable marker, source revision, Unicode path and engine start")

    setup_process = subprocess.Popen([str(setup)], env=env, cwd=home)
    def dialog(fragment):
        dialogs = []
        def visit(hwnd, _):
            if not win32gui.IsWindowVisible(hwnd) or win32gui.GetClassName(hwnd) != "#32770":
                return True
            pid = win32process.GetWindowThreadProcessId(hwnd)[1]
            try:
                process = psutil.Process(pid)
                if process.ppid() != setup_process.pid or process.name().lower() != "rub-engine.exe":
                    return True
            except psutil.Error:
                return True
            static = win32gui.FindWindowEx(hwnd, 0, "Static", None)
            while static:
                buffer = ctypes.create_unicode_buffer(4096)
                ctypes.windll.user32.SendMessageW(ctypes.c_void_p(static), win32con.WM_GETTEXT,
                                                len(buffer), buffer)
                if fragment in buffer.value:
                    dialogs.append((hwnd, buffer.value))
                static = win32gui.FindWindowEx(hwnd, static, "Static", None)
            return True
        try:
            win32gui.EnumWindows(visit, None)
        except win32gui.error as error:
            # A previous prompt can close while its child text is being read.
            if error.winerror != 1400:
                raise
            return None
        return dialogs[0] if dialogs else None

    for prompt, answer in [("Install RUB in this folder", win32con.IDYES),
                           ("Add a desktop shortcut", win32con.IDNO),
                           ("RUB is installed", win32con.IDNO)]:
        hwnd, explanation = until(prompt, lambda: dialog(prompt))
        if answer == win32con.IDYES:
            assert str(target).lower() in explanation.lower(), explanation
        button = win32gui.GetDlgItem(hwnd, answer)
        assert button and win32gui.IsWindowEnabled(button)
        win32gui.PostMessage(button, win32con.BM_CLICK, 0, 0)
        print("Verified native prompt", prompt)
    assert setup_process.wait(35) == 0
    verify(exe)
    record = registered()
    assert record["DisplayVersion"] == version and Path(record["InstallLocation"]) == target
    assert record["QuietUninstallString"] == f'"{exe}" --uninstall --quiet'
    assert shortcuts[0].is_file() and not shortcuts[1].exists()
    assert not (target / "RUB-portable.txt").exists()
    print("Verified per-user installation, version, shortcuts and bundled executable")
    subprocess.run([str(exe), "--uninstall", "--quiet"], env=env, cwd=home, timeout=60, check=True)
    until("program file removal", lambda: not exe.exists(), 25)
    assert not registered() and not any(p.exists() for p in shortcuts)
    assert settings.read_text() == marker
    print("Verified uninstall kept the test profile and removed registration, shortcut and executable")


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


def run(home):
    from zipfile import ZipFile
    auto = sys.argv[1] if sys.argv[1:] in (["stable"], ["beta"]) else None
    if auto:
        before_version, old, archive_hash = {
            "stable": ("0.4.7", "69ebe6cf4b068c6f903f8c50cd50c4b919f66bd4957e0e3318da1c0e3b42f6fa", "b592edaa675f2d11db03a33e29140680ba0e6b8729a94ca919032230fecadcec"),
            "beta": ("0.5.0-beta.1", "e8001962ca57816a906caed7c426028136da35cef8fb421f5edb2504c99f2372", "3ba92bc67247bab33bef6e89a6732f619c85b81c448a40e495fd5e7c8f6666b9"),
        }[auto]
        filename = f"RUB-v{before_version}-portable-windows-x64.zip"
        stable = Path(filename).resolve(strict=True)
        assert digest(stable) == archive_hash
    else:
        stable = Path("stable.zip").resolve(strict=True)
        beta = Path("beta/rub-beta.exe").resolve(strict=True)
        assert digest(stable) == "ccfe50904cb1b6c83baf0fd4a250f5ab2fac95dd1cab9dcb632a0d50ee15a8ce"
        assert digest(beta) == BETA
    exe = home / "rub.exe"
    with ZipFile(stable) as archive:
        sources = {p.replace("\\", "/"): p for p in archive.namelist()}
        for name in ("rub.exe", "RUB-portable.txt"):
            with archive.open(sources["RUB/" + name]) as stream, (home / name).open("xb") as output:
                shutil.copyfileobj(stream, output)
    assert digest(exe) == (old if auto else STABLE)
    print("Running the stock portable release without update test overrides")
    profile, local = home / "Data", home / "local"
    profile.mkdir()
    local.mkdir()
    settings = profile / "settings.json"
    settings.write_text(json.dumps(dict(language="ko" if auto else "en", theme="light", auto_update=True,
        hw_accel=False, default_asked=True, ad_blocking=False, search_suggest=False, proxy_mode="direct")))
    seed_profile(profile)
    if auto == "beta":
        prefs = json.loads(settings.read_text(encoding="utf8"))
        prefs.update(update_channel="beta")
        settings.write_text(json.dumps(prefs), encoding="utf8")
    env = dict(os.environ, LOCALAPPDATA=str(local), RUB_LOG="1")
    for key in ["RUB_UPDATE_TEST", "RUB_DATA_DIR", "RUB_FAKE_VERSION", "GITHUB_TOKEN", "GH_TOKEN", "RUB_UI_DIR"]:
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
        # Read the composited client area. PrintWindow can keep returning a
        # cached WebView2 frame after the settings page changes.
        x, y = win32gui.ClientToScreen(hwnd, (0, 0))
        w, h = win32gui.GetClientRect(hwnd)[2:]
        assert 0 <= x and 0 <= y and x + w <= win32api.GetSystemMetrics(0) and y + h <= win32api.GetSystemMetrics(1)
        image = ImageGrab.grab(bbox=(x, y, x+w, y+h), include_layered_windows=True).convert("RGB")
        image.save(screens / (label + ".png"))
        return image

    def settings_frame(hwnd, label):
        def painted():
            image = capture(hwnd, label)
            region = image.crop((0, 138, image.width, image.height))
            return sum(region.convert("L").histogram()[:140]) >= 2500
        until("visible settings page", painted, 25)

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
        verify_profile(profile)
        capture(successor, label + "-restarted")
        print("Verified restart and update to", target, expected)
        return successor, next_app

    def close(hwnd, app):
        win32gui.PostMessage(hwnd, win32con.WM_CLOSE, 0, 0)
        assert app.wait(40) in (0, None)

    def session():
        verify_profile(profile)
        saved = json.loads((profile / "session.json").read_text(encoding="utf8"))["windows"]
        assert len(saved) == 1 and saved[0]["active"] == 1
        tabs = saved[0]["tabs"]
        assert len(tabs) == 2 and tabs[0]["url"].endswith("/bookmarks") and tabs[1]["url"].endswith("/settings#system")
        print("Verified restored tabs", [t["url"] for t in tabs])

    subprocess.Popen([str(exe), "rub://bookmarks", "rub://settings#system"], env=env, cwd=home)
    if auto:
        expected, version = (BETA, "0.5.0-beta.2") if auto == "beta" else (STABLE, "0.4.8")
        hwnd, app = opened(auto)
        settings_frame(hwnd, auto + "-before")
        assert digest(exe) == old
        previous_id = exe.stat().st_ino

        def staged():
            for path in home.glob(".rub-update-*/rub.exe"):
                if digest(path) == expected:
                    return path.stat().st_ino

        incoming = until("verified same-channel automatic download", staged, 200)
        assert incoming != previous_id
        time.sleep(16)
        assert exe.stat().st_ino == previous_id and digest(exe) == old
        settings_frame(hwnd, auto + "-ready")
        print("Verified background download for", version, expected)
        close(hwnd, app)
        until("replacement on clean exit", lambda: exe.stat().st_ino == incoming, 45)
        assert digest(exe) == expected
        assert selected() == auto
        session()
        probe = subprocess.run([str(exe), "--rub-update-probe", version], cwd=home, env=env, timeout=90)
        assert probe.returncode == 73, ("version probe", probe.returncode)
        subprocess.Popen([str(exe), "--restore"], env=env, cwd=home)
        hwnd, app = opened(auto)
        settings_frame(hwnd, auto + "-after")
        close(hwnd, app)
        assert digest(exe) == expected and selected() == auto
        assert json.loads(settings.read_text(encoding="utf8"))["language"] == "ko"
        session()
        print("Verified public automatic update, retained profile, exit, probe and real restart",
              before_version, "to", version, expected)
        return

    hwnd, app = opened("stable")
    choose(hwnd, "beta")
    if LIVE:
        hwnd, app = switch(hwnd, app, "beta")
    else:
        # The new beta is still private. Verify the handoff and use the pinned test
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
        check = installer_check if sys.argv[1:] == ["installer"] else run
        with fit_hosted_desktop() if check is run else nullcontext():
            check(Path(root).resolve(strict=True))
