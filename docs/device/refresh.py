"""Update the diagnostic page from RUB's own icon, GPU code and synthetic samples."""
import argparse
import base64
import json
import re
import sys
from pathlib import Path


def assemble(root: Path, original: str) -> str:
    sys.path.insert(0, str(root / "tests" / "media"))
    import records

    index = json.loads((records.ROOT / "records.json").read_text(encoding="utf-8"))
    samples = []
    for name, codec, box in records.SAMPLES:
        if name == "vvi1":
            continue
        entry = records.record_sample(name, codec, box, index[name])
        media = (records.ROOT / "fixtures" / f"{name}.mp4").read_bytes()
        entry["mp4"] = base64.b64encode(media).decode()
        entry["name"] = name
        samples.append(entry)
    if [entry["name"] for entry in samples] != ["av1", "av1p10", "hvc1", "hevc10", "vvc1"]:
        raise ValueError("Update the labels and fixture order together")
    components = {
        "PLATFORM": (root / "ui/shared/web-platform.js").read_text(encoding="utf-8"),
        "SAMPLES": json.dumps(samples, separators=(",", ":")),
    }
    html = original
    for name, content in components.items():
        begin, end = f"/* BEGIN RUB {name} */", f"/* END RUB {name} */"
        if "</script" in content.lower() or html.count(begin) != 1 or html.count(end) != 1:
            raise ValueError(f"Invalid {name} block")
        prefix = html.split(begin)[0]
        suffix = html.split(end)[1]
        html = prefix + begin + "\n" + content + "\n" + end + suffix
    icon = base64.b64encode((root / "assets/icon/linux/rub-64.png").read_bytes()).decode()
    html, n = re.subn(r"data:image/png;base64,[A-Za-z0-9+/=]+", "data:image/png;base64," + icon, html)
    if n != 1:
        raise ValueError("Expected one RUB icon")
    return html


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="fail if the samples or GPU probe are outdated")
    args = parser.parse_args()
    here = Path(__file__).resolve().parent
    path = here / "RUB-check.html"
    source = path.read_text(encoding="utf-8")
    updated = assemble(here.parents[1], source)
    if args.check:
        if source != updated:
            sys.exit("Refresh the diagnostic page with python3 -B docs/device/refresh.py")
    else:
        path.write_text(updated, encoding="utf-8")
