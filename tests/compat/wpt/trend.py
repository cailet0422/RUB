#!/usr/bin/env python3
"""Compare repeated WPT runs on a single set of shared assertions and images."""
import argparse
from collections import Counter, defaultdict
import json
from pathlib import Path

from report import category, combine, row_status, status

CLEAN = {"allAssertionsPassed", "someAssertionsFailed", "pixelMatch", "pixelMismatch"}


def trend(runs):
    """Only count cases with the same path, reference and named assertion in every run."""
    labels = list(runs)
    if len(labels) < 2:
        raise ValueError("At least two labeled runs are required")
    first = runs[labels[0]]
    keys = ("wpt", "capture", "suiteSha256", "planned")
    for label, run in runs.items():
        if not run.get("complete") or len(run["cases"]) != run["planned"]:
            raise ValueError(f"Incomplete run {label}")
        if any(run[k] != first[k] for k in keys):
            raise ValueError(f"Different suite, WPT revision or capture method in {label}")

    totals = defaultdict(Counter)
    counts = defaultdict(lambda: {key: Counter() for key in labels})
    seen = set()
    for entries in zip(*(r["cases"] for r in runs.values()), strict=True):
        page = entries[0]["path"]
        if page in seen or any(e["path"] != page or e.get("ref") != entries[0].get("ref")
                               for e in entries):
            raise ValueError(f"Unexpected page or reference {page}")
        seen.add(page)
        statuses = [status(e) for e in entries]
        visual = bool(entries[0].get("ref"))
        sections = ["total", "area/" + category(page)]
        if not any(e.get("missing") for e in entries) and all(s in CLEAN for s in statuses):
            sections.append("withoutRequestOrRunErrors")

        shared = Counter(pages=1)
        by_run = [Counter() for _ in entries]
        if visual:
            shared["references"] = 1
            if all(s in {"pixelMatch", "pixelMismatch"} for s in statuses):
                shared["pairedReferences"] = 1
                for metrics, s in zip(by_run, statuses, strict=True):
                    metrics["matched"] = int(s == "pixelMatch")
        else:
            shared["scripts"] = 1
            rows = [row_status(e) for e in entries]
            common = set.intersection(*(set(r) for r in rows))
            union = set.union(*(set(r) for r in rows))
            shared["pairedAssertions"] = len(common)
            shared["unpairedAssertions"] = len(union) - len(common)
            for metrics, s, row in zip(by_run, statuses, rows, strict=True):
                metrics["allPassedPages"] = int(s == "allAssertionsPassed")
                metrics["passed"] = sum(row[k] == 0 for k in common)
                metrics["reported"] = len(row)
                metrics["missingAssertions"] = len(union) - len(row)

        for metrics, e, s in zip(by_run, entries, statuses, strict=True):
            metrics["withMissingRequests"] = int(bool(e.get("missing")))
            metrics["withRunErrors"] = int(s not in CLEAN)
        for section in sections:
            totals[section].update(shared)
            for dest, metrics in zip(counts[section].values(), by_run, strict=True):
                dest.update(metrics)

    def section(name):
        return {"shared": dict(totals[name]),
                "results": {k: dict(v) for k, v in counts[name].items()}}

    return {
        **{k: first[k] for k in keys},
        "runs": [{"label": label, "binarySha256": run["binarySha256"],
                  "userAgent": run["window"]["userAgent"]} for label, run in runs.items()],
        "total": section("total"),
        "withoutRequestOrRunErrors": section("withoutRequestOrRunErrors"),
        "areas": {k[5:]: section(k) for k in sorted(totals) if k.startswith("area/")},
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--run", nargs="+", action="append", metavar="LABEL_OR_FILE",
                        required=True, help="Give a label followed by one or more suite JSON files")
    parser.add_argument("--json", type=Path, required=True)
    args = parser.parse_args()
    runs = {}
    for label, *files in args.run:
        if not files or label in runs:
            parser.error("Each run requires a unique label and a file")
        runs[label] = combine([Path(f) for f in files])
    result = trend(runs)
    args.json.write_text(json.dumps(result, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(result["total"], indent=2))


if __name__ == "__main__":
    main()
