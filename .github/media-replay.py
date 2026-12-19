"""Drive the packaged browser using RUB's own device and high-resolution pages."""
from contextlib import contextmanager
from http.server import ThreadingHTTPServer
from pathlib import Path
import argparse
import hashlib
import json
import os
import queue
import sys
import threading
import time

p = argparse.ArgumentParser()
p.add_argument("--source", type=Path, default=Path("source"))
p.add_argument("--binary", type=Path, default=Path("beta/rub-beta.exe"))
p.add_argument("--samples", type=Path, default=Path("samples"))
p.add_argument("--out", type=Path, default=Path("media-reports"))
p.add_argument("--trial", type=int, choices=range(1, 4), default=1)
args = p.parse_args()
sys.path[:0] = [str(args.source / "tests" / name) for name in ("compat", "media/highres")]
import harness
from run import page, handler, NAMES


def sha256(p):
    with p.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


@contextmanager
def session(clips, html):
    events = queue.Queue()
    with ThreadingHTTPServer(("127.0.0.1", 0), handler(clips, events, html)) as server:
        server.origin = f"http://127.0.0.1:{server.server_port}"
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            with harness.launch(args.binary, server.origin + "/") as browser:
                yield browser, events
        finally:
            server.shutdown()


def save(name, obj):
    args.out.mkdir(exist_ok=True, parents=True)
    (args.out / (name + ".json")).write_text(json.dumps(
        dict(sha256=digest, **obj), indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


def device():
    html = (args.source / "docs/device/RUB-check.html").read_text(encoding="utf-8")
    # Only the runner copy can return a JSON result to this loopback origin.
    html = html.replace("connect-src 'none'", "connect-src 'self'")
    html = html.replace("</html>", """
    <script>
    addEventListener('load', () => setTimeout(async () => {
      await document.getElementById('run').onclick();
      await fetch('/progress',{method:'POST',body:document.getElementById('raw').value});
    }, 800));
    </script>
    </html>""")
    with session({}, html.encode()) as (browser, events):
        deadline = time.monotonic() + 240
        while time.monotonic() < deadline:
            browser.alive()
            try:
                report = events.get(timeout=.3)
                break
            except queue.Empty:
                pass
        else:
            raise TimeoutError("device")
    save("device", dict(device=report))
    print("WebGL2", report["web"]["WebGL 2"], "WebGPU", report["webgpu"], flush=True)
    fields = ["video", "auto", "software", "hardware"]
    for row in report["samples"]:
        print(row["codec"], *(row[k]["status"] for k in fields), flush=True)
    return (len(report["samples"]) == 5 and report["secureContext"]
            and all(row[k]["status"] == "pass" for row in report["samples"] for k in fields[:3]))


def playback(pixels):
    clips = {name: args.samples / name for name in NAMES}
    hashes = {name: sha256(path) for name, path in clips.items()}
    html = page({name: "/" + name for name in clips}, True, pixels)
    rows = []
    with session(clips, html) as (browser, events):
        deadline = time.monotonic() + len(clips) * 36 + 25
        active = peak = None
        while time.monotonic() < deadline:
            browser.alive()
            if active is not None and os.name == "nt":
                from windows_memory import snapshot
                reading = snapshot(browser.job, "rub-engine.exe")
                if reading:
                    peak = max(peak or 0, reading["private_commit_bytes"])
            try:
                event = events.get(timeout=.15)
            except queue.Empty:
                continue
            if event["phase"] == "done":
                break
            if event["phase"] == "load" and active is None:
                peak, active = None, event["file"]
            elif event["phase"] == "result" and active == event["file"]:
                if peak:
                    event["peakPrivateCommitMiB"] = round(peak / 1048576, 1)
                event["sha256"] = hashes[active]
                rows.append(event)
                print(active, event["reason"], event.get("dropped"), "/", event.get("frames"),
                      "pixel hashes", event["hashes"], flush=True)
                active = None
            else:
                raise RuntimeError(event)
        else:
            raise TimeoutError(active)
    save("pixels" if pixels else "playback-" + str(args.trial),
         dict(pixelReadback=pixels, results=rows))
    return [row["file"] for row in rows] == NAMES and all(
        row["reason"] == "ended" and row["started"] is not None and row["pos"] >= 1.95
        and row["file"].startswith(f"{row['w']}x{row['h']}-")
        and (not pixels or (not row["errors"] and row["hashes"] >= 2))
        and 0 <= row.get("dropped", -1) < row.get("frames", 0)
        for row in rows)


harness.isolated_display(p)
digest = sha256(args.binary)
passed = []
if args.trial == 1:
    passed.append(device())
passed.append(playback(False))
if args.trial == 1:
    passed.append(playback(True))
if not all(passed):
    raise RuntimeError(f"Inspect the individual results: {passed}")
