#!/usr/bin/env python3
"""Compare two runs without treating missing or dynamically generated cases as passes."""
import argparse
from collections import Counter, defaultdict
import hashlib
import json
from pathlib import Path

from wpt_metrics import summarize


def category(path):
    parts = path.lstrip("/").split("/")
    depth = 2 if parts[0] in {"css", "html", "dom"} and len(parts) > 2 else 1
    if parts[:2] in (["css", "css-conditional"], ["html", "semantics"]) and len(parts) > 3:
        depth = 3
    return "/".join(parts[:depth])


def status(entry):
    value = entry["result"]
    kind = value["type"]
    if kind == "blank":
        return "blankPair"
    if kind == "visual":
        return "pixelMatch" if value["ok"] else "pixelMismatch"
    if kind == "script":
        if value["status"] != 0 or not value["rows"]:
            return "harnessError"
        if all(row[1] == 0 for row in value["rows"]):
            return "allAssertionsPassed"
        return "someAssertionsFailed"
    return {"interrupted": "interrupted", "timeout": "driverTimeout"}.get(kind, "driverError")


def row_status(entry):
    counts = Counter()
    keys = {}
    for name, code, _ in entry["result"].get("rows", ()):
        # Separate repeated names rather than silently dropping duplicates.
        keys[(name, counts[name])] = code
        counts[name] += 1
    return keys


def combine(paths):
    """Merge suites in input order. The first occurrence of each page wins."""
    result = None
    suites = []
    pages = {}
    for path in paths:
        run = json.loads(path.read_text(encoding="utf-8"))
        if not run.get("complete") or len(run["cases"]) != run["planned"]:
            raise ValueError(f"Incomplete run: {path}")
        if result is None:
            result = {**run, "cases": []}
        keys = ("wpt", "engine", "capture", "binarySha256", "batchSize")
        if (any(result.get(k) != run.get(k) for k in keys) or
                result["window"]["userAgent"] != run["window"]["userAgent"]):
            raise ValueError(f"Engine or test environment changed: {path}")
        previous = len(pages)
        visited = set()
        for case in run["cases"]:
            key = case["path"]
            if key in visited:
                raise ValueError(f"Duplicate within a suite: {key}")
            visited.add(key)
            if key in pages:
                if pages[key] != case.get("ref"):
                    raise ValueError(f"Conflicting references: {key}")
                continue
            pages[key] = case.get("ref")
            result["cases"].append(case)
        suites.append({"suiteSha256": run["suiteSha256"], "planned": run["planned"],
                       "newPages": len(pages) - previous})
    if len(suites) > 1:
        result["suites"] = suites
        result["suiteSha256"] = hashlib.sha256(json.dumps(suites, sort_keys=True).encode()).hexdigest()
        result["planned"] = len(pages)
        result["summary"] = summarize(result["cases"])
    return result


