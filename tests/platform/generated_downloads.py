#!/usr/bin/env python3
"""Test real generated-file clicks and session privacy in an isolated Linux desktop.

Run python3 -B tests/platform/generated_downloads.py target/debug/rub.
Requires xvfb-run, xauth and xdotool. Uses only temporary folders and loopback.
"""
import argparse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import runpy
import subprocess
import tempfile
import threading
import time

harness = runpy.run_path(str(Path(__file__).parents[1] / "tools/memory.py"))
PAGE = r"""<!doctype html><meta charset="utf-8"><title>Generated files</title>
<style>*{box-sizing:border-box;margin:0}a,button,iframe,img{display:block;width:95%;height:40px;
border:none;background:#cde}</style>
<a id="blob" download="../한글.bin">Object URL</a>
<a id="encoded" href="data:text/plain,rub%20fixture%00%0A#ignored" download="..\CON.txt">Percent</a>
<a id="data64" href="data:application/octet-stream;base64,AQID/fw=#ignored" download="binary.bin">Base64</a>
<a id="second">Duplicate</a>
<img id="image" usemap="#region" alt="Image map"
     src="data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw==">
<map name="region" style="display:none">
<area id="area" shape="rect" coords="0,0,400,40" href="data:text/plain,map%20data">
</map>
<a id="slice" download="slice.txt">Slice of an unpublished Blob</a>
<a id="child" download="child.txt">Slice after revoking parent URL</a>
<a id="expired" download="expired.txt">Revoked slice</a>
<button id="synthetic">Programmatic requests</button>
<a id="canceled" download="canceled.txt" href="data:text/plain,canceled" onclick="event.preventDefault()">Canceled</a>
<a id="revoked" download="revoked.txt">Revoked</a>
<a id="foreign" download="foreign.txt">Another origin</a>
<a id="mismatch" download="mismatch.txt">Origin mismatch</a>
<iframe src="/frame"></iframe>
<a id="network" download="ordinary.txt" href="/ordinary">Network</a>
<a id="literal" href="data:text/plain,rub-volatile-page">A non-download</a>
<script>
const el = id => document.getElementById(id);
const bytes = new Uint8Array(512 * 1024 + 13);
for (let i = 0; i < bytes.length; i++) bytes[i] = i % 251;
const obj = new Blob([bytes], {type:"application/octet-stream"});
el("blob").href = URL.createObjectURL(obj);
el("blob").onclick = () => setTimeout(() => URL.revokeObjectURL(el("blob").href), 0);
el("second").href = URL.createObjectURL(obj);
el("second").download = "binary.bin";
el("area").download = "image-map.txt";
if (el("second").getAttribute("download") !== "binary.bin" ||
    el("area").getAttribute("download") !== "image-map.txt" ||
    el("blob").download !== "../한글.bin") fetch("/missing-reflection");
el("revoked").href = URL.createObjectURL(new Blob(["revoked"]));
URL.revokeObjectURL(el("revoked").href);
(async () => {
  const hidden = new Blob(["0123456789"]);
  const original = new Blob(["abcd!efgh"]);
  const parentURL = URL.createObjectURL(original);
  el("slice").href = URL.createObjectURL(hidden.slice(2, -2));
  el("child").href = URL.createObjectURL(original.slice(2, 7));
  const expired = URL.createObjectURL(original.slice(1, 3));
  el("expired").href = expired;
  URL.revokeObjectURL(expired);
  URL.revokeObjectURL(parentURL);
  for (const url of [parentURL, expired]) {
    const ok = await fetch(url).then(r => r.ok, () => false);
    if (ok) return fetch("/bad/revoked");
  }
  for (const [id, expected] of [["slice", "234567"], ["child", "cd!ef"]]) {
    const result = await fetch(el(id).href);
    if (!result.ok || await result.text() !== expected) return fetch("/bad/" + id);
  }
  fetch("/fetch-ok");
})().catch(() => fetch("/bad/fetch"));
el("synthetic").onclick = () => {
  for (const url of ["data:text/plain,synthetic", el("second").href]) {
    const link = document.createElement("a");
    link.href = url;
    link.download = "synthetic.txt";
    document.body.appendChild(link);
    link.click();
    link.remove();
    window.__rubInput?.(JSON.stringify({type:"download", url, name:"synthetic.txt"}));
  }
};
window.addEventListener("click",e=>{
  if (e.isTrusted) fetch("/seen/" + e.target.id);
},true);
window.addEventListener("message", e => {
  if (e.origin !== "OTHER" || typeof e.data !== "string" || !e.data.startsWith("blob:")) return;
  el("foreign").href = e.data;
  el("mismatch").href = e.data.replace(e.origin, location.origin);
  fetch("/ready");
});
const frame = document.createElement("iframe");
frame.src = "OTHER/owner";
document.body.appendChild(frame);
</script>"""
OWNER = """<!doctype html><script>
parent.postMessage(URL.createObjectURL(new Blob(["foreign"])), "*");
</script>"""
FRAME = """<!doctype html><style>*{margin:0}a{display:block;height:40px}</style>
<a href="data:text/plain,framed" download="framed.txt" onclick="fetch('/seen/frame')">Frame</a>"""


