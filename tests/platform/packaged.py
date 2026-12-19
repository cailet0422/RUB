"""Exercise the shipped executable and its own plugins via a loopback origin."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import time

from fixtures import Site, ThreadingHTTPServer

MEDIA = Path(__file__).resolve().parent.parent / "media"
COMPOSITOR = MEDIA.parents[1] / "src" / "engine" / "compositor"
sys.path.insert(0, str(MEDIA))
import records

FORMATS = {"mp4": "video/mp4", "webm": "video/webm", "m4a": "audio/mp4",
           "mp3": "audio/mpeg", "flac": "audio/flac", "ogg": "audio/ogg"}
STAGES = {"web": 120, "video": 120, "audio": 90, "webcodecs": 90, "records": 90}
WEBGL = """
  probe("webgl2", () => {
    const canvas = document.createElement("canvas");
    canvas.width = canvas.height = 1;
    const gl = canvas.getContext("webgl2", {antialias:false});
    if (!gl) return {status:"unavailable"};
    const pixel = new Uint8Array(4);
    gl.clearColor(1,0,0,1);
    gl.clear(gl.COLOR_BUFFER_BIT);
    gl.readPixels(0,0,1,1,gl.RGBA,gl.UNSIGNED_BYTE,pixel);
    return {status:gl.getError() === gl.NO_ERROR ? "pass" : "failed", pixel:Array.from(pixel)};
  }),
