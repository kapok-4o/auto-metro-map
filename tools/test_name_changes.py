import io
import json
import unittest
from contextlib import redirect_stderr, redirect_stdout
from copy import deepcopy
from pathlib import Path
from unittest.mock import patch

if __package__:
    from . import name_changes
else:
    import name_changes


def drawing(ids, *labels):
    return {
        "name": "Test", "attribution": "", "lines": [], "tracks": [],
        "stations": [{"id": key, "at": [0, 0], "lines": []} for key in ids],
        "labels": list(labels),
    }


def label(key, *text, **fields):
    return {
        "station": key, "text": list(text), "at": [1, 0],
        "angle": 0, "anchor": "start", **fields,
    }


class NameChangesTests(unittest.TestCase):
    def check_changes(self, before, after, expected):
        rows = name_changes.compare(before, after)
        self.assertEqual([(r["station"], r["changes"]) for r in rows], expected)
        return rows

    def test_same_coverage_different_stations(self):
        before = drawing("abcd", label("a", "公园"), label("c", "公园"))
        after = drawing("dcba", label("c", "公园"), label("b", "公园"))
        rows = self.check_changes(before, after, [
            ("a", ["label_lost"]),
            ("b", ["label_restored"]),
        ])
        self.assertEqual(rows[0]["after"], [])
        self.assertEqual(rows[1]["before"], [])
        self.assertEqual(rows[0]["before"][0]["text"], ["公园"])
        self.assertEqual(rows[1]["after"][0]["text"], ["公园"])

    def test_added_and_removed_stations_with_and_without_labels(self):
        before = drawing("axy", label("x", "Pier"))
        after = drawing("bca", label("b", "Pier"))
        rows = self.check_changes(before, after, [
            ("b", ["station_added"]), ("c", ["station_added"]),
            ("x", ["station_removed"]), ("y", ["station_removed"]),
        ])
        self.assertIsNone(rows[1]["before"])
        self.assertEqual(rows[1]["after"], [])
        self.assertEqual(rows[3]["before"], [])
        self.assertIsNone(rows[3]["after"])

    def test_swapping_names_is_two_renames(self):
        before = drawing("ab", label("a", "North"), label("b", "South"))
        after = drawing("ba", label("b", "North"), label("a", "South"))
        rows = self.check_changes(before, after, [("a", ["renamed"]), ("b", ["renamed"])])
        self.assertEqual([(r["before"][0]["text"], r["after"][0]["text"]) for r in rows], [
            (["North"], ["South"]), (["South"], ["North"]),
        ])

    def test_wrapping_whitespace_and_translation(self):
        before = drawing("abcd", label("a", " East\u3000Bay "), label("b", "西站"),
                         label("c", "西站", "West"), label("d", "北 京"))
        after = drawing("abcd", label("a", "East", "Bay"), label("b", "西站", "West", bilingual=True),
                        label("c", "西站", "West", bilingual=True), label("d", "北京"))
        rows = self.check_changes(before, after, [
            ("a", ["reflowed"]), ("b", ["renamed", "bilingual"]),
            ("c", ["bilingual"]), ("d", ["reflowed"]),
        ])
        self.assertEqual(rows[0]["before"][0]["text"], [" East\u3000Bay "])
        self.assertEqual(rows[0]["after"][0]["text"], ["East", "Bay"])
        self.assertEqual(rows[1]["after"][0]["text"], ["西站", "West"])

    def test_translation_whole_turns_and_defaults(self):
        before = drawing("ab", label("a", "A", at=[0.3, -0.2], angle=-45), label("b", "B"))
        after = deepcopy(before)
        for row in after["stations"] + after["labels"]:
            x, y = row["at"]
            row["at"] = [x + 109, y - 30]
        after["labels"][0].update(angle=315, font_scale=1.0, bilingual=False)
        after["labels"][1].update(angle=-720, font_scale=None)
        self.check_changes(before, after, [])

    def test_position_relative_to_own_station_and_simultaneous_edits(self):
        before = drawing("abcde", *(label(k, k) for k in "abcde"))
        after = deepcopy(before)
        after["stations"][0]["at"] = [0, 2]  # Only the station moved.
        after["labels"][1]["at"] = [0, 0]
        after["labels"][2]["anchor"] = "middle"
        after["labels"][3]["angle"] = -45
        after["labels"][4].update(text=["E"], anchor="end", angle=90, font_scale=1.25, at=[3, 2])
        rows = self.check_changes(before, after, [
            ("a", ["moved"]), ("b", ["moved"]), ("c", ["anchor"]), ("d", ["angle"]),
            ("e", ["renamed", "anchor", "font_scale", "angle", "moved"]),
        ])
        self.assertEqual(rows[0]["after"][0]["offset"], [1, -2])
        self.assertEqual(rows[4]["before"][0]["font_scale"], 1)
        self.assertEqual(rows[4]["after"][0], {
            "text": ["E"], "bilingual": False, "anchor": "end", "angle": 90,
            "font_scale": 1.25, "offset": [3, 2],
        })

    def test_duplicates_are_ambiguous_even_for_identical_labels(self):
        before = drawing("abc", label("a", "West"), label("a", "East"), label("c", "Hill"))
        after = drawing("abc", label("a", "West"), label("b", "X"), label("b", "X"))
        rows = self.check_changes(before, after, [
            ("a", ["ambiguous"]), ("b", ["ambiguous"]), ("c", ["label_lost"]),
        ])
        self.assertEqual([l["text"] for l in rows[0]["before"]], [["East"], ["West"]])
        self.assertEqual(len(rows[1]["after"]), 2)

    def run_cli(self, before, after, *flags):
        files = {"old.json": json.dumps(before), "new.json": json.dumps(after)}
        out, err = io.StringIO(), io.StringIO()
        with patch.object(Path, "read_text", lambda path, encoding: files[path.name]):
            with redirect_stdout(out), redirect_stderr(err):
                status = name_changes.main(["old.json", "new.json", *flags])
        return status, out.getvalue(), err.getvalue()

    def test_table_and_json_are_stable_under_both_table_orders(self):
        before = drawing("cba", label("a", "南\t站"), label("c", "Two"), label("c", "One"))
        after = drawing("bac", label("b", "桥"), label("a", "南", "站"))
        before["stations"][2]["at"] = [2, 5]  # a has the same offset in both maps.
        after["stations"][1]["at"] = [2, 5]
        shuffled = deepcopy((before, after))
        shuffled[0]["stations"].reverse()
        shuffled[0]["labels"].reverse()
        shuffled[1]["stations"].append(shuffled[1]["stations"].pop(0))
        shuffled[1]["labels"].reverse()
        for flags in ([], ["--json"]):
            status, out, err = self.run_cli(before, after, *flags)
            self.assertEqual((status, err), (0, ""))
            self.assertEqual(self.run_cli(*shuffled, *flags), (status, out, err))
            if flags:
                self.assertEqual(json.loads(out), name_changes.compare(before, after))
            else:
                lines = [line.split("\t") for line in out.splitlines()]
                self.assertEqual(lines[0], ["station", "changes", "before", "after"])
                self.assertTrue(all(len(line) == 4 for line in lines))
                self.assertEqual([line[1] for line in lines[1:]], ["reflowed", "label_restored", "ambiguous"])
                self.assertIn(r'["南\t站"]', lines[1][2])
                self.assertIn('["南", "站"]', lines[1][3])
                self.assertIn("桥", lines[2][3])

    def test_invalid_ids_and_bad_coordinates_do_not_produce_partial_reports(self):
        valid = drawing("a")
        overflow = drawing("a", label("a", "A", at=[1e308, 0]))
        overflow["stations"][0]["at"] = [-1e308, 0]
        for invalid, message in [
            (drawing("aa"), "duplicate station ID"),
            (drawing("a", label("x", "X")), "unknown station"),
            (drawing("a", label("a", "A", at=[True, 0])), "expected a finite number"),
            (overflow, "offset"),
        ]:
            status, out, err = self.run_cli(valid, invalid, "--json")
            self.assertNotEqual(status, 0)
            self.assertEqual(out, "")
            self.assertIn("after.", err)
            self.assertIn(message, err)


if __name__ == "__main__":
    unittest.main()