def compare(a, b):
    if not a["complete"] or not b["complete"]:
        raise ValueError("Run stopped before the last scheduled page")
    if a.get("capture") != b.get("capture"):
        raise ValueError("Capture methods differ")
    if a["wpt"] != b["wpt"] or a["suiteSha256"] != b["suiteSha256"]:
        raise ValueError("WPT revisions or test lists differ")
    if len(a["cases"]) != a["planned"] or len(b["cases"]) != b["planned"]:
        raise ValueError("Incomplete list")
    groups = defaultdict(lambda: (Counter(), Counter(), Counter()))
    faults = [[], []]
    differences = []
    seen = set()
    for left, right in zip(a["cases"], b["cases"], strict=True):
        key = left["path"]
        if key in seen or right["path"] != key or left.get("ref") != right.get("ref"):
            raise ValueError(f"Unexpected page or reference {key}")
        seen.add(key)
        group = category(key)
        per_page = [Counter(), Counter()]
        matched = Counter()
        rows = []
        for i, entry in enumerate((left, right)):
            outcomes = per_page[i]
            outcomes["pages"] = 1
            kind = status(entry)
            outcomes[kind] = 1
            if kind in {"driverTimeout", "driverError", "harnessError", "interrupted"}:
                faults[i].append(key)
            if entry.get("missing"):
                outcomes["pagesWith404"] = 1
            if kind == "pixelMismatch" and entry["result"].get("maximum", 256) <= 2:
                outcomes["pixelMismatchMaxDelta2"] = 1
            results = row_status(entry)
            rows.append(results)
            for code in results.values():
                outcomes[{0: "passed", 1: "failed", 2: "timeout", 3: "notRun",
                          4: "precondition"}.get(code, "other")] += 1

        # An absent JS interface can prevent the test file from even
        # registering tests. Also compare whole-page results and coverage.
        if left.get("ref") and all(x["result"]["type"] == "visual" for x in (left, right)):
            passed = tuple(x["result"]["ok"] for x in (left, right))
            label = {(True, True): "bothMatch", (False, False): "neitherMatches",
                     (True, False): "firstMatches", (False, True): "secondMatches"}[passed]
            matched[label] += 1

        for test in rows[0].keys() | rows[1].keys():
            if test not in rows[0]:
                matched["onlySecondReported"] += 1
            elif test not in rows[1]:
                matched["onlyFirstReported"] += 1
            else:
                passed = (rows[0][test] == 0, rows[1][test] == 0)
                label = {(True, True): "bothPass", (False, False): "neitherPasses",
                         (True, False): "firstPasses", (False, True): "secondPasses"}[passed]
                matched[label] += 1

        if matched["secondPasses"] or matched["secondMatches"] or matched["onlySecondReported"]:
            differences.append((matched["secondPasses"] + matched["onlySecondReported"] +
                                matched["secondMatches"], key, dict(matched)))
        sections = ["total", group]
        if (not left.get("missing") and not right.get("missing") and
                all(not (set(entry) & {"driverTimeout", "driverError", "harnessError",
                                        "interrupted", "blankPair"}) for entry in per_page)):
            sections.append("withoutRequestOrRunErrors")
        for section in sections:
            for output, counts in zip(groups[section], (*per_page, matched)):
                output.update(counts)

    def engine(run, errors):
        info = {k: run[k] for k in ("engine", "binarySha256", "batchSize", "summary")}
        info["userAgent"] = run["window"]["userAgent"]
        info["pagesWithHarnessOrDriverErrors"] = errors
        return info

    def summary(row):
        return dict(zip(("first", "second", "paired"), map(dict, row)))

    return {
        "wpt": a["wpt"], "suiteSha256": a["suiteSha256"], "capture": a.get("capture"),
        "first": engine(a, faults[0]), "second": engine(b, faults[1]),
        "total": summary(groups.pop("total")),
        "withoutRequestOrRunErrors": summary(groups.pop("withoutRequestOrRunErrors", ({}, {}, {}))),
        "suites": a.get("suites", []),
        "byArea": {key: summary(row) for key, row in sorted(groups.items())},
        "largestGaps": [{"path": path, "paired": values}
                        for _, path, values in sorted(differences, reverse=True)[:25]],
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("first", type=Path)
    parser.add_argument("second", type=Path)
    parser.add_argument("--json", required=True, type=Path)
    parser.add_argument("--also", nargs=2, metavar=("FIRST", "SECOND"), type=Path, action="append",
                        default=[], help="Append suites in order, keeping the first result per path")
    args = parser.parse_args()
    pairs = [(args.first, args.second), *args.also]
    result = compare(*(combine(paths) for paths in zip(*pairs, strict=True)))
    args.json.parent.mkdir(parents=True, exist_ok=True)
    args.json.write_text(json.dumps(result, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    print(json.dumps(result["total"], indent=2, sort_keys=True))


if __name__ == "__main__":
    main()
