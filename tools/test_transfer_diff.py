import io
import json
import unittest
from contextlib import redirect_stderr, redirect_stdout
from copy import deepcopy
from pathlib import Path
from unittest.mock import patch

if __package__:
    from . import transfer_diff
else:
    import transfer_diff


def network(stations, **routes):
    return {
        "name": "Test",
        "stations": [
            {"id": key, "name": key, "lon": i, "lat": 0}
            for i, key in enumerate(stations)
        ],
        "lines": [
            {"id": key, "name": key, "color": "#112233", "paths": paths}
            for key, paths in routes.items()
        ],
    }


class TransferDiffTests(unittest.TestCase):
    def test_last_shared_stop_lost_but_existing_walk_remains(self):
        before = network("abcd", red=[["a", "b"]], blue=[["b", "c", "d"]])
        after = network("abcd", red=[["a", "b"]], blue=[["c", "d"]])
        before["links"] = [["a", "d"]]
        after["links"] = [["d", "a"], ["a", "d"]]
        self.assertEqual(transfer_diff.compare(before, after), {
            "transfer_changes": [{
                "lines": ["blue", "red"],
                "before": {"direct": 1, "walking": 1},
                "after": {"direct": 0, "walking": 1},
                "direct": {"added": [], "removed": ["b"]},
                "walking": {"added": [], "removed": []},
                "transition": "walking_only",
            }],
        })

    def test_shared_track_changes_stops_without_losing_the_transfer(self):
        trunk = [list("abcde")]
        before = network("abcdef", red=trunk, blue=[list("abcf")])
        after = network("abcdef", red=trunk, blue=[list("bcdf")])
        change, = transfer_diff.compare(before, after)["transfer_changes"]
        self.assertEqual(change["direct"], {"added": ["d"], "removed": ["a"]})
        self.assertEqual(change["before"], {"direct": 3, "walking": 0})
        self.assertEqual(change["after"], change["before"])
        self.assertIsNone(change["transition"])

        withdrawn = network("abcdef", red=trunk)
        change, = transfer_diff.compare(after, withdrawn)["transfer_changes"]
        self.assertEqual(change["direct"]["removed"], ["b", "c", "d"])
        self.assertEqual(change["transition"], "last_lost")

    def test_three_lines_at_one_stop_with_a_loop_and_branches(self):
        before = network("abcd", z=[["a", "b"]])
        after = network("abcd", z=[["a", "b", "a"]], m=[["c", "a"], ["a", "c"]],
                        k=[["d", "a"]])
        changes = transfer_diff.compare(before, after)["transfer_changes"]
        self.assertEqual([c["lines"] for c in changes], [["k", "m"], ["k", "z"], ["m", "z"]])
        for change in changes:
            self.assertEqual(change["direct"], {"added": ["a"], "removed": []})
            self.assertEqual(change["transition"], "first_direct")

    def test_one_link_connects_only_lines_on_opposite_ends(self):
        before = network("abcdef", a=[["a", "e"]], b=[["b", "e"]],
                         c=[["c", "f"]], d=[["d", "f"]])
        after = dict(before, links=[["f", "e"], ["e", "f"], ["e", "e"], ["f", "e"]])
        changes = transfer_diff.compare(before, after)["transfer_changes"]
        self.assertEqual([c["lines"] for c in changes],
                         [["a", "c"], ["a", "d"], ["b", "c"], ["b", "d"]])
        for change in changes:
            self.assertEqual(change["walking"], {"added": [["e", "f"]], "removed": []})
            self.assertEqual(change["after"], {"direct": 0, "walking": 1})
            self.assertIsNone(change["transition"])

    def test_both_lines_at_both_ends_still_give_one_walk_per_link(self):
        routes = [list("abc")]
        base = network("abc", r=routes, s=routes)
        before = dict(base, links=[["b", "c"], ["a", "c"]])
        after = dict(base, links=[["c", "a"], ["a", "b"], ["b", "a"]])
        change, = transfer_diff.compare(before, after)["transfer_changes"]
        self.assertEqual(change["lines"], ["r", "s"])
        self.assertEqual(change["walking"], {"added": [["a", "b"]], "removed": [["b", "c"]]})
        self.assertEqual(change["after"], {"direct": 3, "walking": 2})
        self.assertIsNone(change["transition"])

    def test_no_same_line_transfer_or_two_link_shortcut_between_namesakes(self):
        base = network("abcdefg", r=[["a", "b"]], s=[["c", "d"]], t=[["e", "f"]])
        for station in base["stations"]:
            station["name"] = "Central"
        linked = dict(base, links=[["a", "b"], ["b", "e"], ["e", "c"], ["g", "d"]])
        changes = transfer_diff.compare(base, linked)["transfer_changes"]
        self.assertEqual([c["lines"] for c in changes], [["r", "t"], ["s", "t"]])
        self.assertEqual([c["walking"]["added"] for c in changes], [[["b", "e"]], [["c", "e"]]])
        for change in changes:
            self.assertEqual(change["after"]["direct"], 0)

    def test_unchanged_link_moves_to_a_different_line_pair(self):
        before = network("abcde", a=[["a", "b"]], b=[["c", "d"]])
        before["links"] = [["a", "c"]]
        after = network("abcde", a=[["a", "b"]], c=[["c", "e"]])
        after["links"] = before["links"]
        lost, gained = transfer_diff.compare(before, after)["transfer_changes"]
        self.assertEqual(lost["lines"], ["a", "b"])
        self.assertEqual(lost["walking"]["removed"], [["a", "c"]])
        self.assertEqual(lost["transition"], "last_lost")
        self.assertEqual(gained["lines"], ["a", "c"])
        self.assertEqual(gained["walking"]["added"], [["a", "c"]])

    def test_invalid_tables_and_links_are_rejected(self):
        base = network("ab", red=[["a", "b"]])
        for table in ("stations", "lines"):
            duplicate = base[table] + [base[table][0]]
            with self.assertRaisesRegex(ValueError, rf"before\.{table}\[\d+\]\.id.*duplicate"):
                transfer_diff.compare(dict(base, **{table: duplicate}), base)
        for bad in (["b"], ["a", "a", "b"], "ab"):
            with self.assertRaisesRegex(ValueError, r"after\.links\[0\]"):
                transfer_diff.compare(base, dict(base, links=[bad]))


