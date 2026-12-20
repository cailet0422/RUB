#!/usr/bin/env python3
"""Exercise the bundled Hangul fallback in an isolated Linux RUB window."""
import argparse
import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import subprocess
import sys
import threading
import time

from harness import capture_window, check_capture, isolated_display, launch, wait_until
import hangul

HERE = Path(__file__).resolve().parent
FONT = HERE.parents[1] / "vendor/servo-fonts/hangul/hangul.woff2"
LABELS = (
    "cseuckr", "csksc56011987", "euc-kr", "iso-ir-149", "korean",
    "ks_c_5601-1987", "ks_c_5601-1989", "ksc5601", "ksc_5601", "windows-949",
)
META = b'<meta charset="utf-8">'
SYLLABLES = 11172
BATCH = 256
FRAMES = (SYLLABLES + BATCH - 1) // BATCH


def samples():
    utf = hangul.fixture("UTF-8")
    kr = hangul.fixture("EUC-KR")
    assert kr.count(META) == 1 and all(c.encode("cp949") in kr for c in "뷁힣")
    yield "UTF-8 HTTP", "UTF-8", utf
    yield "UTF-8 BOM over HTTP", "euc-kr", b"\xef\xbb\xbf" + utf.replace(META, b"<meta charset=euc-kr>")
    for name in LABELS:
        yield name + " HTTP over conflicting meta", name, kr
        yield name + " HTML", None, kr.replace(META, b'<meta charset="' + name.encode() + b'">')
    pragma = b'<META HTTP-EQUIV="Content-Type" CONTENT="text/html; charset=KS_C_5601-1987">'
    yield "Legacy Content-Type pragma", None, kr.replace(META, pragma)


# The left half uses the engine fallback. The right half receives the same
# font as a page-provided face. Drop that face between frames to exercise
# resource cleanup. The built-in face must stay outside document.fonts.
GRID = b"""<!doctype html>
<html lang=ko><meta charset=utf-8><title>Korean DOM glyphs</title>
<style>
body{margin:0;overflow:hidden;background:white;color:black}
#bar{width:1152px;height:4px}
section{display:inline-block;width:576px;height:576px;vertical-align:top;font-size:0}
span{display:inline-block;height:36px;width:36px;text-align:center;font:29px/36px 'RUB Missing Family',sans-serif;vertical-align:top}
#reference span{font-family:'Reference Hangul',sans-serif}
</style>
<div id=bar></div><section id=fallback></section><section id=reference></section>
<script>
const field = x=>document.getElementById(x);
const paint = ()=>new Promise(ok=>requestAnimationFrame(()=>requestAnimationFrame(ok)));
async function run() {
    const buffer = await (await fetch('/font.woff2')).arrayBuffer();
    let face;
    for (let i=0;i<FRAMES;i++) {
        field('bar').style.background = 'white';
        if(face && !document.fonts.delete(face)) throw Error("Unable to remove face");
        if(document.fonts.size !== 0) throw Error("Unexpected extra font");
        const start = 0xac00 + i * 256;
        const end = Math.min(0xd7a4, start + 256);
        let line='';
        for(let k=start;k<end;k++) line+='<span>'+String.fromCharCode(k)+'</span>';
        field('fallback').innerHTML = line;
        field('reference').replaceChildren();
        await paint();
        face = new FontFace("Reference Hangul", buffer.slice(0));
        await face.load();
        document.fonts.add(face);
        if(face.status !== "loaded" || document.fonts.size !== 1) throw Error("Reference unavailable");
        field('reference').innerHTML = line;
        await paint();
        field('bar').style.background = 'rgb(18,149,'+(100+i)+')';
        await fetch('/done/'+i);
    }
}
run().catch(e=>fetch('/error',{method:'POST',body:String(e)}));
</script>"""