class Site(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        pages = {"/": PAGE.replace("OTHER", self.server.other), "/owner": OWNER,
                 "/frame": FRAME, "/ordinary": "ordinary"}
        self.server.seen.add(self.path)
        body = pages.get(self.path, "").encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/plain" if self.path == "/ordinary" else "text/html; charset=utf-8")
        self.send_header("Cache-Control", "no-store")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


def check(args, profile, server):
    browser = harness["Browser"](args, profile, None)
    directory = profile / "generated"
    directory.mkdir()
    browser.settings.update(default_asked=True, show_bookmark_bar=True, ask_download=False,
                            auto_sort_downloads=False, download_dir=str(directory))
    (profile / "settings.json").write_text(json.dumps(browser.settings))
    body = bytes(range(251)) * (512 * 1024 // 251 + 1)
    body = body[:512 * 1024 + 13]
    cases = [
        ("blob", "한글.bin", body),
        ("encoded", "_CON.txt", b"rub fixture\x00\n"),
        ("data64", "binary.bin", bytes([1, 2, 3, 253, 252])),
        ("second", "binary (1).bin", body),
        # The image map dispatches the trusted click to the matched <area>.
        # Require that exact target as well as checking the downloaded bytes.
        ("area", "image-map.txt", b"map data"),
        ("slice", "slice.txt", b"234567"),
        ("child", "child.txt", b"cd!ef"),
        ("expired", None, None),
        *[(label, None, None) for label in ("synthetic", "canceled", "revoked", "foreign", "mismatch", "frame")],
        ("network", "ordinary.txt", b"ordinary"),
    ]
    expected = set()

    def wait(test, label):
        return harness["wait_until"](lambda: browser.alive() and test(), label, timeout=14)

    def tap(index, label):
        subprocess.run(["xdotool", "windowfocus", "--sync", browser.window, "mousemove", "--window",
                        browser.window, "130", str(134 + index * 40), "click", "1"], check=True, timeout=5)
        wait(lambda: "/seen/" + label in server.seen, f"trusted click on {label}")

    with browser.running(f"http://127.0.0.1:{server.server_port}/"):
        wait(lambda: "/ready" in server.seen, "loopback frames")
        if "/missing-reflection" in server.seen:
            raise RuntimeError("Anchor and area download properties must reflect their attributes")
        wait(lambda: "/fetch-ok" in server.seen or any(s.startswith("/bad/") for s in server.seen.copy()),
             "ordinary Blob fetch")
        if "/fetch-ok" not in server.seen:
            raise RuntimeError(f"Incorrect ordinary Blob fetch {server.seen}")
        print("PASS ordinary Blob fetch and revocation", flush=True)
        time.sleep(3)
        for index, (label, name, content) in enumerate(cases):
            tap(index, label)
            if name:
                destination = directory / name
                wait(destination.is_file, f"{label} saved as {name}")
                if destination.read_bytes() != content:
                    raise RuntimeError(f"Wrong bytes for {name}")
                expected.add(name)
            time.sleep(0.3)
            found = {file.name for file in directory.iterdir()}
            if found != expected:
                raise RuntimeError(f"{label} saved {found}, expected {expected}")
            print("PASS", label, flush=True)
        tap(len(cases), "literal")
        time.sleep(1)
    items = json.loads((profile / "downloads.json").read_text())["items"]
    if len(items) != len(expected) or any(Path(i["path"]).parent != directory for i in items):
        raise RuntimeError("Unexpected file or destination")
    if sum(i["source"] == "generated" and not i["url"] for i in items) != 7:
        raise RuntimeError("Generated URLs must not be retryable")
    for file in ("downloads.json", "session.json", "recently-closed.json", "history.json"):
        path = profile / file
        if path.exists() and any(token in path.read_text() for token in ("data:", "blob:", "rub-volatile-page")):
            raise RuntimeError(f"Volatile URL persisted in {file}")
    print("PASS volatile URL persistence", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.set_defaults(software=False)
    args = parser.parse_args()
    args.binary = args.binary.resolve(strict=True)
    harness["isolated_display"](parser)
    with tempfile.TemporaryDirectory(prefix="rub-generated-") as tmp, \
            ThreadingHTTPServer(("127.0.0.1", 0), Site) as site, \
            ThreadingHTTPServer(("127.0.0.1", 0), Site) as second:
        for server in (site, second):
            server.other = f"http://127.0.0.1:{second.server_port}"
            server.seen = set()
            threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            check(args, Path(tmp), site)
        finally:
            site.shutdown()
            second.shutdown()


if __name__ == "__main__":
    main()
