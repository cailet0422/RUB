#!/usr/bin/env python3
"""Compare real CSS exclusions, corner hit tests and interior screenshot pixels."""
import argparse
from http.server import ThreadingHTTPServer
import json
from pathlib import Path
import queue
import sys
import threading

from run import BG, BLUE, FILES, Site, capture, isolated_display, launch

# Eleven interior samples per corner in curves.html, in clockwise corner order.
ROUND = "00111111111"
SQUARE = "11111111111"
BEVEL = "00011100111"
SCOOP = "00001100001"
NOTCH = "00000000001"
SQUIRCLE = "01111111111"
MASKS = [
    ROUND, SQUARE, BEVEL, SCOOP, NOTCH, SQUIRCLE, SQUARE, "00000100001",
    (BEVEL, SCOOP, NOTCH, SQUARE), SQUIRCLE, BEVEL, NOTCH,
]


def inspect(browser, steps, cases, stage, paths=False):
    try:
        result, resume = steps.get(timeout=40)
    except queue.Empty as exc:
        browser.alive()
        raise TimeoutError(f"No results for {stage} curves") from exc
    try:
        if result["stage"] != stage or len(result["samples"]) != len(MASKS):
            raise RuntimeError("Unexpected curve fixture response")
        expected_rows = (100 if paths else 76) if stage == "normal" else 1
        if len(result["cases"]) != expected_rows:
            raise RuntimeError("Incomplete set of float measurements")
        cases.extend(result["cases"])
        image, left, top, sx, sy = capture(browser, result["color"])
        for n, samples in enumerate(result["samples"]):
            mask = ROUND if stage == "limits" else MASKS[n]
            quadrants = [mask] * 4 if isinstance(mask, str) else mask
            expected = "".join("".join(bits) for bits in zip(*quadrants))
            hits = "".join(str(int(hit)) for _, _, hit in samples)
            pixels = []
            for x, y, _ in samples:
                rgb = image.getpixel((left + round(x * sx), top + round(y * sy)))
                # Reject unrelated paint, including blank or missing backgrounds.
                pixel = "?"
                for bit, color in (("1", BLUE), ("0", BG)):
                    if all(abs(a - b) <= 20 for a, b in zip(rgb, bytes.fromhex(color))):
                        pixel = bit
                pixels.append(pixel)
            for label, actual in (("hit", hits), ("pixel", "".join(pixels))):
                cases.append(dict(id=f"corner.{stage}.{n}.{label}", actual=actual,
                                  expected=expected, ok=actual == expected))
    finally:
        resume.set()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--chromium", action="store_true")
    parser.add_argument("--rub-limits", action="store_true", help="assert RUB-specific resource limits")
    parser.add_argument("--paths", action="store_true", help="add path arcs and separated subpaths")
    parser.add_argument("--json", type=Path)
    args = parser.parse_args()
    if args.rub_limits and args.chromium:
        parser.error("--rub-limits is exclusive to RUB")
    isolated_display(parser)
    cases = []
    FILES["/curves.html"] = ("text/html", "curves.html")
    with ThreadingHTTPServer(("127.0.0.1", 0), Site) as server:
        server.origin = f"http://127.0.0.1:{server.server_port}"
        server.steps = queue.Queue()
        worker = threading.Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            flags = [key for key, enabled in (("limits", args.rub_limits), ("paths", args.paths))
                     if enabled]
            url = server.origin + "/curves.html#" + "&".join(flags)
            with launch(args.binary, url, chromium=args.chromium) as browser:
                inspect(browser, server.steps, cases, "normal", args.paths)
                if args.rub_limits:
                    inspect(browser, server.steps, cases, "limits")
        finally:
            server.shutdown()
            worker.join()
    failed = [case for case in cases if not case["ok"]]
    report = dict(binary=str(args.binary), cases=cases, passed=len(cases) - len(failed),
                  failed=len(failed), limits=args.rub_limits, paths=args.paths)
    if args.json:
        args.json.parent.mkdir(parents=True, exist_ok=True)
        args.json.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    for case in failed:
        print(case["id"], "expected", case["expected"], "observed", case["actual"])
    print(report["passed"], "passed,", report["failed"], "failed")
    return bool(failed)


if __name__ == "__main__":
    sys.exit(main())
