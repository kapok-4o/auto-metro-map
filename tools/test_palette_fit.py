#!/usr/bin/env python3
import json
import pathlib
import subprocess
import sys
import unittest


ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tools"))

import palette_fit


class PaletteFitTests(unittest.TestCase):
    @staticmethod
    def network(line_colours=None):
        colours = line_colours or ["#ff0000", "#ff1100", "#0000ff"]
        return {
            "name": "test",
            "stations": [
                {"id": "a", "name": "A", "lon": 0, "lat": 0},
                {"id": "b", "name": "B", "lon": 1, "lat": 0},
                {"id": "c", "name": "C", "lon": 2, "lat": 0},
            ],
            "lines": [
                {"id": "L1", "name": "One", "color": colours[0], "paths": [["a", "b"]]},
                {"id": "L2", "name": "Two", "color": colours[1], "paths": [["a", "b"]]},
                {"id": "L3", "name": "Three", "color": colours[2], "paths": [["b", "c"]]},
            ],
        }

    def test_assigns_palette_and_reports_before_after_conflicts(self):
        network = self.network()
        network["lines"] = network["lines"][:2]
        report = palette_fit.fit_palette(network, ["#ff0000", "#0000ff"], [])
        self.assertEqual(
            {item["id"]: item["suggested"] for item in report["suggestions"]},
            {"L1": "#ff0000", "L2": "#0000ff"},
        )
        self.assertEqual(len(report["conflicts_before"]), 1)
        self.assertEqual(report["conflicts_after"], [])
        self.assertEqual(report["unresolved"], [])

    def test_locked_colours_remain_and_locked_conflict_is_unresolved(self):
        network = self.network()
        original = json.loads(json.dumps(network))
        report = palette_fit.fit_palette(network, ["#0000ff"], ["L1", "L2"])
        suggestions = {item["id"]: item for item in report["suggestions"]}
        self.assertEqual(suggestions["L1"]["suggested"], "#ff0000")
        self.assertEqual(suggestions["L2"]["suggested"], "#ff1100")
        self.assertTrue(any(item["kind"] == "locked_conflict" for item in report["unresolved"]))
        self.assertEqual(network, original)

    def test_palette_shortage_reports_reused_colour(self):
        report = palette_fit.fit_palette(self.network(), ["#ff0000"])
        self.assertEqual(report["search"]["method"], "exhaustive")
        self.assertEqual(report["same_colour_groups"], [{"color": "#ff0000", "lines": ["L1", "L2", "L3"]}])
        kinds = [item["kind"] for item in report["unresolved"]]
        self.assertIn("palette_shortage", kinds)
        self.assertIn("same_colour", kinds)

    def test_large_search_uses_the_declared_bound_and_is_deterministic(self):
        network = self.network()
        first = palette_fit.fit_palette(network, ["#ff0000", "#0000ff"], max_states=2)
        second = palette_fit.fit_palette(network, ["#ff0000", "#0000ff"], max_states=2)
        self.assertEqual(first, second)
        self.assertEqual(first["search"]["method"], "bounded")
        self.assertLessEqual(first["search"]["evaluated_states"], 2)

    def test_command_has_normal_and_error_exits_without_writing_input(self):
        network = self.network()
        command = [sys.executable, "-B", "tools/palette_fit.py", "-", "--palette", "#ff0000,#0000ff", "--json"]
        result = subprocess.run(
            command,
            cwd=ROOT,
            input=json.dumps(network),
            text=True,
            capture_output=True,
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        report = json.loads(result.stdout)
        self.assertIn("suggestions", report)
        self.assertEqual(network["lines"][0]["color"], "#ff0000")

        error = subprocess.run(
            command[:-1] + ["--locked", "missing"],
            cwd=ROOT,
            input=json.dumps(network),
            text=True,
            capture_output=True,
        )
        self.assertEqual(error.returncode, 2)
        self.assertIn("unknown locked line ID", error.stderr)

    def test_example_is_available(self):
        result = subprocess.run(
            [sys.executable, "-B", "tools/palette_fit.py", "--example"],
            cwd=ROOT,
            text=True,
            capture_output=True,
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("Example network JSON", result.stdout)


if __name__ == "__main__":
    unittest.main()
