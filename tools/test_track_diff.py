import io
import json
import math
import sys
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).parent.parent))
from tools import track_diff


def drawing(stations, *tracks):
    return {
        "name": "Test",
        "attribution": "",
        "lines": [{"id": "L", "name": "Line", "short": "L", "color": "#123456", "mode": "metro"}],
        "labels": [],
        "stations": [{"id": key, "at": point, "lines": [0]} for key, point in stations.items()],
        "tracks": [{"points": list(points), "lines": [0]} for points in tracks],
    }


class TrackDiffTests(unittest.TestCase):
    def test_opposite_changes_cancel_in_totals_but_rank_separately(self):
        a, b, c, d = [0, 0], [4, 0], [0, 4], [4, 4]
        stations = dict(A=a, B=b, C=c, D=d)
        before = drawing(stations, [a, [0, 1], [4, 1], b], [c, d])
        after = drawing(stations, [a, b], [c, [0, 5], [4, 5], d])

        # In each map one path is straight and one takes 1 + 4 + 1 cells.
        straight = {"bends": 0, "length": 4, "detour": 1}
        dogleg = {"bends": 2, "length": 6, "detour": 1.5}
        self.assertEqual(track_diff.compare(before, after)["compared"], [
            {"pair": ["C", "D"], "before": straight, "after": dogleg,
             "delta": {"bends": 2, "length": 2, "detour": 0.5}},
            {"pair": ["A", "B"], "before": dogleg, "after": straight,
             "delta": {"bends": -2, "length": -2, "detour": -0.5}},
        ])

    def test_scaling_changes_length_but_keeps_euclidean_detour(self):
        before = drawing({"A": [0, 0], "B": [3, 4]}, [[0, 0], [3, 0], [3, 4]])
        after = drawing({"A": [0, 0], "B": [6, 8]}, [[0, 0], [6, 0], [6, 8]])
        row, = track_diff.compare(before, after)["compared"]
        # A 3-4-5 triangle has a 5-cell chord, even on an eight-direction grid.
        self.assertEqual(row["before"], {"bends": 1, "length": 7, "detour": 1.4})
        self.assertEqual(row["after"], {"bends": 1, "length": 14, "detour": 1.4})
        self.assertEqual(row["delta"], {"bends": 0, "length": 7, "detour": 0})

    def test_rank_by_increase_not_final_detour_or_added_cells(self):
        a, b, c, d, e, f = [0, 0], [16, 0], [0, 10], [4, 10], [0, 15], [4, 15]
        stations = dict(A=a, B=b, C=c, D=d, E=e, F=f)
        before = drawing(stations, [e, f], [c, d], [a, [0, 4], [16, 4], b])
        after = drawing(stations, [a, [0, 6], [16, 6], b],
                        [e, [0, 16], [4, 16], f], [c, [0, 11], [4, 11], d])
        # AB grows from 24/16 to 28/16. CD and EF grow from 4/4 to 6/4.
        rows = track_diff.compare(before, after)["compared"]
        self.assertEqual([r["pair"] for r in rows], [["C", "D"], ["E", "F"], ["A", "B"]])
        self.assertEqual([r["delta"]["detour"] for r in rows], [0.5, 0.5, 0.25])

    def test_reversed_with_duplicate_points_and_subdivided_diagonal(self):
        a, b, corner = [0, 0], [4, 2], [2, 2]
        before = drawing(dict(A=a, B=b), [a, corner, b])
        after = drawing(dict(B=b, A=a), [b, b, [3, 2], corner, corner, [1, 1], a, a])
        after["lines"].append(dict(after["lines"][0], id="M"))
        after["tracks"][0]["lines"] = [1, 0]
        for station in after["stations"]:
            station["lines"] = [1, 0]
        row, = track_diff.compare(before, after)["compared"]
        self.assertEqual(row["pair"], ["A", "B"])
        self.assertEqual(row["after"]["bends"], 1)
        self.assertAlmostEqual(row["after"]["length"], 2 * math.sqrt(2) + 2)
        self.assertEqual(row["delta"], {"bends": 0, "length": 0, "detour": 0})

    def test_equal_lengths_with_different_bend_counts(self):
        a, b = [0, 0], [3, 4]
        before = drawing(dict(A=a, B=b), [a, [3, 0], b])
        after = drawing(dict(A=a, B=b), [a, [1, 0], [1, 4], b])
        row, = track_diff.compare(before, after)["compared"]
        self.assertEqual(row["after"], {"bends": 2, "length": 7, "detour": 1.4})
        self.assertEqual(row["delta"], {"bends": 1, "length": 0, "detour": 0})

    def test_reversal_and_zero_chord_sort_after_a_decrease(self):
        a, b = [0, 0], [4, 0]
        before = drawing(dict(A=a, B=b), [a, [6, 0], b], [a, a])
        after = drawing(dict(A=a, B=b), [a, [2, 0], [1, 0], a], [a, b])
        decrease, loop = track_diff.compare(before, after)["compared"]
        self.assertEqual(decrease["before"], {"bends": 1, "length": 8, "detour": 2})
        self.assertEqual(decrease["delta"]["detour"], -1)
        self.assertEqual(loop["pair"], ["A", "A"])
        self.assertEqual(loop["before"], {"bends": 0, "length": 0, "detour": None})
        self.assertEqual(loop["after"], {"bends": 1, "length": 4, "detour": None})
        self.assertEqual(loop["delta"], {"bends": 1, "length": 4, "detour": None})

    def test_parallel_tracks_exclude_the_whole_pair_even_if_unique_on_one_side(self):
        a, b, c, d = [0, 0], [1, 0], [3, 0], [4, 0]
        stations = dict(A=a, B=b, C=c, D=d)
        before = drawing(stations, [a, b], [c, d], [b, a], [b, c])
        after = drawing(stations, [d, c], [a, b], [c, d], [a, c])
        report = track_diff.compare(before, after)
        self.assertEqual(report["compared"], [])
        self.assertEqual(report["uncompared"]["parallel"], [
            {"pair": ["A", "B"], "before": [0, 2], "after": [1]},
            {"pair": ["C", "D"], "before": [1], "after": [0, 2]},
        ])
        self.assertEqual(report["added"], [
            {"pair": ["A", "C"], "after": {"bends": 0, "length": 3, "detour": 1}},
        ])
        self.assertEqual(report["removed"], [
            {"pair": ["B", "C"], "before": {"bends": 0, "length": 2, "detour": 1}},
        ])

    def test_no_joining_at_crossings_or_guessing_between_colocated_stations(self):
        a, crossing, b, c = [0, 0], [1, 0], [2, 0], [3, 0]
        before = drawing(dict(A=a, B=b), [a, crossing], [crossing, b])
        after = drawing(dict(A=a, B=b, C=c, D=c), [b, c])
        report = track_diff.compare(before, after)
        for key in ("compared", "added", "removed"):
            self.assertEqual(report[key], [])
        self.assertEqual(report["uncompared"]["endpoints"], [
            {"side": "before", "track": 0, "reason": "no_station", "at": crossing},
            {"side": "before", "track": 1, "reason": "no_station", "at": crossing},
            {"side": "after", "track": 0, "reason": "ambiguous_station", "at": c},
        ])

    def test_repeated_station_id_at_distinct_coordinates_is_ambiguous(self):
        a, b = [0, 0], [2, 0]
        before = drawing(dict(A=a, B=b), [b, a])
        before["stations"].append({"id": "A", "at": [1, 1], "lines": [0]})
        report = track_diff.compare(before, drawing({}))
        self.assertEqual(report["removed"], [])
        self.assertEqual(report["uncompared"]["endpoints"], [
            {"side": "before", "track": 0, "reason": "ambiguous_station", "at": a},
        ])

    def run_cli(self, before, after, *flags):
        out, err = io.StringIO(), io.StringIO()
        maps = [json.dumps(before), json.dumps(after)]
        with patch.object(Path, "read_text", side_effect=maps):
            with redirect_stdout(out), redirect_stderr(err):
                status = track_diff.main(["old.json", "new.json", *flags])
        return status, out.getvalue(), err.getvalue()

    def test_cli_table_and_json(self):
        a, b, c = [0, 0], [4, 0], [4, 4]
        stations = dict(A=a, B=b, C=c)
        before = drawing(stations, [a, b], [a, c], [c, [4, 5]], [a, a])
        after = drawing(stations, [a, [0, 1], [4, 1], b], [b, c], [a, a])
        status, text, err = self.run_cli(before, after)
        self.assertEqual((status, err), (0, ""))
        for token in ("Euclidean", "octilinear", "A -- B", "1 -> 1.5 (+0.5)",
                      "n/a", "Added", "B -- C", "Removed", "A -- C", "no station"):
            self.assertIn(token, text)
        status, output, err = self.run_cli(before, after, "--json")
        self.assertEqual((status, err), (0, ""))
        report = json.loads(output)
        self.assertEqual(report, track_diff.compare(before, after))
        self.assertIn("Euclidean", report["detour_basis"])
        self.assertIsNone(report["compared"][-1]["delta"]["detour"])

    def test_cli_rejects_invalid_coordinates_without_a_partial_report(self):
        for invalid in ([True, 1], [0], [1, math.inf]):
            with self.subTest(invalid=invalid):
                after = drawing({}, [[0, 0], invalid])
                status, output, err = self.run_cli(drawing({}), after, "--json")
                self.assertEqual((status, output), (2, ""))
                self.assertIn("after.tracks[0].points[1]", err)


if __name__ == "__main__":
    unittest.main()
