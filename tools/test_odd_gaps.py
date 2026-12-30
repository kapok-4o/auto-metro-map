import io
import json
import math
import sys
import unittest
from contextlib import redirect_stderr, redirect_stdout
from copy import deepcopy
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).parent.parent))
from tools import odd_gaps


# One degree along the equator is 1/360 of a great circle.
DEGREE_M = 2 * math.pi * 6_371_000 / 360


def line(line_id, *paths):
    return {"id": line_id, "name": line_id, "color": "#123456",
            "paths": [list(path) for path in paths]}


def network(longitudes, *paths):
    stations = [{"id": key, "name": key, "lon": lon, "lat": 0}
                for key, lon in longitudes.items()]
    return {"name": "Sample", "stations": stations, "lines": [line("L", *paths)]}


def run_cli(data, *options):
    output = io.StringIO()
    with patch("builtins.open", return_value=io.StringIO(json.dumps(data))):
        with redirect_stdout(output):
            odd_gaps.main(["network.json", *options])
    return output.getvalue()


class OddGapsTests(unittest.TestCase):
    def test_even_spacing_across_date_line(self):
        data = network({"A": 179.985, "B": 179.995, "C": -179.995, "D": -179.985}, "ABCD")
        result, = odd_gaps.analyze(data)["lines"]
        self.assertTrue(result["comparable"])
        self.assertEqual(result["gaps"], [])
        self.assertAlmostEqual(result["median_m"], DEGREE_M * .01)

    def test_one_jump_on_a_short_line(self):
        data = network({"A": 0, "B": .001, "C": .002, "D": .012}, "ABCD")
        result, = odd_gaps.analyze(data)["lines"]
        self.assertEqual(result["id"], "L")
        self.assertAlmostEqual(result["median_m"], DEGREE_M * .001)
        gap, = result["gaps"]
        self.assertEqual((gap["kind"], gap["from"], gap["to"]), ("long", "C", "D"))
        self.assertAlmostEqual(gap["distance_m"], DEGREE_M * .010)
        self.assertEqual(gap["positions"], [{"path": 0, "from_index": 2, "to_index": 3}])

    def test_exact_thresholds_do_not_trigger_roundoff_warnings(self):
        # BC is exactly three times the median, then CD exactly one third.
        for coords in ([121.0002, 121.0003, 121.0006, 121.0007],
                       [121.001, 121.004, 121.007, 121.008]):
            with self.subTest(coords=coords):
                data = network(dict(zip("ABCD", coords)), "ABCD")
                result, = odd_gaps.analyze(data, factor=3)["lines"]
                self.assertEqual(result["gaps"], [])

    def test_branches_and_reverse_trips_keep_all_locations_but_one_vote(self):
        data = network({"A": 0, "B": .001, "C": .003, "D": .007, "E": 1, "F": 1.02},
                       "ABC", "BD", "FE", "EF", "FE")
        before = deepcopy(data)
        result, = odd_gaps.analyze(data, factor=4)["lines"]
        self.assertEqual(data, before)
        self.assertEqual(result["nonzero_pairs"], 4)
        # AB, BC, BD, FE measure .001, .002, .006, .020 degrees.
        self.assertAlmostEqual(result["median_m"], DEGREE_M * .004)
        gap, = result["gaps"]
        self.assertEqual((gap["from"], gap["to"]), ("F", "E"))
        self.assertEqual(gap["positions"], [
            {"path": 2, "from_index": 0, "to_index": 1},
            {"path": 3, "from_index": 1, "to_index": 0},
            {"path": 4, "from_index": 0, "to_index": 1},
        ])

    def test_shared_interval_has_separate_line_medians(self):
        data = network({"A": 0, "B": .001, "C": .002, "D": .012, "E": .022, "F": .032},
                       "ABCD")
        data["lines"].append(line("R", "FEDC"))
        local, express = odd_gaps.analyze(data)["lines"]
        self.assertEqual(local["gaps"][0]["kind"], "long")
        self.assertAlmostEqual(express["median_m"], DEGREE_M * .01)
        self.assertTrue(express["comparable"])
        self.assertEqual(express["gaps"], [])

    def test_zero_distance_is_separate_from_short_gaps(self):
        data = network({"A": 0, "B": 0, "C": .001, "D": .003, "E": .0031}, "ABCDE")
        result, = odd_gaps.analyze(data)["lines"]
        self.assertEqual(result["nonzero_pairs"], 3)
        self.assertAlmostEqual(result["median_m"], DEGREE_M * .001)
        self.assertEqual([(g["kind"], g["from"], g["to"]) for g in result["gaps"]],
                         [("zero", "A", "B"), ("short", "D", "E")])
        self.assertAlmostEqual(result["gaps"][1]["distance_m"], DEGREE_M * .0001)

    def test_too_few_unique_nonzero_pairs(self):
        data = network({"A": 180, "B": -180, "C": -179.999, "D": -179}, "ABCD", "DCBA")
        data["lines"].append(line("Z", "ABA"))
        small, zeros = odd_gaps.analyze(data)["lines"]
        self.assertEqual(small["nonzero_pairs"], 2)
        self.assertIsNone(zeros["median_m"])
        for result in (small, zeros):
            self.assertFalse(result["comparable"])
            gap, = result["gaps"]
            self.assertEqual(gap["kind"], "zero")
            self.assertEqual(gap["distance_m"], 0)
        self.assertIn("insufficient", run_cli(data))

    def test_great_circle_away_from_equator(self):
        # Opposite meridians at 60 N are 60 degrees apart over the pole.
        data = network({"A": 0, "B": 180}, "AB")
        for station in data["stations"]:
            station["lat"] = 60
        result, = odd_gaps.analyze(data)["lines"]
        self.assertAlmostEqual(result["median_m"], DEGREE_M * 60)

    def test_cli_factor_and_report(self):
        data = network({"A": 0, "B": .001, "C": .002, "D": .006}, "ABCD")
        table = run_cli(data)
        for field in ("L", "long", "C", "D", "444.78", "111.19", "paths[0]"):
            self.assertIn(field, table)
        report = json.loads(run_cli(data, "--factor", "5", "--json"))
        self.assertEqual(report["lines"][0]["gaps"], [])
        for factor in ("0", "1", "nan", "inf"):
            with self.subTest(factor=factor), redirect_stderr(io.StringIO()):
                with self.assertRaises(SystemExit) as error:
                    run_cli(data, "--factor", factor)
                self.assertNotEqual(error.exception.code, 0)

    def test_invalid_coordinates_and_unknown_station(self):
        data = network({"A": 0, "B": 1}, "AB")
        for value in (-91, 90.01, True, None, "0", math.inf, math.nan):
            with self.subTest(lat=value), self.assertRaisesRegex(ValueError, "B.*lat"):
                data["stations"][1]["lat"] = value
                odd_gaps.analyze(data)
        with self.assertRaisesRegex(ValueError, "A.*lon"):
            odd_gaps.analyze(network({"A": 181, "B": 0}, "AB"))
        with self.assertRaisesRegex(ValueError, "unknown station"):
            odd_gaps.analyze(network({"A": 0, "B": 1}, "AXB"))


if __name__ == "__main__":
    unittest.main()