class Site(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        if self.path != "/error":
            return self.send_error(404)
        self.server.error = self.rfile.read(min(4096, int(self.headers["Content-Length"]))).decode()
        self.send_response(204)
        self.end_headers()

    def do_GET(self):
        if self.path == "/":
            body = self.server.body
            kind = "text/html"
            if self.server.label:
                kind += "; charset=" + self.server.label
        elif self.path == "/font.woff2":
            body, kind = self.server.font, "font/woff2"
        elif self.path.startswith("/done/") and self.path[6:].isdigit():
            index = int(self.path[6:])
            if index >= FRAMES:
                return self.send_error(404)
            if not self.server.events[index].wait(25):
                return self.send_error(408)
            body, kind = b"ok", "text/plain"
        else:
            return self.send_error(404)
        self.send_response(200)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        self.wfile.write(body)


def check_labels(server, binary, url, folder):
    rows = []
    for number, (name, server.label, server.body) in enumerate(samples()):
        with launch(binary, url):
            image = wait_until(hangul.frame, name + " decoding marker")
            for attempt in range(35):
                time.sleep(.15)
                new = hangul.frame()
                if new and new.tobytes() == image.tobytes() and not hangul.inspect(image, False):
                    break
                if new:
                    image = new
            else:
                raise RuntimeError("Missing or unstable glyphs for " + name)
            image.save(folder / f"label-{number:02}.png")
            rgb = hashlib.sha256(image.tobytes()).hexdigest()
            if rows and rgb != rows[0]["rgbSha256"]:
                raise RuntimeError("Rendered pixels differ from UTF-8 for " + name)
            rows.append(dict(case=name, fixtureSha256=hashlib.sha256(server.body).hexdigest(),
                             rgbSha256=rgb, rows=len(hangul.ROWS)))
    print(len(rows), "documents with identical pixels in", len(hangul.ROWS), "rows", flush=True)
    return rows


def frame(server, index):
    if server.error:
        raise RuntimeError(server.error)
    screen = capture_window().convert("RGB")
    marker = bytes((18, 149, 100 + index)) * 1152
    offset = screen.tobytes().find(marker)
    if offset < 0 or offset % 3:
        return None
    y, x = divmod(offset // 3, screen.width)
    if x + 1152 > screen.width or y + 580 > screen.height:
        raise RuntimeError("Clipped comparison grid")
    return screen.crop((x, y + 4, x + 1152, y + 580))


def shape(cell):
    # The first available CSS face can change the baseline. Compare
    # thresholded ink masks without their surrounding white space.
    ink = cell.convert("L").point(lambda p: 255 if p < 160 else 0)
    bounds = ink.getbbox()
    if not bounds:
        return None
    mask = ink.crop(bounds)
    return mask.size, mask.tobytes()


def check_grid(server, binary, url, folder):
    server.body = GRID.replace(b"FRAMES", str(FRAMES).encode())
    server.label = "utf-8"
    fallback, reference, examples = set(), set(), []
    matched = 0
    with launch(binary, url):
        for i in range(FRAMES):
            image = wait_until(lambda: frame(server, i), f"Hangul grid {i}", 20)
            for attempt in range(10):
                time.sleep(.1)
                new = frame(server, i)
                if new and new.tobytes() == image.tobytes():
                    break
                if new:
                    image = new
            else:
                raise RuntimeError(f"Unstable Hangul grid {i}")
            image.save(folder / f"frame-{i:02}.png")
            for n in range(min(BATCH, SYLLABLES - i * BATCH)):
                x, y = n % 16 * 36, n // 16 * 36
                left, right = (shape(image.crop((x + k, y, x + k + 36, y + 36))) for k in (0, 576))
                if left:
                    fallback.add(left)
                if right:
                    reference.add(right)
                if left and left == right:
                    matched += 1
                elif len(examples) < 12:
                    examples.append(f"U+{0xAC00 + i * BATCH + n:04X}")
            server.events[i].set()
    print(matched, "of", SYLLABLES, "syllables match the web font")
    return dict(fontSize=29, cells=SYLLABLES, frames=FRAMES, webFacesAdded=FRAMES,
                webFacesRemoved=FRAMES - 1, nonemptyMaskMatches=matched,
                fallbackDistinct=len(fallback), referenceDistinct=len(reference), examples=examples)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--baseline", action="store_true",
                        help="Expect the missing-glyph failure from beta.1 and skip the label tests")
    args = parser.parse_args()
    if not sys.platform.startswith("linux"):
        parser.error("This test requires Linux and Fontconfig")
    os.environ["FONTCONFIG_FILE"] = str(HERE / "hangul-minimal.conf")
    isolated_display(parser)
    check_capture(parser)
    if subprocess.check_output(["fc-list", ":lang=ko", "family"]).strip():
        parser.error("The isolated font list must contain no Korean font families")
    binary = args.binary.resolve(strict=True)
    args.out.mkdir(parents=True, exist_ok=True)
    with binary.open("rb") as stream:
        report = dict(binarySha256=hashlib.file_digest(stream, "sha256").hexdigest(), systemKoreanFonts=0)
    with ThreadingHTTPServer(("127.0.0.1", 0), Site) as server:
        server.font = FONT.read_bytes()
        report["fontSha256"] = hashlib.sha256(server.font).hexdigest()
        server.events = [threading.Event() for i in range(FRAMES)]
        server.error = None
        url = f"http://127.0.0.1:{server.server_port}/"
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            if not args.baseline:
                report["labels"] = check_labels(server, binary, url, args.out)
            grid = report["grid"] = check_grid(server, binary, url, args.out)
        finally:
            for event in server.events:
                event.set()
            server.shutdown()
    (args.out / "coverage.json").write_text(json.dumps(report, indent=2) + "\n")
    if grid["referenceDistinct"] != SYLLABLES:
        raise SystemExit("Incomplete reference font")
    if args.baseline:
        if grid["fallbackDistinct"] == SYLLABLES or grid["nonemptyMaskMatches"] == SYLLABLES:
            raise SystemExit("Expected missing Hangul on beta.1")
    elif grid["fallbackDistinct"] != SYLLABLES or grid["nonemptyMaskMatches"] != SYLLABLES:
        raise SystemExit(f"Unexpected Hangul rendering at {grid['examples']}")


if __name__ == "__main__":
    main()
