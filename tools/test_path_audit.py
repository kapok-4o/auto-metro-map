import io
import json
import sys
import unittest
from collections import defaultdict
from contextlib import redirect_stderr, redirect_stdout
from copy import deepcopy
from itertools import product
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).parent.parent))
from tools import path_audit


def network(**lines):
    stations = sorted({stop for paths in lines.values() for path in paths for stop in path})
    return {
        "name": "Test",
        "stations": [
            {"id": key, "name": key, "lon": i, "lat": 0}
            for i, key in enumerate(stations)
        ],
        "lines": [
            {"id": line, "name": line, "color": "#abcdef",
             "paths": [list(path) for path in paths]}
            for line, paths in lines.items()
        ]
    }


def enumerate_matches(paths):
    """Walk one edge at a time from every stop, collecting all possible trips."""
    priority = ["duplicate", "reverse", "rotation", "subpath"]
    for i, ref in enumerate(paths):
        closed = ref[0] == ref[-1]
        count = len(ref) - 1 if closed else len(ref)
        trips = defaultdict(list)
        for start, step in product(range(count), (-1, 1)):
            direction = "forward" if step == 1 else "reverse"
            calls = [ref[start]]
            for distance in range(1, len(ref)):
                position = start + step * distance
                if not closed and not 0 <= position < count:
                    break
                calls.append(ref[position % count])
                if len(calls) < len(ref):
                    reason = "subpath"
                elif step == 1 and start == 0:
                    reason = "duplicate"
                elif step == -1 and start == (len(ref) - 1) % count:
                    reason = "reverse"
                else:
                    reason = "rotation"
                trips[tuple(calls)].append((priority.index(reason), direction, start))

        for j, path in enumerate(paths):
            if len(path) == len(ref) and j <= i:
                continue
            if path in trips:
                rank, direction, offset = min(trips[path])
                yield i, j, priority[rank], direction, offset


class PathAuditTests(unittest.TestCase):
    def test_turnbacks_with_the_same_edges_in_different_order(self):
        data = network(red=["ABACAD", "ACABAD", "DACABA"])
        self.assertEqual(path_audit.audit(data), [{
            "line": "red", "reference": 0, "path": 2,
            "reason": "reverse", "direction": "reverse", "offset": 5,
        }])

    def test_shared_section_is_a_match_only_for_the_whole_short_trip(self):
        data = network(red=["ABCD", "XBCY", "BC"], blue=["ABCD"], green=["BC"])
        original = deepcopy(data)
        self.assertEqual(path_audit.audit(data), [
            {"line": "red", "reference": i, "path": 2,
             "reason": "subpath", "direction": "forward", "offset": 1}
            for i in (0, 1)
        ])
        self.assertEqual(data, original)

    def test_original_indices_and_reverse_start_when_shorter_path_comes_first(self):
        data = network(red=["", "D", "DC", "ABCDE"])
        self.assertEqual(path_audit.audit(data), [{
            "line": "red", "reference": 3, "path": 2,
            "reason": "subpath", "direction": "reverse", "offset": 3,
        }])

    def test_no_open_wrap_skip_or_removed_visit(self):
        data = network(wrap=["ABCD", "DAB"], shift=["ABCD", "BCDA"],
                       express=["ABCDE", "ACE"], repeated=["XABBCD", "ABC"],
                       return_trip=["ABACD", "ABCD"])
        self.assertEqual(path_audit.audit(data), [])

    def test_both_loop_directions_and_subpaths_across_the_first_stop(self):
        cases = [
            ("AEDCBA", "reverse", "reverse", 0),
            ("CDEABC", "rotation", "forward", 2),
            ("CBAEDC", "rotation", "reverse", 2),
            ("DEABC", "subpath", "forward", 3),
            ("BAEDC", "subpath", "reverse", 1),
        ]
        for trip, reason, direction, offset in cases:
            with self.subTest(trip=trip):
                data = network(loop=["ABCDEA", trip])
                self.assertEqual(path_audit.audit(data), [{
                    "line": "loop", "reference": 0, "path": 1,
                    "reason": reason, "direction": direction, "offset": offset,
                }])

    def test_no_extra_lap_or_double_counting_the_closure(self):
        data = network(laps=["ABCA", "BCABC"], seam=["ABCDEA", "EAAB"])
        self.assertEqual(path_audit.audit(data), [])

    def test_priority_and_offsets_with_multiple_matches(self):
        data = network(palindrome=["ABABA", "ABABA"], both=["ABACA", "ACABA"],
                       periodic=["ABABA", "BABAB"], visits=["BABABX", "AB"])
        self.assertEqual([
            (m["line"], m["reason"], m["direction"], m["offset"])
            for m in path_audit.audit(data)
        ], [
            ("palindrome", "duplicate", "forward", 0),
            ("both", "reverse", "reverse", 0),
            ("periodic", "rotation", "forward", 1),
            ("visits", "subpath", "forward", 1),
        ])

    def test_all_small_trips_against_independent_walks(self):
        paths = [p for size in range(2, 6) for p in product("ABC", repeat=size)]
        paths += [tuple("ABCA"), tuple("ABCA"), tuple("ABB")]
        matches = path_audit.audit(network(line=paths))
        actual = [(m["reference"], m["path"], m["reason"], m["direction"], m["offset"])
                  for m in matches]
        self.assertCountEqual(actual, enumerate_matches(paths))

    def run_cli(self, contents, *flags):
        out, err = io.StringIO(), io.StringIO()
        with patch.object(Path, "read_text", return_value=contents):
            with redirect_stdout(out), redirect_stderr(err):
                status = path_audit.main(["sample.json", *flags])
        return status, out.getvalue(), err.getvalue()

    def test_cli_reports_evidence_and_warns_about_short_turns(self):
        data = network(环线=[["桥北", "南", "桥北", "东"], ["南", "桥北"]])
        contents = json.dumps(data)
        status, out, err = self.run_cli(contents)
        self.assertEqual((status, err), (0, ""))
        for text in ("环线", "paths[0]", "paths[1]", "subpath", "forward",
                     "offset 1", "short-turn"):
            self.assertIn(text, out)
        status, out, err = self.run_cli(contents, "--json")
        self.assertEqual((status, err), (0, ""))
        report = json.loads(out)
        self.assertEqual(report["matches"], path_audit.audit(data))
        self.assertIn("short-turn", report["note"])

    def test_cli_rejects_malformed_paths_without_partial_output(self):
        data = network(red=["AB", "BA"], blue=["CD"])
        data["lines"][1]["paths"][0][1] = None
        status, out, err = self.run_cli(json.dumps(data), "--json")
        self.assertEqual((status, out), (2, ""))
        self.assertIn("lines[1].paths[0][1]", err)


if __name__ == "__main__":
    unittest.main()
