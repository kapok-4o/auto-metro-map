import io
import json
import sys
import unittest
from contextlib import redirect_stderr, redirect_stdout
from copy import deepcopy
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).parent.parent))
from tools import service_diff


def network(stations, **lines):
    return {
        "name": "Test",
        "stations": [
            {"id": key, "name": key.upper(), "lon": i, "lat": 0}
            for i, key in enumerate(stations)
        ],
        "lines": [
            {"id": key, "name": key.upper(), "color": "#123456", "paths": paths}
            for key, paths in lines.items()
        ],
    }


class ServiceDiffTests(unittest.TestCase):
    def test_withdraw_one_of_two_lines_on_shared_track(self):
        before = network("abc", red=[["a", "b", "c"]], blue=[["a", "b"]])
        after = network("abc", red=[["a", "b", "c"]])
        report = service_diff.compare(before, after)
        self.assertEqual(report["lines"]["removed"], [{"id": "blue", "name": "BLUE"}])
        self.assertEqual(report["stations"]["removed"], [])
        self.assertEqual(report["service_changes"], [{
            "id": "blue",
            "stops": {"added": [], "removed": ["a", "b"]},
            "segments": {"added": [], "removed": [["a", "b"]]},
        }])

    def test_branch_bypasses_a_stop_still_on_the_trunk(self):
        before = network("abcd", r=[["a", "b", "c"], ["a", "b", "d"]])
        after = network("abcd", r=[["a", "d"], ["a", "b", "c"]])
        report = service_diff.compare(before, after)
        self.assertEqual(report["service_changes"], [{
            "id": "r",
            "stops": {"added": [], "removed": []},
            "segments": {"added": [["a", "d"]], "removed": [["b", "d"]]},
        }])
        self.assertEqual(report["path_changes"], [])

    def test_single_direction_reversal_and_duplicate_trips(self):
        before = network("abc", r=[["a", "b", "c"]])
        reverse = network("abc", r=[["c", "b", "a"], ["c", "b", "a"]])
        both = network("abc", r=[["c", "b", "a"], ["a", "b", "c"]])
        unchanged = service_diff.compare(before, before)
        self.assertEqual(service_diff.compare(before, reverse), unchanged)
        self.assertEqual(service_diff.compare(before, both), unchanged)
        report = service_diff.compare(before, reverse, directed=True)
        self.assertEqual(report["service_changes"][0]["segments"], {
            "added": [["b", "a"], ["c", "b"]],
            "removed": [["a", "b"], ["b", "c"]],
        })

    def test_split_preserves_segments_but_loses_through_service(self):
        before = network("abcd", r=[["a", "b", "c", "d"], ["a", "d"]])
        after = network("abcd", r=[["c", "d"], ["a", "d"], ["a", "b", "c"]])
        for directed in (False, True):
            report = service_diff.compare(before, after, directed=directed)
            self.assertEqual(report["service_changes"], [])
            self.assertEqual(report["path_changes"], [{
                "id": "r",
                "added": [["a", "b", "c"], ["c", "d"]],
                "removed": [["a", "b", "c", "d"]],
            }])

    def test_only_explicit_closure_adds_the_last_segment(self):
        before = network("abc", r=[["a", "b", "c"]])
        after = network("abc", r=[["a", "b", "c", "a"]])
        for directed, pair in [(False, ["a", "c"]), (True, ["c", "a"])]:
            report = service_diff.compare(before, after, directed=directed)
            self.assertEqual(report["service_changes"][0]["segments"],
                             {"added": [pair], "removed": []})

    def test_loop_rotation_with_repeated_visits_and_direction(self):
        loop = ["a", "c", "d", "a", "b", "a"]
        before = network("abcd", r=[loop])
        rotated = network("abcd", r=[["a", "b", "a", "c", "d", "a"], loop])
        reverse = network("abcd", r=[loop[::-1]])
        for directed in (False, True):
            self.assertEqual(service_diff.compare(before, rotated, directed=directed),
                             service_diff.compare(before, before, directed=directed))
        self.assertEqual(service_diff.compare(before, reverse),
                         service_diff.compare(before, before))
        changed = service_diff.compare(before, reverse, directed=True)
        self.assertEqual(changed["service_changes"][0]["segments"]["removed"],
                         [["a", "c"], ["c", "d"], ["d", "a"]])
        split = network("abcd", r=[["a", "c", "d", "a"], ["a", "b", "a"]])
        report = service_diff.compare(before, split)
        self.assertEqual(report["service_changes"], [])
        self.assertEqual(report["path_changes"][0]["removed"],
                         [["a", "b", "a", "c", "d", "a"]])

    def test_no_self_loops_or_connections_across_paths_or_walking_links(self):
        before = network("abcde", r=[["a", "b"], ["c", "d"]])
        after = network("abcde", r=[[], ["a", "a", "b"], ["e"], ["c", "d"]])
        after["links"] = [["b", "c"]]
        report = service_diff.compare(before, after)
        self.assertEqual(report["service_changes"], [{
            "id": "r",
            "stops": {"added": ["e"], "removed": []},
            "segments": {"added": [], "removed": []},
        }])
        self.assertEqual(report["path_changes"], [])

    def test_station_and_line_tables_are_matched_by_id(self):
        before = network("zba", r=[["z", "b", "a"]], old=[["b", "a"]])
        after = network("cba", r=[["c", "a"]], new=[["c", "b"]])
        after["stations"][1]["name"] = "桥"
        after["lines"][0]["name"] = "Rapid"
        report = service_diff.compare(before, after)
        self.assertEqual(report["stations"], {
            "added": [{"id": "c", "name": "C"}],
            "removed": [{"id": "z", "name": "Z"}],
            "renamed": [{"id": "b", "before": "B", "after": "桥"}],
        })
        self.assertEqual(report["lines"], {
            "added": [{"id": "new", "name": "NEW"}],
            "removed": [{"id": "old", "name": "OLD"}],
            "renamed": [{"id": "r", "before": "R", "after": "Rapid"}],
        })
        changes = report["service_changes"]
        self.assertEqual([line["id"] for line in changes], ["new", "old", "r"])
        self.assertEqual(changes[0]["segments"]["added"], [["b", "c"]])
        self.assertEqual(changes[2]["stops"], {"added": ["c"], "removed": ["b", "z"]})

    def test_reordering_and_map_edits_do_not_affect_either_output(self):
        before = network("abcd", z=[["c", "d"]], a=[["a", "c"], ["b", "d"]])
        after = deepcopy(before)
        after["name"] = "Another map"
        after["lines"][0]["color"] = "#abcdef"
        after["stations"][0]["lon"] = 1.25
        after["lines"][1]["paths"].reverse()
        after["stations"].reverse()
        after["lines"].reverse()
        self.assertEqual(service_diff.compare(before, after), service_diff.compare(before, before))
        other = network("cd", x=[["c", "d"]])
        for flags in ([], ["--json"]):
            self.assertEqual(self.run_cli(other, before, *flags), self.run_cli(other, after, *flags))

    def run_cli(self, before, after, *flags):
        out, err = io.StringIO(), io.StringIO()
        files = {"old.json": json.dumps(before), "new.json": json.dumps(after)}
        with patch.object(Path, "read_text", lambda path, **kw: files[path.name]):
            with redirect_stdout(out), redirect_stderr(err):
                status = service_diff.main(["old.json", "new.json", *flags])
        return status, out.getvalue(), err.getvalue()

    def test_cli_shows_service_and_path_changes_in_both_formats(self):
        before = network("abc", x=[["a", "b"]], y=[["a", "b", "c"]])
        after = network("abc", x=[["b", "a"]], y=[["a", "b"], ["b", "c"]])
        after["stations"][0]["name"] = "桥"
        status, out, err = self.run_cli(before, after, "--directed", "--json")
        self.assertEqual((status, err), (0, ""))
        self.assertEqual(json.loads(out), service_diff.compare(before, after, directed=True))
        status, out, err = self.run_cli(before, after, "--directed")
        self.assertEqual((status, err), (0, ""))
        for part in ("桥", "x", "y", "b -> a", "a -> b -> c", "unchanged segments"):
            self.assertIn(part, out)

    def test_bad_references_have_input_and_exact_indices(self):
        valid = network("ab", r=[["a", "b"]])
        invalid = network("ab", r=[["a", "b"], ["a", "missing"]])
        status, out, err = self.run_cli(valid, invalid, "--json")
        self.assertNotEqual(status, 0)
        self.assertEqual(out, "")
        self.assertIn("after.lines[0].paths[1][1]", err)
        self.assertIn("missing", err)
        invalid = dict(valid, links=[["gone", "b"]])
        with self.assertRaisesRegex(ValueError, r"before\.links\[0\]\[0\].*gone"):
            service_diff.compare(invalid, valid)

    def test_duplicate_ids_cannot_overwrite_a_record(self):
        for table in ("stations", "lines"):
            bad = network("ab", r=[["a", "b"]])
            bad[table].append(bad[table][0])
            with self.assertRaisesRegex(ValueError, rf"before\.{table}\[\d+\]\.id.*duplicate"):
                service_diff.compare(bad, bad)


if __name__ == "__main__":
    unittest.main()
