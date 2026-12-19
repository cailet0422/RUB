"""Offline checks for WPT aggregation. Run with python3 -B tests/compat/wpt/test_report.py."""
import json
from pathlib import Path
import tempfile
import unittest

from report import combine, compare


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


if __name__ == "__main__":
    unittest.main()
