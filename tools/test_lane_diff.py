import io
import json
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path
from unittest.mock import patch

import lane_diff


def sample(order, line_ids="ABC", start=(0, 0), end=(2, 0)):
    return {
        "lines": [{"id": name} for name in line_ids],
        "stations": [{"id": "s10", "at": list(start)}, {"id": "s2", "at": list(end)}],
        "tracks": [{"points": [list(start), list(end)], "lines": order}],
    }


class LaneDiffTests(unittest.TestCase):
    def segment(self, old, new):
        report = lane_diff.compare_maps(old, new)
        self.assertEqual(report["unmatched"], [])
        self.assertEqual(len(report["segments"]), 1)
        return report["segments"][0]

    def test_three_lines_reversed(self):
        row = self.segment(sample([0, 1, 2]), sample([2, 1, 0]))
        self.assertEqual(row["stations"], ["s10", "s2"])
        self.assertEqual(row["old_order"], ["A", "B", "C"])
        self.assertEqual(row["new_order"], ["C", "B", "A"])
        self.assertEqual(row["swaps"], [["A", "B"], ["A", "C"], ["B", "C"]])
        self.assertEqual(row["swap_count"], 3)

    def test_inserting_one_line_preserves_both_neighbours(self):
        row = self.segment(sample([0, 2]), sample([0, 1, 2]))
        self.assertEqual(row["added"], ["B"])
        self.assertEqual(row["removed"], [])
        self.assertEqual(row["swaps"], [])
        self.assertEqual(row["swap_count"], 0)

    def test_only_common_lines_can_swap(self):
        # A C D becomes D A C. D passes A and C, while B leaves and E joins.
        row = self.segment(sample([0, 1, 2, 3], "ABCD"), sample([0, 1, 2, 3], "DEAC"))
        self.assertEqual(row["added"], ["E"])
        self.assertEqual(row["removed"], ["B"])
        self.assertEqual(row["swaps"], [["A", "D"], ["C", "D"]])
        self.assertEqual(row["swap_count"], 2)

    def test_stations_move_and_change_table_order(self):
        old = sample([0, 1, 2])
        new = sample([0, 1, 2], start=(9, 3), end=(-1, 4))
        new["stations"].reverse()
        new["tracks"][0]["points"].insert(1, [0, 0])
        row = self.segment(old, new)
        self.assertEqual(row["stations"], ["s10", "s2"])
        self.assertEqual(row["swap_count"], 0)

        new["tracks"][0]["lines"] = [1, 0, 2]
        row = self.segment(old, new)
        self.assertEqual(row["swaps"], [["A", "B"]])
        self.assertEqual(row["swap_count"], 1)

    def test_line_table_reordered(self):
        row = self.segment(sample([0, 1, 2]), sample([1, 2, 0], "CAB"))
        self.assertEqual(row["old_order"], row["new_order"])
        self.assertEqual(row["swap_count"], 0)

    def test_reversing_points_and_lanes_keeps_the_same_order(self):
        backward = sample([2, 1, 0])
        backward["tracks"][0]["points"].reverse()
        row = self.segment(backward, sample([0, 1, 2]))
        self.assertEqual(row["old_order"], ["A", "B", "C"])
        self.assertEqual(row["old_order"], row["new_order"])
        self.assertEqual(row["swap_count"], 0)

    def test_crossing_and_coincident_stations_are_not_guessed(self):
        old = sample([0, 1])
        old["tracks"][0]["points"][-1] = [2, 0.001]
        new = sample([1, 0])
        new["stations"].append({"id": "other", "at": [0, 0]})
        report = lane_diff.compare_maps(old, new)
        self.assertEqual(report["segments"], [])
        crossing, coincident = report["unmatched"]
        self.assertEqual(crossing["stations"], ["s10", None])
        self.assertIn("no station", crossing["reason"])
        self.assertEqual(coincident["stations"], [None, "s2"])
        self.assertIn("multiple stations", coincident["reason"])

    def test_parallel_tracks_in_either_direction_block_the_entire_pair(self):
        old = sample([0, 1])
        old["tracks"].append({"points": [[2, 0], [0, 0]], "lines": [2]})
        report = lane_diff.compare_maps(old, sample([1, 0]))
        self.assertEqual(report["segments"], [])
        skipped = report["unmatched"]
        self.assertEqual([(t["side"], t["track"]) for t in skipped], [("old", 0), ("old", 1), ("new", 0)])
        self.assertTrue(all("multiple tracks" in t["reason"] for t in skipped))

    def test_station_pairs_sorted_and_missing_track_reported(self):
        old, new = sample([0, 1]), sample([1, 0])
        for data in (old, new):
            data["stations"].append({"id": "a", "at": [-2, 0]})
            data["tracks"].append({"points": [[-2, 0], [0, 0]], "lines": [2, 1]})
        new["tracks"].reverse()
        new["tracks"].append({"points": [[-2, 0], [2, 0]], "lines": [0, 1]})
        report = lane_diff.compare_maps(old, new)
        self.assertEqual([r["stations"] for r in report["segments"]], [["a", "s10"], ["s10", "s2"]])
        self.assertEqual([r["swap_count"] for r in report["segments"]], [0, 1])
        skipped, = report["unmatched"]
        self.assertEqual(skipped["stations"], ["a", "s2"])
        self.assertIn("missing in old", skipped["reason"])

    def test_invalid_line_indices_fail_even_at_a_crossing(self):
        for index in (-1, 3, True, 1.0, "1", None):
            with self.subTest(index=index):
                new = sample([0, index])
                new["stations"] = []
                with self.assertRaisesRegex(ValueError, r"new\.tracks\[0\]\.lines\[1\]: invalid line index"):
                    lane_diff.compare_maps(sample([0, 1]), new)

    def test_invalid_station_line_index_identifies_the_station(self):
        old = sample([0, 1])
        old["stations"][1]["lines"] = [3]
        with self.assertRaisesRegex(ValueError, r"old\.stations\[1\]\.lines\[0\]: invalid line index 3"):
            lane_diff.compare_maps(old, sample([0, 1]))

    def test_cli_outputs_both_formats_and_reports_errors(self):
        old, new = sample([0, 1]), sample([1, 0])
        new["tracks"].append({"points": [[2, 0], [3, 0]], "lines": [2]})

        def run(*flags):
            output = io.StringIO()
            inputs = {Path("old.json"): old, Path("new.json"): new}

            def read_text(path, encoding):
                return json.dumps(inputs[path])

            with patch.object(Path, "read_text", read_text), redirect_stdout(output):
                lane_diff.main(["old.json", "new.json", *flags])
            return output.getvalue()

        table = run()
        self.assertIn("s10\ts2\tA,B\tB,A\t-\t-\t1\tA/B", table)
        self.assertIn("no station", table)
        self.assertEqual(json.loads(run("--json")), lane_diff.compare_maps(old, new))
        new["tracks"][0]["lines"] = [-1]
        errors = io.StringIO()
        with redirect_stderr(errors), self.assertRaises(SystemExit) as raised:
            run("--json")
        self.assertNotEqual(raised.exception.code, 0)
        self.assertIn("invalid line index -1", errors.getvalue())


if __name__ == "__main__":
    unittest.main()
