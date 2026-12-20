"""Run RUB's offline desktop regression pages against the given executable."""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent


def suites(full):
    yield "render", "render/run.py", []
    yield "layout", "layout/run.py", ["--extended"]
    root = HERE / "layout"
    yield "logical", "wpt/run.py", [
        "--root", root, "--suite", root / "local.txt",
    ]
    yield "legacy", "legacy/run.py", []
    yield "canvas", "efficiency/canvas.py", [
        "--fonts", "--writes", "--transfer", "--incremental", "--crop", "--limits",
    ]
    for name in ("local", "links", "overrides"):
        root = HERE / "legacy_dom"
        yield f"legacy-{name}", "wpt/run.py", [
            "--root", root, "--suite", root / (name + ".txt"),
        ]
    if full:
        yield "curves", "layout/curves.py", ["--paths", "--rub-limits"]
        yield "scroll", "scroll/run.py", ["--extended"]
        yield "images", "images/run.py", [
            "--svg-coordinates", "--svg-sprites", "--svg-bbox", "--svg-lengths",
            "--svg-geometry", "--svg-dom", "--css-masks", "--mask-gradients",
            "--canvas-shadows", "--extended-avif", shutil.which("ffmpeg") or "/usr/bin/ffmpeg",
        ]
        yield "animations", "animations/run.py", []
        yield "components", "animations/run.py", ["--components"]
        yield "timeline", "animations/timeline.py", ["--media"]


def counts(report):
    if "summary" in report:
        # The shared WPT driver also runs our own DOM and visual pairs. Its
        # exit status describes driver failures, so check each result as well.
        results = [item["result"] for item in report["cases"]]
        summary = report["summary"]
        passed = summary.get("pass", 0) + summary.get("visual_pass", 0)
        total = sum(max(1, len(item.get("rows", ()))) for item in results)
        if not report["complete"] or len(results) != report["planned"]:
            raise ValueError("incomplete DOM run")
        if any(item.get("status") or item["type"] not in {"script", "visual"} for item in results):
            raise ValueError("DOM harness or capture failure")
        return passed, total - passed
    if "passed" in report:
        return report["passed"], report["failed"]
    passed = sum(bool(item["ok"]) for item in report["cases"])
    return passed, len(report["cases"]) - passed


def fingerprint(binary):
    with binary.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--full", action="store_true", help="Include input, media, shapes and AVIF")
    parser.add_argument("--out", type=Path, help="Directory for per-suite JSON and the summary")
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    sha = fingerprint(binary)
    results = {}
    with tempfile.TemporaryDirectory(prefix="rub-check-") as temp:
        for name, runner, options in suites(args.full):
            output = Path(temp) / (name + ".json")
            command = [sys.executable, "-B", HERE / runner, binary, *options, "--json", output]
            print(f"Running {name}", flush=True)
            run = subprocess.run(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
            try:
                passed, failed = counts(json.loads(output.read_text(encoding="utf-8")))
                ok = run.returncode == 0 and failed == 0 and passed > 0
                results[name] = {"passed": passed, "failed": failed, "ok": ok}
                print(f"{name} {passed}/{passed + failed}", flush=True)
            except (OSError, ValueError, KeyError, TypeError) as error:
                print(f"{name} missing or invalid report ({error})", file=sys.stderr)
                results[name] = {"ok": False, "returncode": run.returncode}
                ok = False
            if not ok:
                sys.stderr.write(run.stdout.decode("utf-8", errors="replace"))
        if fingerprint(binary) != sha:
            raise RuntimeError("Executable changed during the run")
        if args.out:
            args.out.mkdir(exist_ok=True, parents=True)
            for report in Path(temp).glob("*.json"):
                shutil.copyfile(report, args.out / report.name)
            summary = {"binarySha256": sha, "suites": results}
            (args.out / "summary.json").write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
    return int(not all(item["ok"] for item in results.values()))


if __name__ == "__main__":
    if sys.platform == "win32":
        from windows_desktop import fit_hosted_desktop
        with fit_hosted_desktop():
            sys.exit(main())
    sys.exit(main())
