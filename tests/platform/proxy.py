#!/usr/bin/env python3
"""Verify local proxy handshakes, remote DNS, HTTP and WebSocket routing.

No proxy connects to another host. All fixture names use reserved .test names.
The TLS target always fails its handshake, without trusting any test certificate.
"""
import argparse
import base64
import hashlib
import http.server
import json
from pathlib import Path
import runpy
import socketserver
import tempfile
import threading
import time
import urllib.parse

harness = runpy.run_path(str(Path(__file__).parents[1] / "tools" / "memory.py"))
PAGE = b"""<!doctype html><title>Proxy test</title>
<script>
fetch("https://tls.rub.test/").catch(()=>{});
const socket = new WebSocket("ws://socket.rub.test:9444/echo");
socket.onmessage = e => { if (e.data==="ok") fetch("/complete"); };
</script>"""


class Local(socketserver.StreamRequestHandler):
    timeout = 10

    def exactly(self, count):
        data = self.rfile.read(count)
        if len(data) != count:
            raise EOFError
        return data

    def until_zero(self):
        field = bytearray()
        for _ in range(256):
            c = self.exactly(1)
            if c == b"\0":
                return field.decode("ascii")
            field.extend(c)
        raise ValueError("SOCKS4 field too long")

    def socks(self, version):
        if version == 5:
            methods = self.exactly(self.exactly(1)[0])
            assert 0 in methods
            self.wfile.write(b"\x05\0")
            assert self.exactly(4) == b"\x05\x01\0\x03"  # remote DNS
            host = self.exactly(self.exactly(1)[0]).decode("ascii")
            port = int.from_bytes(self.exactly(2), "big")
            self.wfile.write(b"\x05\0\0\x01\x7f\0\0\x01\0\0")
        else:
            assert self.exactly(1) == b"\x01"
            port = int.from_bytes(self.exactly(2), "big")
            assert self.exactly(4)[:3] == b"\0\0\0"
            self.until_zero()
            host = self.until_zero()
            self.wfile.write(b"\0\x5a" + bytes(6))
        self.server.events.add(f"target {host}:{port}")
        return port

    def message(self, prefix=b""):
        line = (prefix + self.rfile.readline(8192)).decode("ascii")
        method, url, _ = line.split()
        headers = {}
        for _ in range(64):
            line = self.rfile.readline(8192)
            if line in (b"", b"\r\n"):
                break
            key, value = line.decode("latin1").split(":", 1)
            headers[key.lower()] = value.strip()
        return method, url, headers

    def handle(self):
        try:
            first = self.exactly(1)
            if first in (b"\x04", b"\x05"):
                if self.socks(first[0]) == 443:
                    return
                first = b""
            elif first == b"\x16":
                self.server.events.add("tls to proxy")
                return
            method, url, headers = self.message(first)
            if method == "CONNECT":
                self.server.events.add("target " + url)
                if not url.endswith(":9444"):
                    self.wfile.write(b"HTTP/1.1 502 Bad Gateway\r\nConnection: close\r\n\r\n")
                    return
                self.wfile.write(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                method, url, headers = self.message()
            self.server.events.add(method + " " + url)
            path = urllib.parse.urlsplit(url).path
            if path == "/echo":
                key = headers["sec-websocket-key"] + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"
                value = base64.b64encode(hashlib.sha1(key.encode()).digest())
                self.wfile.write(b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\n"
                                 b"Connection: Upgrade\r\nSec-WebSocket-Accept: " + value +
                                 b"\r\n\r\n\x81\x02ok\x88\x02\x03\xe8")
                return
            body = PAGE if path == "/start" else b""
            self.wfile.write(b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\n"
                             b"Content-Length: %d\r\n\r\n" % len(body) + body)
        except (ConnectionError, EOFError):
            pass


def run(args, scheme):
    with tempfile.TemporaryDirectory(prefix="rub-route-") as folder, \
            socketserver.ThreadingTCPServer(("127.0.0.1", 0), Local) as server:
        server.daemon_threads = True
        server.events = set()
        threading.Thread(target=server.serve_forever, daemon=True).start()
        profile = Path(folder)
        browser = harness["Browser"](args, profile, None)
        browser.settings.update(proxy_mode="manual", proxy_host="127.0.0.1",
                                proxy_port=str(server.server_address[1]), proxy_scheme=scheme)
        (profile / "settings.json").write_text(json.dumps(browser.settings))
        origin = "http://page.rub.test:9443"
        prefix = origin if scheme == "http" else ""
        want = {"GET " + prefix + "/complete", "GET /echo", "target socket.rub.test:9444",
                "target tls.rub.test:443"}
        if scheme == "https":
            want = {"tls to proxy"}
        if scheme.startswith("socks"):
            want.add("target page.rub.test:9443")
        try:
            with browser.running(origin + "/start"):
                harness["wait_until"](lambda: browser.alive() and want <= server.events, scheme, timeout=18)
            print(scheme, sorted(server.events), flush=True)
        finally:
            server.shutdown()
            if not want <= server.events:
                print("Missing", sorted(want - server.events), "observed", sorted(server.events), flush=True)


class Endpoint(http.server.BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        self.server.hits.add(self.path)
        self.send_response(200)
        self.send_header("Content-Type", "text/html")
        self.send_header("Content-Length", "0")
        self.end_headers()


def policy(args):
    """Use distinct loopback addresses so that a direct fallback is observable."""
    with http.server.ThreadingHTTPServer(("127.0.0.2", 0), Endpoint) as origin, \
            http.server.ThreadingHTTPServer(("127.0.0.1", 0), Endpoint) as proxy:
        for site in (origin, proxy):
            site.hits = set()
            threading.Thread(target=site.serve_forever, daemon=True).start()
        endpoint = f"http://127.0.0.1:{proxy.server_port}"
        try:
            for i, (mode, override, expect) in enumerate([
                ("direct", {}, "direct"),
                ("system", {}, "proxy"),
                ("system", {"no_proxy":"127.0.0.0/8"}, "direct"),
                ("manual", {}, "proxy"),
                ("pac", {}, "blocked"),
                ("system", {"http_proxy":"http://127.0.0.1:0"}, "blocked"),
                ("manual", {"bad_port":"0"}, "blocked"),
            ]):
                path = f"/request-{i}"
                url = f"http://127.0.0.2:{origin.server_port}{path}"
                with tempfile.TemporaryDirectory(prefix="rub-policy-") as folder:
                    profile = Path(folder)
                    browser = harness["Browser"](args, profile, None)
                    browser.settings.update(default_asked=True, proxy_mode=mode,
                                            proxy_host="127.0.0.1", proxy_scheme="http",
                                            proxy_port=override.pop("bad_port", str(proxy.server_port)),
                                            proxy_bypass="")
                    (profile / "settings.json").write_text(json.dumps(browser.settings))
                    browser.env.update(http_proxy=endpoint, https_proxy=endpoint, HTTP_PROXY=endpoint,
                                       HTTPS_PROXY=endpoint, no_proxy="", NO_PROXY="")
                    browser.env.update(override)
                    with browser.running(url):
                        if expect == "blocked":
                            time.sleep(3)
                            browser.alive()
                        else:
                            harness["wait_until"](lambda: browser.alive() and (
                                path in origin.hits or url in proxy.hits), mode, timeout=12)
                        actual = "direct" if path in origin.hits else "blocked"
                        if url in proxy.hits:
                            actual = "proxy" if actual == "blocked" else "both"
                        if actual != expect:
                            raise RuntimeError(f"Mode {mode} expected {expect}, observed {actual}")
                        print("routing", mode, actual, flush=True)
        finally:
            origin.shutdown()
            proxy.shutdown()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.set_defaults(software=False)
    args = parser.parse_args()
    args.binary = args.binary.resolve(strict=True)
    harness["isolated_display"](parser)
    for scheme in ("http", "socks5", "socks4", "https"):
        run(args, scheme)
    policy(args)


if __name__ == "__main__":
    main()
