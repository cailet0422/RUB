"""Run the same loopback-only fixtures in a fresh RUB or Chromium window."""
import contextlib
import errno
import os
from pathlib import Path
import runpy
import subprocess
import tempfile
import time
from types import SimpleNamespace
from urllib.parse import urlsplit


_memory = runpy.run_path(str(Path(__file__).resolve().parents[1] / "tools" / "memory.py"))
Browser = _memory["Browser"]
wait_until = _memory["wait_until"]

if os.name == "nt":
    import windows_desktop


def isolated_display(parser):
    if os.name == "nt":
        windows_desktop.isolated_display(parser)
    else:
        _memory["isolated_display"](parser)


def check_capture(parser):
    try:
        from PIL import features
    except ImportError:
        parser.error("Pillow is required")
    if os.name != "nt" and not features.check_feature("xcb"):
        parser.error("Pillow with XCB support is required")


def capture_window():
    if os.name == "nt":
        return windows_desktop.capture_window()
    from PIL import ImageGrab
    return ImageGrab.grab(xdisplay=os.environ["DISPLAY"])


def resize_window(browser, width, height):
    if os.name == "nt":
        browser.resize(width, height)
    else:
        subprocess.run(["xdotool", "windowsize", "--sync", browser.window, str(width), str(height)],
                       timeout=5, check=True)


def pointer(browser, x, y, *, wheel=False):
    if os.name == "nt":
        browser.click(x, y, wheel=wheel)
    else:
        move = ["mousemove"] + (["--sync"] if wheel else []) + [str(x), str(y)]
        clicks = ["click", "1"] + (["click", "5"] if wheel else [])
        subprocess.run(["xdotool", "windowfocus", "--sync", browser.window, *move, *clicks],
                       timeout=5, check=True)


@contextlib.contextmanager
def temporary_profile():
    profile = tempfile.TemporaryDirectory(prefix="rub-compat-")
    try:
        yield Path(profile.name)
    finally:
        # After a timed-out page, browser helpers can still be closing files.
        # Preserve the page error and let the next isolated batch start.
        for retry in range(6):
            try:
                profile.cleanup()
                break
            except OSError as exc:
                if exc.errno != errno.ENOTEMPTY or retry == 5:
                    raise
                time.sleep(.05 * (2 ** retry))


def chromium_options(profile, url):
    """Use one isolated app window with matching browser flags on both systems."""
    # Use the regular Chromium sandbox, with no extensions, account or saved state.
    options = [
        f"--user-data-dir={profile / 'chromium'}",
        "--no-first-run", "--no-default-browser-check", "--disable-default-apps",
        "--disable-sync", "--disable-background-networking", "--disable-extensions",
        "--disable-component-update", "--disable-features=Translate,MediaRouter",
        "--password-store=basic", "--mute-audio",
        "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1",
        "--window-position=0,0", "--window-size=1280,820", "--force-device-scale-factor=1",
        f"--app={url}",
    ]
    if os.name != "nt":
        options[1:1] = ["--ozone-platform=x11", "--disable-dev-shm-usage"]
    return options


@contextlib.contextmanager
def launch(binary, url, *, chromium=False):
    """Call isolated_display(parser) first, even for screenshot-free cases."""
    parsed = urlsplit(url)
    if (parsed.scheme != "http" or parsed.hostname != "127.0.0.1" or
            not parsed.port or parsed.username or parsed.password):
        raise ValueError("Use an HTTP server bound to 127.0.0.1 on an ephemeral port")
    if os.name == "nt":
        with windows_desktop.launch(binary, url, chromium=chromium) as browser:
            yield browser
        return
    if os.environ.get("RUB_TEST_XVFB_PID") != str(os.getppid()):
        raise RuntimeError("Call isolated_display(parser) before launch")
    args = SimpleNamespace(binary=Path(binary).resolve(strict=True), software=False)
    with temporary_profile() as profile:
        browser = Browser(args, profile, None)
        browser.env.update(GST_AUDIO_SINK="fakesink", RUB_MUTE_AUDIO="1", GSETTINGS_BACKEND="memory")
        if chromium:
            options = chromium_options(profile, url)
        else:
            options = [url]
        with browser.running(*options):
            yield browser
