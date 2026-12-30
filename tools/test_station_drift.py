import io
import json
import math
import sys
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).parent.parent))
from tools import station_drift


def drawing(*points):
    return {
        "name": "Sample", "attribution": "", "lines": [], "tracks": [], "labels": [],
        "stations": [{"id": name, "at": [x, y], "lines": []} for name, x, y in points],
    }


def run_cli(old, new, *options):
    files = {"old.json": json.dumps(old), "new.json": json.dumps(new)}
    output = io.StringIO()
    with patch("builtins.open", lambda path, **kwargs: io.StringIO(files[path])):
        with redirect_stdout(output):
            station_drift.main(["old.json", "new.json", *options])
    return output.getvalue()


class StationDriftTests(unittest.TestCase):
    def test_local_move_after_rotation_scale_and_translation(self):
        old = drawing(("A", 1, 1), ("B", 4, 5), ("C", 3, 6), ("D", -1, 2))
        # (x, y) -> (10 - 2y, -3 + 2x), then move C by (8, 6) in the new grid.
        new = drawing(("D", 6, -5), ("B", 0, 5), ("A", 8, -1), ("C", 6, 9))
        report = station_drift.compare(old, new, ("A", "B"))
        rows = report["stations"]
        self.assertEqual([row["id"] for row in rows], ["C", "A", "B", "D"])
        self.assertEqual((rows[0]["dx"], rows[0]["dy"]), (3, -4))
        self.assertEqual(rows[0]["raw_distance"], math.hypot(3, 3))
        self.assertEqual([row["distance"] for row in rows], [5, 0, 0, 0])
        self.assertEqual(report["max_distance"], 5)
        self.assertEqual(report["median_distance"], 0)

    def test_raw_by_id_with_ties_and_one_added_and_removed(self):
        old = drawing(("C", 1, 1), ("B", 1, 2), ("A", 0, 0), ("D", 2, 2), ("E", 2, 3))
        new = drawing(("F", 8, 8), ("D", 2, 2), ("B", -2, 6), ("C", 2, 1), ("A", 0, -5))
        report = station_drift.compare(old, new)
        self.assertEqual(report["added"], ["F"])
        self.assertEqual(report["removed"], ["E"])
        rows = report["stations"]
        self.assertEqual([row["id"] for row in rows], ["A", "B", "C", "D"])
        self.assertEqual([row["distance"] for row in rows], [5, 5, 1, 0])
        self.assertEqual(rows[1], {"id": "B", "dx": -3, "dy": 4, "distance": 5, "raw_distance": 5})
        self.assertEqual(report["max_distance"], 5)
        self.assertEqual(report["median_distance"], 3)
        old["stations"].reverse()
        new["stations"].reverse()
        self.assertEqual(station_drift.compare(old, new), report)

    def test_reflection_across_anchor_line_remains_visible(self):
        old = drawing(("A", 0, 0), ("B", 4, 0), ("C", 1, 2))
        new = drawing(("A", 0, 0), ("B", 4, 0), ("C", 1, -2))
        report = station_drift.compare(old, new, ("A", "B"))
        self.assertEqual(report["stations"][0]["dy"], -4)
        self.assertEqual(report["max_distance"], 4)
        self.assertEqual(report["median_distance"], 0)

    def test_identical_fractional_positions_have_zero_drift(self):
        sample = drawing(("A", 100, 10), ("B", 200, 40), ("C", 0.1, 0.2))
        report = station_drift.compare(sample, sample, ("A", "B"))
        self.assertEqual(report["max_distance"], 0)

    def test_cli_table_and_json(self):
        old = drawing(("A", 0, 0), ("B", 1, 0), ("C", 2, 2))
        new = drawing(("A", 3, 0), ("B", 4, 0), ("C", 5, 6))
        raw = run_cli(old, new)
        self.assertIn("grid cells", raw)
        self.assertIn("Max: 5", raw)
        self.assertIn("Median: 3", raw)
        options = ("--anchors", "A", "B")
        table = run_cli(old, new, *options)
        lines = [line.split() for line in table.splitlines()]
        header = lines.index(["id", "dx", "dy", "distance", "raw_distance"])
        self.assertEqual(lines[header + 1], ["C", "0", "4", "4", "5"])
        self.assertEqual([line[0] for line in lines[header + 2:header + 4]], ["A", "B"])
        result = json.loads(run_cli(old, new, *options, "--json"))
        self.assertEqual(result, station_drift.compare(old, new, ["A", "B"]))

    def test_no_common_stations_has_no_statistics(self):
        old, new = drawing(("X", 0, 0)), drawing(("Y", 0, 0))
        table = run_cli(old, new)
        self.assertIn("No data", table)
        self.assertIn("Added: Y", table)
        self.assertIn("Removed: X", table)
        report = json.loads(run_cli(old, new, "--json"))
        self.assertEqual(report["stations"], [])
        self.assertIsNone(report["max_distance"])
        self.assertIsNone(report["median_distance"])

    def test_invalid_anchors_and_duplicate_ids(self):
        valid = drawing(("A", 0, 0), ("B", 1, 0))
        with self.assertRaisesRegex(ValueError, "distinct"):
            station_drift.compare(valid, valid, ("A", "A"))
        for invalid, message in [
            (drawing(("A", 0, 0)), "missing anchor"),
            (drawing(("A", 0, 0), ("B", 0, 0)), "coincident anchors"),
            (drawing(("X", 1, 2), ("X", 3, 4)), "duplicate station id"),
        ]:
            for old, new in [(invalid, valid), (valid, invalid)]:
                with self.subTest(message=message, invalid_old=old is invalid):
                    with self.assertRaisesRegex(ValueError, message):
                        station_drift.compare(old, new, ("A", "B"))
        with self.assertRaisesRegex(ValueError, "duplicate station id"):
            station_drift.compare(valid, drawing(("A", 1, 2), ("A", 1, 2)))

    def test_bad_coordinates_fail_even_for_unmatched_stations(self):
        for value in [None, True, "1", math.inf, math.nan]:
            with self.subTest(value=value), self.assertRaisesRegex(ValueError, "finite"):
                station_drift.compare(drawing(), drawing(("A", value, 0)))

    def test_cli_rejects_missing_anchor(self):
        errors = io.StringIO()
        with redirect_stderr(errors), self.assertRaises(SystemExit) as exit_status:
            run_cli(drawing(), drawing(), "--anchors", "A", "B")
        self.assertNotEqual(exit_status.exception.code, 0)
        self.assertIn("missing anchor", errors.getvalue())


if __name__ == "__main__":
    unittest.main()
