import json
import io
import sys
import tempfile
import unittest
from contextlib import redirect_stdout
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent.parent))
from tools import check


class CheckTests(unittest.TestCase):
    def test_existing_examples_are_checked_offline(self):
        for city in ("chengdu", "vienna", "london"):
            report = check.check(city, emit=False)
            self.assertEqual(report["errors"], [], city)

    def test_bad_sample_has_traceable_errors_and_separate_warning(self):
        network = {
            "stations": [
                {"id": "a", "name": "A", "lat": 0, "lon": 0},
                {"id": "a", "name": "A duplicate", "lat": 0, "lon": 0.01},
                {"id": "b", "name": "B", "lat": 0, "lon": 0.001},
            ],
            "lines": [
                {
                    "id": "L",
                    "color": "blue",
                    "paths": [[], ["a", "missing"], ["a", "b"]],
                }
            ],
        }

        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "bad.json"
            path.write_text(json.dumps(network), encoding="utf-8")
            report = check.check_file(
                path, {"lines": 1, "stations": 3}, "bad"
            )
        error_codes = {item["code"] for item in report["errors"]}
        self.assertTrue(
            {"duplicate_station_id", "empty_path", "invalid_color", "unknown_station"}
            <= error_codes
        )
        path_errors = [
            item for item in report["errors"] if item.get("line") == "L"
        ]
        self.assertIn({"line": "L", "path": 0}, [
            {"line": item["line"], "path": item["path"]} for item in path_errors
            if "path" in item
        ])
        self.assertIn({"line": "L", "path": 1}, [
            {"line": item["line"], "path": item["path"]} for item in path_errors
            if "path" in item
        ])
        self.assertTrue(report["warnings"])
        self.assertFalse(report["summaries"] == [])

    def test_topology_summaries(self):
        stations = [
            {"id": name, "name": name, "lat": 0, "lon": index}
            for index, name in enumerate("abcdef")
        ]
        cases = (
            (["a", "b", "c", "a"], "single ring"),
            (["a", "b", "c", "a"], ["d", "e", "f", "d"], "multi-ring"),
            (["a"], [], "no valid intervals"),
        )
        for paths, expected in (([cases[0][0]], cases[0][1]),
                                ([cases[1][0], cases[1][1]], cases[1][2]),
                                ([cases[2][0], cases[2][1]], cases[2][2])):
            report = check.check_network(
                {"stations": stations, "lines": [{"id": "L", "color": "#123456", "paths": paths}]},
                {"lines": 1, "stations": 6},
                "topology",
            )
            self.assertIn(expected, report["summaries"][0]["message"])

    def test_json_output_and_error_exit_switch(self):
        output = io.StringIO()
        with redirect_stdout(output):
            self.assertEqual(check.main(["--json", "vienna"]), 0)
        report = json.loads(output.getvalue())
        self.assertEqual(report["city"], "vienna")
        self.assertEqual(report["errors"], [])

        output = io.StringIO()
        with redirect_stdout(output):
            self.assertEqual(check.main(["--fail-on-errors", "missing-network"]), 1)


if __name__ == "__main__":
    unittest.main()
