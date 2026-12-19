"""Serve demuxed WebCodecs samples from RUB's synthetic MP4 fixtures on loopback."""
import argparse
import base64
import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import subprocess
import threading

ROOT = Path(__file__).resolve().parent
SAMPLES = [
    ("av1", "av01.0.00M.08", "av1C"),
    ("av1p10", "av01.0.00M.10", "av1C"),
    ("hvc1", "hvc1.1.6.L30.90", "hvcC"),
    ("hevc10", "hvc1.2.4.L30.90", "hvcC"),
    ("vvc1", "vvc1.1.L16", "vvcC"),
    ("vvi1", "vvi1", "vvcC"),
]


def sample_offsets(name):
    path = ROOT / "fixtures" / f"{name}.mp4"
    # ffprobe supplies the actual record (without a FullBox header) and
    # the offsets of one key packet in these single-track synthetic files.
    info = json.loads(subprocess.check_output([
        "ffprobe", "-v", "error", "-protocol_whitelist", "file",
        "-select_streams", "v:0", "-read_intervals", "%+#1", "-show_data",
        "-show_entries", "stream=extradata,extradata_size:packet=pos,size,flags",
        "-of", "json", str(path),
    ], timeout=10))
    stream = info["streams"][0]
    desc = bytes.fromhex("".join(line.split(": ", 1)[1][:39] for line in
                                stream["extradata"].splitlines() if ": " in line))
    first = info["packets"][0]
    if len(desc) != stream["extradata_size"] or "K" not in first["flags"]:
        raise ValueError(f"Unexpected codec data in {name}")
    content = path.read_bytes()
    start = content.index(desc)
    return dict(sha256=hashlib.sha256(content).hexdigest(), description=[start, len(desc)],
                packet=[int(first["pos"]), int(first["size"])])


def record_sample(name, codec, box, index):
    # CI uses the checked-in packet offsets, only for the exact files from
    # which they were generated. The packaged app never needs ffprobe.
    content = (ROOT / "fixtures" / f"{name}.mp4").read_bytes()
    if hashlib.sha256(content).hexdigest() != index["sha256"]:
        raise ValueError(f"Fixture changed for {name}. Run records.py --refresh after regenerating it")

    def read(part):
        offset, length = index[part]
        if offset < 0 or length < 1 or offset + length > len(content):
            raise ValueError(f"Invalid {part} in {name}")
        return content[offset:offset + length]

    desc = read("description")
    unit = read("packet")
    if box == "vvcC":
        # Some VVenC versions repeat SPS/PPS in the key picture. Strip
        # these so the decoder must obtain them from the vvcC record.
        count = ((desc[0] >> 1) & 3) + 1
        packet = bytearray()
        while unit:
            length = int.from_bytes(unit[:count], "big")
            if length < 3 or count + length > len(unit):
                raise ValueError("Invalid VVC access unit")
            if unit[count + 1] >> 3 not in (14, 15, 16):
                packet.extend(unit[:count + length])
            unit = unit[count + length:]
        unit = bytes(packet)
    return dict(codec=codec, box=box, description=base64.b64encode(desc).decode(),
                data=base64.b64encode(unit).decode())


def page():
    index = json.loads((ROOT / "records.json").read_text(encoding="utf-8"))
    rows = [record_sample(name, codec, box, index[name]) for name, codec, box in SAMPLES]
    return (ROOT / "records.html").read_bytes().replace(b"[/* SAMPLES */]", json.dumps(rows).encode())


class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path != "/":
            self.send_error(404)
            return
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Cache-Control", "no-store")
        self.send_header("Content-Length", str(len(self.server.page)))
        self.end_headers()
        self.wfile.write(self.server.page)

    def do_POST(self):
        if self.path not in ("/pass", "/fail") or self.headers.get("Origin") != self.server.origin:
            self.send_error(403)
            return
        size = int(self.headers.get("Content-Length", 0))
        if not 0 <= size <= 2048:
            self.send_error(413)
            return
        self.log_message("WebCodecs %r", self.rfile.read(size).decode("utf-8", "replace"))
        self.send_response(204)
        self.end_headers()
        self.server.passed = self.path == "/pass"
        self.server.finished.set()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, default=8769)
    parser.add_argument("--once", action="store_true")
    parser.add_argument("--refresh", action="store_true", help="refresh the fixture index using ffprobe")
    args = parser.parse_args()
    if args.refresh:
        index = {name: sample_offsets(name) for name, _, _ in SAMPLES}
        (ROOT / "records.json").write_text(json.dumps(index, indent=2) + "\n", encoding="utf-8")
        return
    with ThreadingHTTPServer(("127.0.0.1", args.port), Handler) as site:
        site.origin = f"http://127.0.0.1:{site.server_port}"
        site.page = page()
        site.finished = threading.Event()
        print(site.origin + "/", flush=True)
        if not args.once:
            site.serve_forever()
            return
        threading.Thread(target=site.serve_forever, daemon=True).start()
        passed = site.finished.wait(60) and site.passed
        site.shutdown()
        raise SystemExit(0 if passed else 1)


if __name__ == "__main__":
    main()