"""


def inject(path, anchor, replacement):
    page = path.read_text(encoding="utf-8")
    if page.count(anchor) != 1:
        raise RuntimeError(f"Missing or ambiguous fixture hook in {path}")
    return page.replace(anchor, replacement)


class Report(Site):
    def do_POST(self):
        if self.path not in self.server.endpoints or self.headers.get("Origin") != self.server.origin:
            return self.send_error(403)
        size = self.headers.get("Content-Length", "")
        if not size.isdecimal() or len(size) > 5 or not 0 < int(size) <= 65536:
            return self.send_error(400)
        try:
            report = json.loads(self.rfile.read(int(size)))
        except ValueError:
            return self.send_error(400)
        self.send_response(204)
        self.end_headers()
        self.server.results[self.path] = report

    def do_GET(self):
        if self.path == "/platform.html":
            page = inject(Path(__file__).with_name("platform.html"), 'JSON.stringify(result)}));',
                'JSON.stringify(result)})).then(()=>location.replace("/media?autoplay=1"));')
            self.reply(page.replace("Promise.all([", "Promise.all([" + WEBGL).encode(), "text/html")
        elif self.path in ("/media?autoplay=1", "/media?audio=1&autoplay=1"):
            page = inject(MEDIA / "index.html", "start.disabled = false;", """
              await fetch(audio ? "/report/audio" : "/report/video", {
                method: "POST", body: JSON.stringify(window.mediaResults)
              });
              location.replace(audio ? "/webcodecs.html" : "/media?audio=1&autoplay=1");""")
            self.reply(page.encode(), "text/html")
        elif self.path == "/webcodecs.html":
            # Reuse the actual worker and window decoder tests, including
            # audio samples and the VideoFrame canvas pixel checks.
            page = inject(COMPOSITOR / "webcodecs.html", "document.title = text;", """
              document.title = text;
              (window.probeResults ||= []).push(text);
              if (text.startsWith("error ") || text.startsWith("WebCodecs PASS")) {
                fetch("/report/webcodecs", {method:"POST",body:JSON.stringify(window.probeResults)})
                  .then(()=>location.replace("/records.html"));
              }""")
            self.reply(page.encode(), "text/html")
        elif self.path == "/webcodecs.js":
            self.reply((COMPOSITOR / "webcodecs.js").read_bytes(), "text/javascript")
        elif self.path == "/records.html":
            self.reply(self.server.records, "text/html; charset=utf-8")
        elif self.path.startswith("/fixtures/"):
            name = self.path.removeprefix("/fixtures/")
            extension = name.rpartition(".")[2]
            if not name.isascii() or not name.replace(".", "").isalnum() or extension not in FORMATS:
                return self.send_error(404)
            self.reply((MEDIA / "fixtures" / name).read_bytes(), FORMATS[extension])
        else:
            super().do_GET()


# The normal GUI launcher exits after spawning the engine. Never close a
# process based on a recycled parent PID alone. Check the canonical path in
# this test's private runtime, then bind the live process to a handle.
CLOSE_ENGINE = r"""
$ErrorActionPreference = 'Stop'
$launcher = [int]$env:RUB_TEST_PARENT
$root = [IO.Path]::GetFullPath($env:RUB_TEST_RUNTIME)
$filter = "ParentProcessId=$launcher AND Name='rub-engine.exe'"
$closed = 0
foreach ($child in (Get-CimInstance Win32_Process -Filter $filter)) {
  if (!$child.ExecutablePath) { continue }
  $file = [IO.Path]::GetFullPath($child.ExecutablePath)
  $folder = [IO.Path]::GetDirectoryName($file)
  if ([IO.Path]::GetDirectoryName($folder) -ine $root -or
      [IO.Path]::GetFileName($folder) -notmatch '^[0-9a-f]{64}$' -or
      [IO.Path]::GetFileName($file) -ine 'rub-engine.exe') { continue }
  $app = Get-Process -Id $child.ProcessId -ErrorAction SilentlyContinue
  if (!$app) { continue }
  try {
    $null = $app.Handle
    if ($app.HasExited -or $app.Path -ine $file) { continue }
    if (!$app.CloseMainWindow()) { throw 'Test engine has no main window' }
    if (!$app.WaitForExit(30000)) {
      $app.Kill()
      $app.WaitForExit()
      throw 'Packaged browser failed to close gracefully'
    }
    if ($app.ExitCode -ne 0) { throw "Engine exited abnormally: $($app.ExitCode)" }
    $closed++
  } finally { $app.Dispose() }
}
if ($closed -ne 1) { throw "Expected exactly one engine in the isolated runtime, closed $closed" }
Write-Host 'Verified graceful packaged engine exit'
"""


def close(browser, directory):
    if os.name == "nt":
        env = dict(os.environ, RUB_TEST_PARENT=str(browser.pid),
                   RUB_TEST_RUNTIME=str(directory / "RUB-runtime"))
        subprocess.run(["powershell.exe", "-NoProfile", "-NonInteractive", "-Command", CLOSE_ENGINE],
                       env=env, timeout=60, check=True)
    elif browser.poll() is None:
        browser.terminate()
    browser.wait(timeout=20)


def validate(key, result, software):
    if key == "web":
        for probe in ("storage", "idb", "wasm", "simd", "compression", "urlpattern", "worker", "webcrypto", "offscreen", "audio"):
            if result.get(probe) is not True:
                raise RuntimeError(f"{probe} failed")
        for probe in ("Media Source Extensions", "WebCodecs", "MediaCapabilities"):
            if result["platform"].get(probe) is not True:
                raise RuntimeError(f"Missing feature {probe}")
        compute = result["wgsl"]
        expected = ({"unavailable"} if software else {"pass", "no_adapter"})
        if not isinstance(compute, dict) or compute.get("status") not in expected:
            raise RuntimeError(f"Unexpected WGSL status {compute}")
        if compute["status"] == "pass" and compute.get("result") != [7, 14, 21, 28]:
            raise RuntimeError(f"Incorrect WGSL output {compute}")
        gl = result["webgl2"]
        if gl not in ({"status": "unavailable"}, {"status": "pass", "pixel": [255, 0, 0, 255]}):
            raise RuntimeError(f"Unexpected WebGL 2 readback {gl}")
    elif key == "webcodecs":
        expected = {"worker OK", "opus audio OK", "mp4a.40.2 audio OK", "mp3 audio OK",
                    "vp8 OK", "vp09.00.10.08 OK", "av01.0.04M.08 OK", "WebCodecs PASS"}
        if set(result) != expected:
            raise RuntimeError(f"Missing or failed WebCodecs checks {result}")
    elif key == "records":
        decoded = [(entry["codec"], entry["box"]) for entry in result["decoded"]]
        if result["verdict"] != "pass" or decoded != [(c, b) for _, c, b in records.SAMPLES]:
            raise RuntimeError(f"MP4 codec records failed {result}")
    elif len(result) != (8 if key == "video" else 5) or not all(row["ok"] for row in result):
        raise RuntimeError(f"{key} playback failed")
    elif key == "video":
        for row in result:
            if not row.get("ended") or not 0 <= row.get("dropped", -1) < row.get("total", 0):
                raise RuntimeError(f"Missing video output, playback counts or final state {row}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--software", action="store_true")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="rub-release-") as d, ThreadingHTTPServer(("127.0.0.1", 0), Report) as server:
        # GetTempPath() can use a short profile alias such as RUNNER~1, while
        # WMI reports the engine's full image name. Resolve before launching.
        d = str(Path(d).resolve(strict=True))
        profile = Path(d) / "Data"
        profile.mkdir()
        (profile / "settings.json").write_text(json.dumps(dict(auto_update=False, default_asked=True,
            ad_blocking=False, search_suggest=False, proxy_mode="direct", hw_accel=not args.software)))
        server.origin = f"http://127.0.0.1:{server.server_port}"
        server.records = records.page()
        server.endpoints = {f"/report/{name}" for name in STAGES}
        server.results = {}
        env = dict(os.environ, RUB_DATA_DIR=str(profile), RUB_LOG="1", RUB_MUTE_AUDIO="1")
        env.pop("RUB_UI_DIR", None)
        if os.name == "nt":
            # Neither a developer SDK nor global plugins may supply the runtime.
            # os.environ on Windows ignores case. A plain dict copied from
            # it has uppercase keys and normal case-sensitive lookups.
            windows = Path(os.environ["SYSTEMROOT"])
            env["PATH"] = os.pathsep.join([str(windows / "System32"), str(windows)])
            env["LOCALAPPDATA"] = d
            for key in list(env):
                if key.startswith(("GST_", "GSTREAMER_")):
                    del env[key]
        else:
            env.update(HOME=d, XDG_RUNTIME_DIR=d, XDG_CONFIG_HOME=d, XDG_CACHE_HOME=d)
        command = [args.binary.resolve(strict=True)]
        if args.software:
            command.append("--no-hw-accel")
        browser = subprocess.Popen([*command, server.origin + "/platform.html"], cwd=d, env=env)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            for key, timeout in STAGES.items():
                deadline = time.monotonic() + timeout
                while f"/report/{key}" not in server.results:
                    if browser.poll() not in (None, 0):
                        raise RuntimeError(f"RUB exited with code {browser.returncode}")
                    if time.monotonic() >= deadline:
                        raise TimeoutError(f"{key} timed out. Requests {dict(Site.hits)}")
                    time.sleep(0.2)
                result = server.results[f"/report/{key}"]
                print(key, json.dumps(result, ensure_ascii=True), flush=True)
                validate(key, result, args.software)
        finally:
            server.shutdown()
            close(browser, Path(d))


if __name__ == "__main__":
    main()
