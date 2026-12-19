"""Aggregate WPT outcomes identically for standalone and combined runs."""
from collections import Counter


def summarize(events):
    totals = Counter()
    for event in events:
        r = event["result"]
        if r["type"] == "script":
            totals["harness_pages"] += 1
            totals["harness_errors"] += int(r["status"] != 0 or not r["rows"])
            for _, status, _ in r["rows"]:
                totals[{0: "pass", 1: "fail", 2: "timeout", 3: "not_run", 4: "precondition"}.get(status, "unknown")] += 1
        elif r["type"] == "visual":
            totals["visual_pass" if r["ok"] else "visual_fail"] += 1
        else:
            totals["driver_" + r["type"]] += 1
        if event.get("missing"):
            totals["missing_assets"] += 1
    return dict(totals)
