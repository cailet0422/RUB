"""Measure mixed-language text layout and process memory in four fresh RUB profiles."""
import argparse
from collections import defaultdict
import hashlib
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
import os
from pathlib import Path
import statistics
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from harness import isolated_display, launch


PAGE = Path(__file__).with_name("bidi-fragments-benchmark.html")


def sample(pid):
    proc = Path("/proc") / str(pid)
    # Names can contain spaces and parentheses. utime and stime are fields 14 and 15.
    fields = (proc / "stat").read_text().rsplit(")", 1)[1].split()
    ticks = int(fields[11]) + int(fields[12])
    memory = {}
    for name in ("smaps_rollup", "status"):
        for line in (proc / name).read_text().splitlines():
            key, _, value = line.partition(":")
            if key in ("Rss", "Pss", "Private_Dirty", "Private_Clean", "VmHWM", "RssAnon"):
                memory[key] = int(value.split()[0])
    memory["USS"] = memory.pop("Private_Dirty") + memory.pop("Private_Clean")
    return memory, ticks, time.monotonic()


class Site(BaseHTTPRequestHandler):
    timeout = 5

    def log_message(self, *args):
        pass

    def do_GET(self):
        if self.headers.get("Host") != self.server.host or self.path != "/?sample":
            self.send_error(404)
            return
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.end_headers()
        self.wfile.write(self.server.page)

    def do_POST(self):
        if (self.headers.get("Host") != self.server.host or
                self.headers.get("Origin") != "http://" + self.server.host):
            self.send_error(403)
            return
        length = self.headers.get("Content-Length", "0")
        if (not length.isdecimal() or len(length) > 5 or int(length) > 65536 or
                self.path != ("/warm" if not self.server.snapshots else "/done")):
            self.send_error(400)
            return
        payload = self.rfile.read(int(length))
        self.server.snapshots.append(sample(self.server.browser.process.pid))
        if self.path == "/done":
            self.server.result = payload
        self.send_response(204)
        self.end_headers()


def measure(binary, page):
    with HTTPServer(("127.0.0.1", 0), Site) as server:
        server.timeout = 1
        server.host = f"127.0.0.1:{server.server_port}"
        server.page = page
        server.snapshots = []
        server.result = None
        with launch(binary, f"http://{server.host}/?sample") as browser:
            server.browser = browser
            deadline = time.monotonic() + 90
            while server.result is None:
                browser.alive()
                if time.monotonic() > deadline:
                    raise TimeoutError(f"No complete report from {binary}")
                server.handle_request()
            browser.check_binary()
        result = json.loads(server.result)
    if (result["status"] or len(result["rows"]) != 15 or
            any(row[1] for row in result["rows"])):
        raise RuntimeError(f"Unstable layout in {binary}: {result['rows']}")
    (warm, ticks0, t0), (end, ticks1, t1) = server.snapshots
    cpu = (ticks1 - ticks0) * 1000 / os.sysconf("SC_CLK_TCK")
    return {
        "warmKiB": warm, "endKiB": end,
        "cpuMs": round(cpu, 3), "elapsedMs": round((t1 - t0) * 1000, 3),
        "timingsMs": result["timings"],
    }, [row[2] for row in result["rows"]]


def summarize(runs):
    values = defaultdict(list)
    for run in runs:
        for key, samples in run["timingsMs"].items():
            values[key + "Ms"].extend(samples)
        for key in ("cpuMs", "elapsedMs"):
            values[key].append(run[key])
        values["cores"].append(run["cpuMs"] / run["elapsedMs"])
        for key, final in run["endKiB"].items():
            values[key + "KiB"].append(final)
            if key != "VmHWM":
                values[key + "GrowthKiB"].append(final - run["warmKiB"][key])
    return {k: round(statistics.median(v), 3) for k, v in values.items()}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("before", type=Path)
    parser.add_argument("after", type=Path)
    parser.add_argument("--json", type=Path, required=True)
    args = parser.parse_args()
    if not sys.platform.startswith("linux"):
        parser.error("Linux procfs is required")
    binaries = {"A": args.before.resolve(strict=True), "B": args.after.resolve(strict=True)}
    isolated_display(parser)
    page = PAGE.read_bytes()
    runs = []
    expected = None
    for label in "ABBA":
        record, heights = measure(binaries[label], page)
        if expected is not None and heights != expected:
            raise RuntimeError(f"Height mismatch for {label}: {heights} vs {expected}")
        expected = heights
        runs.append(dict(label=label, **record))
        print(label, summarize([record]), file=sys.stderr, flush=True)
    report = {
        "fixture": PAGE.name, "sha256": hashlib.sha256(page).hexdigest(),
        "affinity": sorted(os.sched_getaffinity(0)),
        "clockTicksPerSecond": os.sysconf("SC_CLK_TCK"),
        "builds": {k: str(v) for k, v in binaries.items()},
        "heightsPx": expected, "runs": runs,
        "median": {k: summarize(r for r in runs if r["label"] == k) for k in binaries},
    }
    args.json.write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(report["median"], indent=2))


if __name__ == "__main__":
    main()
