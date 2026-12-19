"""Exercise the shipped executable and its own plugins via a loopback origin."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile
import threading
import time

from fixtures import Site, ThreadingHTTPServer

MEDIA = Path(__file__).resolve().parent.parent / "media"
FORMATS = {"mp4": "video/mp4", "webm": "video/webm", "m4a": "audio/mp4",
           "mp3": "audio/mpeg", "flac": "audio/flac", "ogg": "audio/ogg"}


class Report(Site):
    def do_POST(self):
        if self.path in ("/report/audio", "/report/video"):
            size = int(self.headers["Content-Length"])
            if not 0 < size <= 65536:
                return self.send_error(400)
            self.reports[self.path] = json.loads(self.rfile.read(size))
            self.send_response(204)
            self.end_headers()
            return
        super().do_POST()

    def do_GET(self):
        if self.path == "/platform.html":
            page = Path(__file__).with_name("platform.html").read_text(encoding="utf-8")
            self.reply(page.replace('JSON.stringify(result)}));',
                'JSON.stringify(result)})).then(()=>location.replace("/media?autoplay=1"));').encode(), "text/html")
        elif self.path in ("/media?autoplay=1", "/media?audio=1&autoplay=1"):
            page = (MEDIA / "index.html").read_text(encoding="utf-8")
            self.reply(page.replace("start.disabled = false;", """
              await fetch(audio ? "/report/audio" : "/report/video", {
                method: "POST", body: JSON.stringify(window.mediaResults)
              });
              if (!audio) location.replace("/media?audio=1&autoplay=1");""").encode(), "text/html")
        elif self.path.startswith("/fixtures/"):
            name = self.path.removeprefix("/fixtures/")
            extension = name.rpartition(".")[2]
            if not name.isascii() or not name.replace(".", "").isalnum() or extension not in FORMATS:
                return self.send_error(404)
            self.reply((MEDIA / "fixtures" / name).read_bytes(), FORMATS[extension])
        else:
            super().do_GET()


def close(browser):
    if os.name == "nt":
        # The self-contained launcher exits after creating the engine. Target
        # only the rub-engine.exe process created by this particular launcher.
        command = (
            f"""$p=Get-CimInstance Win32_Process -Filter "ParentProcessId={browser.pid} AND Name='rub-engine.exe'";"""
            """foreach($c in $p){$a=Get-Process -Id $c.ProcessId -ErrorAction SilentlyContinue;"""
            """if($a){[void]$a.CloseMainWindow();if(-not $a.WaitForExit(15000)){$a.Kill()}}}"""
        )
        subprocess.run(["powershell.exe", "-NoProfile", "-NonInteractive", "-Command", command],
                       timeout=40, check=True)
    if browser.poll() is None:
        browser.terminate()
    browser.wait(timeout=20)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--software", action="store_true")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="rub-release-") as d, ThreadingHTTPServer(("127.0.0.1", 0), Report) as server:
        profile = Path(d) / "Data"
        profile.mkdir()
        (profile / "settings.json").write_text(json.dumps(dict(auto_update=False, default_asked=True,
            ad_blocking=False, search_suggest=False, proxy_mode="direct", hw_accel=not args.software)))
        threading.Thread(target=server.serve_forever, daemon=True).start()
        env = dict(os.environ, RUB_DATA_DIR=str(profile), RUB_LOG="1", RUB_MUTE_AUDIO="1")
        env.pop("RUB_UI_DIR", None)
        if os.name == "nt":
            # Neither a developer SDK nor global plugins may supply the runtime.
            env["PATH"] = os.pathsep.join([str(Path(env["SystemRoot"]) / "System32"), env["SystemRoot"]])
            env["LOCALAPPDATA"] = d
            for key in list(env):
                if key.startswith(("GST_", "GSTREAMER_")):
                    del env[key]
        origin = f"http://127.0.0.1:{server.server_port}"
        browser = subprocess.Popen([args.binary.resolve(), origin + "/platform.html"], cwd=d, env=env)
        try:
            for key, timeout in (("web", 120), ("video", 120), ("audio", 90)):
                deadline = time.monotonic() + timeout
                while f"/report/{key}" not in Site.reports:
                    if browser.poll() not in (None, 0):
                        raise RuntimeError(f"RUB exited with code {browser.returncode}")
                    if time.monotonic() >= deadline:
                        raise TimeoutError(f"{key} timed out. Requests {dict(Site.hits)}")
                    time.sleep(0.2)
                result = Site.reports[f"/report/{key}"]
                print(key, json.dumps(result, ensure_ascii=True), flush=True)
                if key == "web":
                    for probe in ("storage", "idb", "wasm", "worker", "webcrypto", "offscreen", "audio"):
                        if result.get(probe) is not True:
                            raise RuntimeError(f"{probe} failed")
                    for probe in ("Media Source Extensions", "WebCodecs", "MediaCapabilities"):
                        if result["platform"].get(probe) is not True:
                            raise RuntimeError(f"Missing feature {probe}")
                elif len(result) != (8 if key == "video" else 5) or not all(row["ok"] for row in result):
                    raise RuntimeError(f"{key} playback failed")
        finally:
            close(browser)
            server.shutdown()


if __name__ == "__main__":
    main()
