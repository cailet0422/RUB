"""Run the same loopback-only fixtures in a fresh RUB or Chromium window."""
import contextlib
import os
from pathlib import Path
import runpy
import tempfile
from types import SimpleNamespace
from urllib.parse import urlsplit


_memory = runpy.run_path(str(Path(__file__).resolve().parents[1] / "tools" / "memory.py"))
Browser = _memory["Browser"]
isolated_display = _memory["isolated_display"]
wait_until = _memory["wait_until"]


@contextlib.contextmanager
def launch(binary, url, *, chromium=False):
    """Call isolated_display(parser) first, even for screenshot-free cases."""
    parsed = urlsplit(url)
    if (parsed.scheme != "http" or parsed.hostname != "127.0.0.1" or
            not parsed.port or parsed.username or parsed.password):
        raise ValueError("Use an HTTP server bound to 127.0.0.1 on an ephemeral port")
    if os.environ.get("RUB_TEST_XVFB_PID") != str(os.getppid()):
        raise RuntimeError("Call isolated_display(parser) before launch")
    args = SimpleNamespace(binary=Path(binary).resolve(strict=True), software=False)
    with tempfile.TemporaryDirectory(prefix="rub-compat-") as temp:
        profile = Path(temp)
        browser = Browser(args, profile, None)
        browser.env.update(GST_AUDIO_SINK="fakesink", RUB_MUTE_AUDIO="1", GSETTINGS_BACKEND="memory")
        if chromium:
            # Use the regular Chromium sandbox, with no extensions, account or saved state.
            options = [
                f"--user-data-dir={profile / 'chromium'}", "--ozone-platform=x11",
                "--no-first-run", "--no-default-browser-check", "--disable-default-apps",
                "--disable-sync", "--disable-background-networking", "--disable-extensions",
                "--disable-component-update", "--disable-features=Translate,MediaRouter",
                "--password-store=basic", "--mute-audio", "--disable-dev-shm-usage",
                "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1",
                "--window-position=0,0", "--window-size=1280,820", "--force-device-scale-factor=1",
                f"--app={url}",
            ]
        else:
            options = [url]
        with browser.running(*options):
            yield browser
