"""Offline checks for the Network merger. Run python3 -B tools/test_merge_nets.py."""

import io
import json
import math
import subprocess
import sys
import unittest
from contextlib import redirect_stderr, redirect_stdout
from copy import deepcopy
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).parent.parent))
from tools import merge_nets, odd_gaps, transfer_diff


def networks():
    left = {
        "name": "West",
        "stations": [
            {"id": "1", "name": "Park", "lon": 1, "lat": 2},
            {"id": "2", "name": "Central", "lon": 1.01, "lat": 2},
        ],
        "lines": [{"id": "1", "name": "Red", "color": "#ff0000", "paths": [["1", "2"]]}],
    }
    right = {
        "name": "East",
        "stations": [
            {"id": "3", "name": "Centre", "lon": 1.01, "lat": 2},
            {"id": "1", "name": "Park", "lon": 1.02, "lat": 2},
        ],
        "lines": [{"id": "1", "name": "Red", "color": "#ee0000", "paths": [["3", "1"]]}],
    }
    return left, right


class MergeTests(unittest.TestCase):
    def test_only_the_explicit_pair_creates_a_transfer(self):
        left, right = networks()
        merged = merge_nets.merge(left, right, [["2", "3"]])
        a, b = merged["id_map"]["left"], merged["id_map"]["right"]
        hub = a["stations"]["2"]
        self.assertEqual(hub, b["stations"]["3"])
        self.assertNotEqual(a["stations"]["1"], b["stations"]["1"])
        self.assertEqual(len(merged["stations"]), 3)
        self.assertNotEqual(a["lines"]["1"], b["lines"]["1"])
        self.assertEqual({line["id"]: line["paths"] for line in merged["lines"]}, {
            a["lines"]["1"]: [[a["stations"]["1"], hub]],
            b["lines"]["1"]: [[hub, b["stations"]["1"]]],
        })
        change, = transfer_diff.compare({"stations": [], "lines": []}, merged)["transfer_changes"]
        self.assertEqual(change["direct"]["added"], [hub])
        self.assertEqual(change["walking"]["added"], [])

    def test_no_pairs_even_with_identical_names_ids_and_coordinates(self):
        left, _ = networks()
        left["stations"].append({"id": "right:s:1", "name": "Park", "lon": 1, "lat": 2})
        left["lines"][0]["paths"].append(["1", "right:s:1"])
        merged = merge_nets.merge(left, left, [])
        self.assertEqual(len({s["id"] for s in merged["stations"]}), 6)
        self.assertEqual(len({line["id"] for line in merged["lines"]}), 2)
        self.assertEqual(transfer_diff.compare({"stations": [], "lines": []}, merged)["transfer_changes"], [])
        left["stations"].reverse()
        self.assertEqual(merge_nets.merge(left, left, [])["id_map"], merged["id_map"])

    def test_reverse_every_path_and_walk_through_the_source_tables(self):
        left, right = networks()
        left["stations"].append({"id": "x", "name": "Quay", "lon": 1, "lat": 2.01})
        loop = ["2", "1", "1", "x", "2"]
        left["lines"][0]["paths"] = [loop, [], ["x"], loop[::-1], loop]
        left["lines"].append({"id": "x", "name": "Rapid", "mode": "rail", "short": "R",
                              "color": "#ABC123", "paths": [["x", "2"], ["1", "x"]]})
        right["lines"][0]["paths"].extend([["1", "3", "1"], ["3", "1", "3"]])
        left["links"] = [["1", "2"], ["2", "2"], ["x", "1"]]
        right["links"] = [["3", "1"], ["1", "1"]]
        pairs = [["2", "3"]]
        original = deepcopy((left, right, pairs))
        merged = merge_nets.merge(left, right, pairs)
        self.assertEqual((left, right, pairs), original)
        lines = {line["id"]: line for line in merged["lines"]}
        self.assertEqual(len(lines), len(merged["lines"]))
        expected_links = []
        for side, source in (("left", left), ("right", right)):
            ids = merged["id_map"][side]
            old = {new: key for key, new in ids["stations"].items()}
            self.assertEqual(set(old.values()), {s["id"] for s in source["stations"]})
            for line in source["lines"]:
                result = lines.pop(ids["lines"][line["id"]])
                restored = [[old[key] for key in path] for path in result["paths"]]
                self.assertEqual(restored, line["paths"])
                self.assertEqual(result["short"], line.get("short", line["id"]))
                for field in ("color", "mode", "name"):
                    self.assertEqual(result.get(field), line.get(field))
            expected_links.extend([ids["stations"][a], ids["stations"][b]]
                                  for a, b in source["links"] if a != b)
        self.assertEqual(lines, {})
        self.assertEqual(merged["links"], expected_links)

    def test_walk_across_a_shared_station_does_not_create_through_service(self):
        left, right = networks()
        left["stations"].append({"id": "x", "name": "Quay", "lon": 1, "lat": 2.01})
        left["lines"].append({"id": "B", "name": "Blue", "color": "#0000ff", "paths": [["1", "x"]]})
        left["links"] = [["x", "2"], ["2", "2"]]
        merged = merge_nets.merge(left, right, [["2", "3"]])
        a, b = merged["id_map"]["left"], merged["id_map"]["right"]
        changes = transfer_diff.compare({"stations": [], "lines": []}, merged)["transfer_changes"]
        walk, = [c for c in changes if set(c["lines"]) == {a["lines"]["B"], b["lines"]["1"]}]
        self.assertEqual(walk["after"], {"direct": 0, "walking": 1})
        self.assertEqual(walk["walking"]["added"], [sorted([a["stations"]["x"], b["stations"]["3"]])])

    def test_translations_credits_left_coordinates_and_water(self):
        left, right = networks()
        left.update(names={"local": "市区"}, attribution="West survey")
        right.update(names={"en": "City"}, attribution="East survey")
        left["stations"][1]["names"] = {"en": "Central", "fr": "Centre"}
        right["stations"][0].update(names={"en": "Central", "zh": "中心"}, lat=2.0001)
        left["water"] = [{"kind": "river", "name": "Run", "width_m": 4,
                          "points": [[1, 2], [1.1, 2]]}]
        right["water"] = [{"kind": "area", "name": "Bay", "names": {"zh": "海湾"},
                           "rings": [[[1, 2], [1, 1], [2, 1]]], "extra": "tidal"}]
        original = deepcopy((left, right))
        merged = merge_nets.merge(left, right, [["2", "3"]])
        self.assertEqual((left, right), original)
        self.assertEqual(merged["name"], "West + East")
        self.assertEqual(merged["names"], {"local": "市区", "en": "City"})
        self.assertEqual(merged["attribution"], "West survey | East survey")
        self.assertEqual(merged["water"], left["water"] + right["water"])
        hub = merged["id_map"]["left"]["stations"]["2"]
        station, = [s for s in merged["stations"] if s["id"] == hub]
        self.assertEqual(station, {"id": hub, "name": "Central", "lon": 1.01, "lat": 2,
                                   "names": {"en": "Central", "fr": "Centre", "zh": "中心"}})
        right["attribution"] = left["attribution"]
        self.assertEqual(merge_nets.merge(left, right, [])["attribution"], left["attribution"])

    def test_two_pairs_with_swapped_ids_and_a_date_line_crossing(self):
        left, right = networks()
        left["stations"][0]["lon"] = 179.9999
        right["stations"][0]["lon"] = -179.9999
        right["stations"][1]["lon"] = 1.01
        pairs = [["2", "1"], ["1", "3"]]
        result = merge_nets.merge(left, right, pairs, tolerance_m=25)
        self.assertEqual(result, merge_nets.merge(left, right, pairs[::-1], tolerance_m=25))
        a, b = result["lines"]
        self.assertEqual(a["paths"], b["paths"])
        self.assertEqual(len(result["stations"]), 2)
        with self.assertRaisesRegex(ValueError, "tolerance"):
            merge_nets.merge(left, right, pairs, tolerance_m=20)

    def test_only_nonempty_titles_and_credits_need_separators(self):
        left, right = networks()
        left.update(name="", attribution=" ")
        right["attribution"] = "East survey"
        result = merge_nets.merge(left, right, [])
        self.assertEqual(result["name"], "East")
        self.assertEqual(result["attribution"], "East survey")

    def test_distance_threshold_is_inclusive_and_not_rounded_for_errors(self):
        left, right = networks()
        right["stations"][0]["lat"] = 2.0001
        pairs = [["2", "3"]]
        distance = odd_gaps.metres(left["stations"][1], right["stations"][0])
        result = merge_nets.merge(left, right, pairs, tolerance_m=distance)
        self.assertEqual(len(result["stations"]), 3)
        smaller = math.nextafter(distance, 0)
        with self.assertRaises(ValueError) as error:
            merge_nets.merge(left, right, pairs, tolerance_m=smaller)
        self.assertIn(str(distance), str(error.exception))
        self.assertIn(str(smaller), str(error.exception))

    def test_zero_and_invalid_tolerances(self):
        left, right = networks()
        pairs = [["2", "3"]]
        self.assertEqual(len(merge_nets.merge(left, right, pairs, tolerance_m=0)["stations"]), 3)
        for bad in (-1, True, "50", math.inf, math.nan):
            with self.subTest(bad=bad), self.assertRaisesRegex(ValueError, "tolerance"):
                merge_nets.merge(left, right, pairs, tolerance_m=bad)


