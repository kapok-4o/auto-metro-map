import io
import json
import sys
import unittest
from collections import Counter, defaultdict
from contextlib import redirect_stdout
from copy import deepcopy
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).parent.parent))
from tools import shared_runs


def network(**services):
    stations = sorted({s for paths in services.values() for path in paths for s in path})
    return {
        "name": "Example",
        "stations": [
            {"id": s, "name": s, "lon": i, "lat": 0}
            for i, s in enumerate(stations)
        ],
        "lines": [
            {"id": line, "name": line, "color": "#123456", "paths": [list(p) for p in paths]}
            for line, paths in services.items()
        ],
    }


class SharedRunsTests(unittest.TestCase):
    def check_runs(self, data):
        # Compare the expanded runs with the input, retaining multiplicities
        # in the output so a second visit to any shared edge fails the test.
        services = defaultdict(set)
        for line in data["lines"]:
            for path in line["paths"]:
                for a, b in zip(path, path[1:]):
                    if a != b:
                        services[frozenset((a, b))].add(line["id"])
        expected = Counter(
            (edge, tuple(sorted(lines))) for edge, lines in services.items() if len(lines) > 1
        )
        report = shared_runs.analyze(data)
        actual = Counter()
        for run in report["runs"]:
            stops = run["stations"]
            self.assertGreater(run["segments"], 0)
            self.assertEqual(run["segments"], len(stops) - 1)
            for a, b in zip(stops, stops[1:]):
                actual[frozenset((a, b)), tuple(run["lines"])] += 1
        self.assertEqual(actual, expected)

        reordered = deepcopy(data)
        reordered["stations"].reverse()
        reordered["lines"].reverse()
        for line in reordered["lines"]:
            line["paths"].reverse()
            for path in line["paths"]:
                path.reverse()
        self.assertEqual(shared_runs.analyze(reordered), report)
        return report["runs"]

    def test_three_lines_become_two_at_b(self):
        data = network(red=["abcd"], green=["ab"], blue=["dcba"])
        runs = self.check_runs(data)
        self.assertEqual(
            [(r["stations"], r["lines"], r["segments"]) for r in runs],
            [
                (["b", "c", "d"], ["blue", "red"], 2),
                (["a", "b"], ["blue", "green", "red"], 1),
            ],
        )
        self.assertEqual(runs[1]["end"], [{"neighbor": "c", "added": [], "removed": ["green"]}])
        self.assertEqual(runs[0]["start"], [{"neighbor": "a", "added": [], "removed": ["green"]}])

    def test_join_from_a_single_line_and_end_at_a_terminus(self):
        run, = self.check_runs(network(x=["abcd"], y=["bcd"]))
        self.assertEqual(run["start"], [{"neighbor": "a", "added": ["y"], "removed": []}])
        self.assertEqual(run["end"], [{"neighbor": None, "added": [], "removed": ["x", "y"]}])

    def test_reverse_trips_and_repeated_stops_count_once_per_line(self):
        data = network(r=["aabbcd", "dcba", "abcd"], s=["", "d", "cbb", "ba"])
        data["links"] = [["c", "d"]]
        run, = self.check_runs(data)
        self.assertEqual(run["stations"], ["a", "b", "c"])
        self.assertEqual(run["lines"], ["r", "s"])
        self.assertEqual(run["end"], [{"neighbor": "d", "added": [], "removed": ["s"]}])

    def test_no_inferred_express_walking_or_between_path_edges(self):
        data = network(local=["abcd"], express=["ad"], shuttle=["b", "c"], return_trip=["da", "ad"])
        data["links"] = [["a", "b"]]
        run, = self.check_runs(data)
        self.assertEqual(run["stations"], ["a", "d"])
        self.assertEqual(run["lines"], ["express", "return_trip"])
        self.assertEqual(self.check_runs(network(local=["abc"], express=["ac", "ca"])), [])

    def test_y_splits_even_with_identical_line_sets(self):
        data = network(x=["azb", "zc"], y=["cza", "bz"])
        runs = self.check_runs(data)
        self.assertEqual([r["stations"] for r in runs], [["a", "z"], ["b", "z"], ["c", "z"]])
        self.assertEqual(runs[0]["end"], [
            {"neighbor": "b", "added": [], "removed": []},
            {"neighbor": "c", "added": [], "removed": []},
        ])

    def test_equal_counts_with_different_lines_and_single_line_branches(self):
        data = network(x=["abcd"], y=["ab", "be"], z=["bc"])
        first, second = self.check_runs(data)
        self.assertEqual(first["stations"], ["a", "b"])
        self.assertEqual(second["stations"], ["b", "c"])
        self.assertEqual(first["end"], [
            {"neighbor": "c", "added": ["z"], "removed": ["y"]},
            {"neighbor": "e", "added": [], "removed": ["x"]},
        ])
        self.assertEqual(second["start"][0], {"neighbor": "a", "added": ["z"], "removed": ["y"]})

    def test_ring_starts_at_smallest_id_towards_smaller_neighbor(self):
        data = network(x=["dacbd"], y=["bcadb"])
        run, = self.check_runs(data)
        self.assertEqual(run["stations"], ["a", "c", "b", "d", "a"])
        self.assertEqual((run["start"], run["end"]), ([], []))
        self.assertEqual(self.check_runs(network(x=["cbdac"], y=["adbca"])), [run])

    def test_loop_attached_to_a_branch_keeps_the_junction_as_both_ends(self):
        runs = self.check_runs(network(x=["zabzx"], y=["xzbaz"]))
        self.assertEqual([r["stations"] for r in runs], [["z", "a", "b", "z"], ["x", "z"]])
        self.assertEqual(runs[0]["start"], [{"neighbor": "x", "added": [], "removed": []}])
        self.assertEqual(runs[0]["end"], runs[0]["start"])

    def test_reject_ambiguous_ids_and_unknown_stations(self):
        for table in ("lines", "stations"):
            data = network(x=["ab"], y=["ba"])
            data[table].append(data[table][0])
            with self.assertRaisesRegex(ValueError, "duplicate ID"):
                shared_runs.analyze(data)
        data = network(x=["ab"], y=["ba"])
        data["lines"][0]["paths"].append(["missing"])
        with self.assertRaisesRegex(ValueError, "unknown station 'missing'"):
            shared_runs.analyze(data)

    def test_cli_explains_the_limits_in_text_and_json(self):
        data = network(x=["桥b"], y=["b桥"])
        for flags in ([], ["--json"]):
            out = io.StringIO()
            with patch.object(Path, "read_text", return_value=json.dumps(data)), redirect_stdout(out):
                self.assertEqual(shared_runs.main(["sample.json", *flags]), 0)
            text = out.getvalue()
            self.assertIn("physical track", text)
            self.assertIn("桥", text)
            if flags:
                self.assertEqual(json.loads(text), shared_runs.analyze(data))
            else:
                for part in ("1 segment", "x, y", "start", "end", "added", "removed"):
                    self.assertIn(part, text)


if __name__ == "__main__":
    unittest.main()