class TransferCliTests(unittest.TestCase):
    def setUp(self):
        self.before = network("abcdef", A=[["a", "b"]], B=[["b", "c"]], C=[["d", "e"]])
        self.before["links"] = [["a", "d"], ["e", "c"]]
        self.after = network("abcdef", A=[["a", "b"], ["b", "d"]], B=[["c", "f"]],
                             C=[["d", "e"]])
        self.after["links"] = [["f", "b"]]

    def run_cli(self, before, after, *flags):
        inputs = {Path("old.json"): before, Path("new.json"): after}

        def read(path, encoding):
            return json.dumps(inputs[path], ensure_ascii=False)

        stdout, stderr = io.StringIO(), io.StringIO()
        with patch.object(Path, "read_text", read), redirect_stdout(stdout), redirect_stderr(stderr):
            code = transfer_diff.main(["old.json", "new.json", *flags])
        return code, stdout.getvalue(), stderr.getvalue()

    def test_text_and_json_show_all_details_and_transitions(self):
        code, output, error = self.run_cli(self.before, self.after, "--json")
        self.assertEqual((code, error), (0, ""))
        report = json.loads(output)
        self.assertEqual(report, transfer_diff.compare(self.before, self.after))
        self.assertEqual([c["transition"] for c in report["transfer_changes"]],
                         ["walking_only", "first_direct", "last_lost"])
        code, text, error = self.run_cli(self.before, self.after)
        self.assertEqual((code, error), (0, ""))
        self.assertEqual(text, transfer_diff.format_text(report) + "\n")
        self.assertEqual(text, """Lines 'A' / 'B' (direct 1 -> 0, walking 0 -> 1)
  Walking only
  Direct removed: 'b'
  Walking added: 'b' -- 'f'
Lines 'A' / 'C' (direct 0 -> 1, walking 1 -> 0)
  First direct transfer
  Direct added: 'd'
  Walking removed: 'a' -- 'd'
Lines 'B' / 'C' (direct 0 -> 0, walking 1 -> 0)
  Last transfer lost
  Walking removed: 'c' -- 'e'
""")

    def test_reordering_and_renaming_do_not_affect_either_output(self):
        old, new = deepcopy(self.before), deepcopy(self.after)
        for data in (old, new):
            data["stations"].reverse()
            data["lines"].reverse()
            for station in data["stations"]:
                station["name"] = "桥"
            for line in data["lines"]:
                line["paths"].reverse()
                for path in line["paths"]:
                    path.reverse()
            data["links"] = [link[::-1] for link in reversed(data["links"])]
        for flags in ([], ["--json"]):
            self.assertEqual(self.run_cli(old, new, *flags),
                             self.run_cli(self.before, self.after, *flags))
        self.assertEqual(self.run_cli(self.before, old), (0, "No transfer changes.\n", ""))
        self.assertEqual(transfer_diff.compare(self.after, new), {"transfer_changes": []})

    def test_unknown_ids_report_the_side_and_original_indices_without_partial_output(self):
        self.before["links"][1][0] = "missing"
        self.after["lines"][0]["paths"][1][1] = "gone"
        valid = network("ab", red=[["a", "b"]])
        for old, new, location, key in (
            (self.before, valid, "before.links[1][0]", "missing"),
            (valid, self.after, "after.lines[0].paths[1][1]", "gone"),
        ):
            for flags in ([], ["--json"]):
                code, output, error = self.run_cli(old, new, *flags)
                self.assertEqual((code, output), (2, ""))
                self.assertIn(location, error)
                self.assertIn(key, error)


if __name__ == "__main__":
    unittest.main()
