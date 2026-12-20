#!/usr/bin/env python3
"""Check the actual Hangul pixels in an isolated RUB window, including native font fallback."""
import argparse
from contextlib import nullcontext
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import threading
import time
import unicodedata

from harness import capture_window, check_capture, isolated_display, launch, wait_until

TEXT = "한글가나다뷁힣서울한국"
JAMO = "ㄱㄴㄷㄹㅁㅂㅅㅇㅈㅊㅋ"
ROWS = [
    ("sans-serif", "sans-serif"),
    ("system-ui", "system-ui"),
    ("serif", "serif"),
    ("monospace", "monospace"),
    ("Latin first", '"Arial", "Liberation Sans", sans-serif'),
    ("English family", '"Malgun Gothic", sans-serif'),
    ("Korean family", '"맑은 고딕", sans-serif'),
    ("UI stack", '"Pretendard", "Segoe UI Variable Text", "Segoe UI", "Malgun Gothic", system-ui'),
    ("Bold", "system-ui"),
    ("Input", "system-ui"),
    ("Jamo", "sans-serif"),
    ("Canvas", "sans-serif"),
    ("SVG", "sans-serif"),
    ("SVG namespace", "RUB Missing Family"),
    ("Decomposed", "sans-serif"),
]
CELL = 44
LABEL = 155
WIDTH = LABEL + len(TEXT) * CELL
MARKER = (15, 155, 164)


def fixture(encoding):
    body = """<!doctype html><html lang="ko"><meta charset="utf-8">
    <title>한글 테스트 · RUB</title><style>
    body {margin:0; background:white; color:black}
    div {height:44px; font:15px/44px sans-serif; white-space:nowrap}
    label {display:inline-block; width:155px; vertical-align:top; text-indent:12px}
    span,input,canvas,svg {width:44px; height:44px; padding:0; border:0; margin:0; background:white;
      text-align:center; display:inline-block; vertical-align:top; font:32px/44px sans-serif}
    </style>"""
    body += f'<div id=marker style="height:5px;width:{WIDTH}px"></div>'
    assert len(TEXT) == len(JAMO)
    for name, family in ROWS:
        body += f"<div><label>{name}</label>"
        for char in JAMO if name == "Jamo" else TEXT:
            style = f"font-family:{family};font-weight:{700 if name == 'Bold' else 400}"
            if name == "Canvas":
                body += f'<canvas width=44 height=44>{char}</canvas>'
            elif name.startswith("SVG"):
                namespace = ' xmlns="http://www.w3.org/2000/svg"' if name == "SVG namespace" else ""
                body += (f'<svg{namespace} width="44" height="44"><text font-family="{family}" font-size="32"'
                         f' x="22" y="34" text-anchor="middle">{char}</text></svg>')
            elif name == "Decomposed":
                body += f'<span>{unicodedata.normalize("NFD", char)}</span>'
            elif name == "Input":
                body += f"<input style='{style}' readonly value='{char}'>"
            else:
                body += f"<span style='{style}'>{char}</span>"
        body += "</div>"
    body += """<script>
    for (const c of document.querySelectorAll("canvas")) {
        const ctx = c.getContext("2d");
        ctx.font = "32px sans-serif";
        ctx.textAlign = "center";
        ctx.fillText(c.textContent, 22, 34);
    }
    const text = Array.from(document.querySelectorAll("input"), x => x.value).join("");
    if (text === EXPECTED && document.characterSet === "UTF-8")
        document.getElementById("marker").style.background = "rgb(15,155,164)";
    </script>"""
    codec = "cp949" if encoding == "EUC-KR" else "utf-8"
    body = body.replace("EXPECTED", json.dumps(TEXT)).replace("UTF-8", encoding)
    return body.encode(codec, errors="xmlcharrefreplace")


class Site(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        if self.path != "/":
            return self.send_error(404)
        self.send_response(200)
        self.send_header("Content-Type", f"text/html; charset={self.server.encoding}")
        self.send_header("Content-Length", str(len(self.server.body)))
        self.end_headers()
        self.wfile.write(self.server.body)


def frame():
    image = capture_window().convert("RGB")
    offset = image.tobytes().find(bytes(MARKER) * WIDTH)
    if offset < 0 or offset % 3:
        return None
    y, x = divmod(offset // 3, image.width)
    y += 5
    bottom = y + CELL * len(ROWS)
    if x + WIDTH > image.width or bottom > image.height:
        raise RuntimeError("Clipped Hangul test window")
    return image.crop((x, y, x + WIDTH, bottom))


def inspect(image, report=True):
    failures = []
    english_family = None
    for row, (label, _) in enumerate(ROWS):
        word = JAMO if label == "Jamo" else TEXT
        shapes = {}
        for col in range(len(word)):
            x, y = LABEL + col * CELL, row * CELL
            cell = image.crop((x, y, x + CELL, y + CELL))
            ink = cell.convert("L").point(lambda p: 255 if p < 180 else 0)
            # Repeated .notdef boxes are a failure even when textContent
            # is correct. Ignore the origin and fractional baseline offsets.
            if ink.histogram()[255] >= 28:
                mask = ink.crop(ink.getbbox())
                shapes[word[col]] = (mask.size, mask.tobytes())
            else:
                failures.append(f"{label} column {col + 1} is blank")
        # A bundled face must not mask a broken DirectWrite alias lookup.
        if label == "English family":
            english_family = shapes
        if os.name == "nt" and label == "Korean family" and shapes != english_family:
            failures.append("localized and English family names disagree")
        count = len(set(shapes.values()))
        if report:
            print(label, count, "distinct shapes for", len(set(word)), "different characters")
        if count < len(set(word)):
            failures.append(label)
    return failures


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--out", type=Path)
    parser.add_argument("--encoding", choices=("UTF-8", "EUC-KR"), default="UTF-8")
    args = parser.parse_args()
    isolated_display(parser)
    check_capture(parser)
    desktop = nullcontext()
    if os.name == "nt":
        import windows_desktop
        desktop = windows_desktop.fit_hosted_desktop()
    with desktop, ThreadingHTTPServer(("127.0.0.1", 0), Site) as server:
        server.encoding = args.encoding
        server.body = fixture(args.encoding)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            with launch(args.binary, f"http://127.0.0.1:{server.server_port}/") as browser:
                if os.name == "nt":
                    browser.resize(1280, 820)
                image = wait_until(frame, f"{args.encoding} Hangul round trip and visible marker", 35)
                # An SVG image can finish rasterizing after the DOM marker.
                for attempt in range(32):
                    time.sleep(.15)
                    current = frame()
                    stable = current and current.tobytes() == image.tobytes()
                    if stable and (attempt == 31 or not inspect(current, report=False)):
                        break
                    if current:
                        image = current
                else:
                    raise RuntimeError("Hangul pixels did not settle")
                if args.out:
                    args.out.parent.mkdir(parents=True, exist_ok=True)
                    image.save(args.out)
        finally:
            server.shutdown()
    failures = inspect(image)
    if failures:
        raise SystemExit("Missing or repeated glyphs in " + ", ".join(failures))
    print("PASS Hangul glyphs", args.encoding)


if __name__ == "__main__":
    main()
