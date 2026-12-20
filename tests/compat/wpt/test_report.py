"""Offline checks for WPT aggregation. Run with python3 -B tests/compat/wpt/test_report.py."""
import json
from pathlib import Path
import tempfile
import unittest

from report import combine, compare
from run import Files, cases, suite_fingerprint
from trend import trend


class CombinedReport(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.page = {"path": "/dom/attr.html", "result": {"type": "script", "status": 0,
                     "rows": [["duplicate", 0, ""], ["duplicate", 1, ""]]}}
        self.visual = {"path": "/css/a.html", "ref": "/css/ref.html",
                       "result": {"type": "visual", "ok": True}}

    def run_file(self, name, cases, **changes):
        path = self.root / name
        data = {"wpt": "wpt", "capture": "mode", "engine": "rub", "binarySha256": "rub",
                "batchSize": 128, "window": {"userAgent": "browser"}, "complete": True,
                "planned": len(cases), "suiteSha256": name, "cases": cases, "summary": {}}
        path.write_text(json.dumps({**data, **changes}), encoding="utf-8")
        return path

    def test_first_result_wins_and_repeated_names_are_distinct(self):
        first = self.run_file("first", [self.page])
        retry = {**self.page, "result": {"type": "interrupted"}}
        second = self.run_file("second", [retry, self.visual])
        joined = combine([first, second])
        self.assertEqual(joined["planned"], 2)
        self.assertEqual(joined["summary"]["pass"], 1)
        self.assertNotIn("driver_interrupted", joined["summary"])
        paired = compare(joined, joined)["total"]["paired"]
        self.assertEqual(paired, {"bothPass": 1, "neitherPasses": 1, "bothMatch": 1})

    def test_different_effective_deadlines_get_distinct_fingerprints(self):
        suite = self.root / "cases.txt"
        suite.write_text("short.html\nlong.html\n")
        (self.root / "short.html").write_text("<p>short")
        (self.root / "long.html").write_text('<meta name="timeout" content="long">')
        defaults = cases(suite, Files(self.root), ".", None)
        extended = cases(suite, Files(self.root), ".", None, 4)
        self.assertEqual([item["timeout"] for item in defaults], [14000, 65000])
        self.assertEqual([item["timeout"] for item in extended], [56000, 65000])
        self.assertNotEqual(suite_fingerprint(defaults), suite_fingerprint(extended))
        self.assertEqual(suite_fingerprint(defaults[1:]), suite_fingerprint(extended[1:]))

    def test_inconsistent_inputs(self):
        start = self.run_file("first", [self.visual])
        for changes in ({"binarySha256": "different"}, {"complete": False}, {"planned": 5}):
            with self.assertRaises(ValueError):
                combine([start, self.run_file("second", [self.page], **changes)])
        with self.assertRaises(ValueError):
            combine([start, self.run_file("second", [{**self.visual, "ref": "/other"}])])
        with self.assertRaises(ValueError):
            combine([self.run_file("dupe", [self.page, self.page])])

    def test_requests_and_errors_stay_in_totals(self):
        driver = {"path": "/dom/b.html", "result": {"type": "interrupted"}}
        left = combine([self.run_file("same", [self.page, self.visual, driver])])
        right = combine([self.run_file("same", [self.page, {**self.visual, "missing": ["a.png"]},
                                                 {**self.page, "path": driver["path"]}])])
        result = compare(left, right)
        self.assertEqual(result["total"]["first"]["pages"], 3)
        self.assertEqual(result["total"]["second"]["pagesWith404"], 1)
        self.assertEqual(result["withoutRequestOrRunErrors"]["first"]["pages"], 1)
        self.assertEqual(result["withoutRequestOrRunErrors"]["first"]["failed"], 1)

    def test_trend_pairs_duplicate_names_and_excludes_faults_from_clean_subset(self):
        base = combine([self.run_file("base", [self.page, self.visual])])
        changed = {**self.page, "result": {"type": "script", "status": 0, "rows": [
            ["duplicate", 1, ""], ["duplicate", 0, ""], ["third", 0, ""]]}}
        other = {**base, "cases": [changed, {**self.visual, "result": {"type": "blank"}}]}
        new = {**base, "cases": [{**changed, "missing": ["/missing"]}, self.visual]}
        data = trend({"base": base, "other": other, "new": new})
        shared = data["total"]["shared"]
        self.assertEqual(shared["pairedAssertions"], 2)
        self.assertEqual(shared["unpairedAssertions"], 1)
        self.assertEqual(shared.get("pairedReferences", 0), 0)
        self.assertEqual(data["total"]["results"]["base"]["missingAssertions"], 1)
        self.assertEqual(data["total"]["results"]["new"]["passed"], 1)
        self.assertEqual(data["withoutRequestOrRunErrors"]["shared"], {})

    def test_trend_rejects_incompatible_or_incomplete_runs(self):
        base = combine([self.run_file("base", [self.page, self.visual])])
        for change in ({"wpt": "new"}, {"capture": "new"}, {"complete": False},
                       {"suiteSha256": "new"}, {"cases": [self.page]},
                       {"cases": [self.page, {**self.visual, "ref": "/new"}]}):
            with self.assertRaises(ValueError):
                trend({"left": base, "right": {**base, **change}})

    def test_trend_separates_script_and_reference_results(self):
        base = combine([self.run_file("base", [self.page, self.visual])])
        miss = {**self.visual, "result": {"type": "visual", "ok": False}}
        clean = trend({"left": base, "right": {**base, "cases": [self.page, miss]}})[
            "withoutRequestOrRunErrors"]
        self.assertEqual(clean["shared"]["pairedReferences"], 1)
        self.assertEqual(clean["results"]["left"]["matched"], 1)
        self.assertEqual(clean["results"]["right"]["matched"], 0)
        self.assertEqual(clean["results"]["right"]["passed"], 1)


if __name__ == "__main__":
    unittest.main()
