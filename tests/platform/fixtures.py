"""Self-contained HTTP fixtures for document navigation, permissions and downloads."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from html import escape
from pathlib import Path
import argparse
import collections
import json

BINARY = bytes(range(256)) * 8192


def pdf():
    # Two solid-color vector pages. The page colors verify actual PDF decoding.
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] >>",
    ]
    for num in (5, 6):
        objects.append(f"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 240] /Resources << >> /Contents {num} 0 R >>".encode())
    for rgb in (b"1 0 0", b"0 0 1"):
        stream = rgb + b" rg 0 0 400 240 re f\n"
        objects.append(b"<< /Length %d >>\nstream\n" % len(stream) + stream + b"endstream")
    result = b"%PDF-1.4\n"
    offsets = []
    for n, content in enumerate(objects, 1):
        offsets.append(len(result))
        result += f"{n} 0 obj\n".encode() + content + b"\nendobj\n"
    start = len(result)
    result += b"xref\n0 7\n0000000000 65535 f \n"
    result += b"".join(b"%010d 00000 n \n" % pos for pos in offsets)
    return result + b"trailer\n<< /Root 1 0 R /Size 7 >>\nstartxref\n%d\n%%%%EOF\n" % start


class Site(BaseHTTPRequestHandler):
    hits = collections.Counter()
    reports = {}
    tools = None

    def log_message(self, *_):
        pass

    def reply(self, content, mime, *, attachment=False, short=False, cookie=False):
        self.send_response(200)
        self.send_header("Content-Type", mime)
        self.send_header("Content-Length", str(len(content) + int(short)))
        if attachment:
            self.send_header("Content-Disposition", "attachment; filename=test.bin; filename*=UTF-8''%ED%95%9C%EA%B8%80.bin")
        if cookie:
            self.send_header("Set-Cookie", "sid=demo; Path=/; HttpOnly; SameSite=Strict")
        self.end_headers()
        try:
            self.wfile.write(content)
        except (BrokenPipeError, ConnectionResetError):
            pass

    def do_POST(self):
        self.hits["POST", self.path] += 1
        data = self.rfile.read(int(self.headers.get("Content-Length", "0")))
        if self.path.startswith("/report/scroll/") or self.path in ("/report/web", "/report/rtc", "/report/tools", "/report/layout"):
            self.reports[self.path] = json.loads(data)
            self.send_response(204)
            self.end_headers()
        elif self.path == "/form" and data == b"field=42" and "sid=demo" in self.headers.get("Cookie", ""):
            self.reply(BINARY, "application/octet-stream", attachment=True)
        else:
            self.send_error(400)

    def do_GET(self):
        self.hits["GET", self.path] += 1
        if self.path == "/":
            self.reply(b"""<!doctype html><meta charset=utf-8><title>Download fixture</title>
<style>body{font:22px sans-serif;margin:0}button,a{display:block;padding:0;height:80px;width:100%;
box-sizing:border-box;background:white;color:navy;text-align:center;line-height:80px;font-size:22px}</style>
<form action="/form" method="post"><input type=hidden name=field value=42>
<button type=submit>POST attachment</button></form>
<a href="/attachment">GET attachment</a><a href="/file.pdf">Two page PDF</a>
<a href="/short">Truncated response</a>
<a href="/redirect">Redirect</a>
<script>fetch('/subresource').then(r=>r.arrayBuffer()).then(b=>document.title='Ready '+b.byteLength)</script>""",
                       "text/html", cookie=True)
        elif self.path == "/redirect":
            self.send_response(302)
            self.send_header("Location", "/attachment")
            self.end_headers()
        elif self.path in ("/attachment", "/short", "/subresource"):
            self.reply(BINARY, "application/octet-stream", attachment=True, short=self.path == "/short")
        elif self.path == "/file.pdf":
            self.reply(pdf(), "application/pdf")
        elif self.path == "/auto":
            self.reply(b"<title>Auto</title><script>onload=()=>location.href='/attachment'</script>", "text/html")
        elif self.path in ("/webrtc.html", "/platform.html"):
            self.reply(Path(__file__).with_name(self.path[1:]).read_bytes(), "text/html")
        elif self.path == "/tools" and self.tools:
            self.reply(self.tools, "text/html")
        elif self.path in ("/bright", "/native-dark"):
            color = b"#fff" if self.path == "/bright" else b"#17452e"
            self.reply(b"""<!doctype html><title>Theme</title><style>
                html,body{background:#fff;color:black;margin:0;height:100%}
                @media (prefers-color-scheme:dark){html,body{background:""" + color + b"""}}
                canvas{display:block}
                </style><canvas width=200 height=200></canvas>
                <script>const ctx=document.querySelector("canvas").getContext("2d");
                ctx.fillStyle="#ff0000";ctx.fillRect(0,0,200,200)</script>""", "text/html")
        elif self.path in ("/layout.html", "/scroll.html"):
            self.reply(Path(__file__).with_name(self.path[1:]).read_bytes(), "text/html")
        elif self.path == "/axis.ttf":
            self.reply(Path(__file__).with_name("axis.ttf").read_bytes(), "font/ttf")
        elif self.path == "/worker.js":
            self.reply(b"onmessage=e=>postMessage(e.data * 6)", "text/javascript")
        elif self.path == "/web-platform.js":
            self.reply((Path(__file__).resolve().parents[2] / "ui/shared/web-platform.js").read_bytes(), "text/javascript")
        else:
            self.send_error(404, escape(self.path))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--port", type=int, default=0)
    args = parser.parse_args()
    with ThreadingHTTPServer(("127.0.0.1", args.port), Site) as server:
        print(f"http://127.0.0.1:{server.server_port}", flush=True)
        server.serve_forever()
