"""Serve only RUB-check.html to a local browser. Requires Python 3.9+."""
import argparse
import http.server
from pathlib import Path

PAGE = Path(__file__).with_name("RUB-check.html")


class Check(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.headers.get("Host") != self.server.expected_host:
            self.send_error(403)
            return
        if self.path not in ("/", "/RUB-check.html"):
            self.send_error(404)
            return
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(self.server.page)))
        self.send_header("Cache-Control", "no-store")
        self.send_header("X-Content-Type-Options", "nosniff")
        self.send_header("X-Frame-Options", "DENY")
        self.send_header("Referrer-Policy", "no-referrer")
        self.end_headers()
        self.wfile.write(self.server.page)

    def log_message(self, *args):
        pass


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, default=0, help="localhost port (default automatic)")
    args = parser.parse_args()
    page = PAGE.read_bytes()
    with http.server.ThreadingHTTPServer(("127.0.0.1", args.port), Check) as server:
        server.page = page
        server.expected_host = f"127.0.0.1:{server.server_port}"
        print(f"RUB  http://{server.expected_host}/  (Ctrl+C to stop)", flush=True)
        try:
            server.serve_forever()
        except KeyboardInterrupt:
            pass


if __name__ == "__main__":
    main()