class CommandTests(unittest.TestCase):
    def run_cli(self, left, right, pairs, *args):
        data = "".join(json.dumps(part, ensure_ascii=False) + "\n" for part in (left, right, pairs))
        process = subprocess.run(
            [sys.executable, "-B", "tools/merge_nets.py", "-", "-", "-", *args],
            input=data, capture_output=True, encoding="utf-8")
        return process.returncode, process.stdout, process.stderr

    def rejected(self, left, right, pairs, *messages, args=()):
        status, out, err = self.run_cli(left, right, pairs, *args)
        self.assertEqual(status, 2, err)
        self.assertEqual(out, "")
        self.assertNotIn("Traceback", err)
        for message in messages:
            self.assertIn(message, err)

    def test_file_arguments_and_bad_json(self):
        left, right = networks()
        files = {"west.json": json.dumps(left, indent=2), "east.json": json.dumps(right),
                 "pairs.json": '[["2", "3"]]'}
        with patch.object(Path, "read_text", lambda path, **kw: files[path.name]):
            out, err = io.StringIO(), io.StringIO()
            with redirect_stdout(out), redirect_stderr(err):
                self.assertEqual(merge_nets.main(list(files)), 0)
            self.assertEqual(err.getvalue(), "")
            self.assertEqual(json.loads(out.getvalue()), merge_nets.merge(left, right, [["2", "3"]]))
            files["pairs.json"] = "["
            out = io.StringIO()
            with redirect_stdout(out), redirect_stderr(err):
                self.assertEqual(merge_nets.main(list(files)), 2)
            self.assertEqual(out.getvalue(), "")
            self.assertIn("pairs.json", err.getvalue())

    def test_success_writes_one_complete_network(self):
        left, right = networks()
        right["stations"][0]["name"] = "中心"
        result = self.run_cli(left, right, [], "--tolerance-m", "0")
        status, out, err = result
        self.assertEqual((status, err), (0, ""))
        self.assertEqual(json.loads(out), merge_nets.merge(left, right, []))
        self.assertEqual(result, self.run_cli(left, right, []))

    def test_distance_and_translation_errors_name_both_sources(self):
        left, right = networks()
        pairs = [["2", "3"]]
        right["stations"][0]["lat"] = 2.0001
        self.rejected(left, right, pairs, "left.stations[1]", "right.stations[0]", "2.0001",
                      "tolerance", args=("--tolerance-m", "5"))
        left["stations"][1]["names"] = {"en": "Central"}
        right["stations"][0]["names"] = {"en": "Downtown"}
        self.rejected(left, right, pairs, "left.stations[1].names.en", "right.stations[0].names.en",
                      "Central", "Downtown")
        left["names"] = {"local": "A"}
        right["names"] = {"local": "B"}
        self.rejected(left, right, [], "left.names.local", "right.names.local")

    def test_alignment_is_one_to_one_in_both_directions(self):
        left, right = networks()
        for second, column in [(["2", "1"], 0), (["1", "3"], 1), (["2", "3"], 0)]:
            with self.subTest(second=second):
                self.rejected(left, right, [["2", "3"], second],
                              f"pairs[0][{column}]", f"pairs[1][{column}]")
        self.rejected(left, right, [["3", "1"]], "pairs[0][0]", "left", "3")
        self.rejected(left, right, [["1", "2"]], "pairs[0][1]", "right", "2")
        for invalid in ({}, [None], [["2"]], [["1", "2", "3"]], [["2", []]]):
            with self.subTest(invalid=invalid):
                self.rejected(left, right, invalid, "pairs")

    def test_duplicate_source_ids_report_both_rows(self):
        for table in ("stations", "lines"):
            left, right = networks()
            end = len(right[table])
            right[table].append(right[table][0])
            self.rejected(left, right, [], f"right.{table}[0].id", f"right.{table}[{end}].id")

    def test_references_cannot_resolve_in_the_other_source(self):
        left, right = networks()
        right["lines"][0]["paths"].append(["3", "2"])
        self.rejected(left, right, [["2", "3"]], "right.lines[0].paths[1][1]", "2")
        left, right = networks()
        left["links"] = [["2", "1"], ["3", "1"]]
        self.rejected(left, right, [], "left.links[1][0]", "3")
        left["links"] = [["1"]]
        self.rejected(left, right, [], "left.links[0]")

    def test_malformed_or_undrawable_input_never_prints_a_partial_result(self):
        left, right = networks()
        self.rejected(left, right, [], "tolerance", args=("--tolerance-m", "nan"))
        self.rejected(left, dict(right, name=None), [], "right.name")
        self.rejected(left, dict(right, water=[{"kind": "area", "name": "Bay", "rings": [[]]}]),
                      [], "right.water[0].rings[0]")
        for key, value in [("lat", True), ("lon", 181), ("names", {"en": None}), ("id", "\ufeff ")]:
            bad = deepcopy(right)
            bad["stations"][0][key] = value
            self.rejected(left, bad, [], f"right.stations[0].{key}")
        for key, value in [("color", "#fff"), ("mode", []), ("paths", [[], ["3", "3"]])]:
            bad = deepcopy(right)
            bad["lines"][0][key] = value
            self.rejected(left, bad, [], "right.lines")
        right["stations"].append({"id": "x", "name": "Quay", "lon": 1, "lat": 2})
        right["links"] = [["x", "1"]]
        self.rejected(left, right, [], "right.stations[2].id", "no service")


if __name__ == "__main__":
    unittest.main()
