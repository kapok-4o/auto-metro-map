"""Run from the repository root with python3 -B tools/test_bbox_slice.py."""

import io
import json
import subprocess
import sys
import unittest
from contextlib import redirect_stderr
from copy import deepcopy
from itertools import pairwise
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).parent.parent))
from tools import bbox_slice


def network(coords, *paths):
    return {
        "name": "Test",
        "stations": [{"id": key, "name": key, "lon": lon, "lat": lat}
                     for key, (lon, lat) in coords.items()],
        "lines": [{"id": "L", "name": "Local", "color": "#123456",
                   "paths": [list(path) for path in paths]}],
    }


def run_cli(data, *args):
    return subprocess.run(
        [sys.executable, "-B", "tools/bbox_slice.py", "-", "--bbox", *args],
        input=data, capture_output=True, encoding="utf-8")


class SliceTests(unittest.TestCase):
    def assert_tracks(self, source, sliced, inside):
        """Check each directed step at its original position, including multiplicity."""
        original = {line["id"]: line["paths"] for line in source["lines"]}
        expected = [(key, j, i) for key, paths in original.items()
                    for j, path in enumerate(paths) for i, (a, b) in enumerate(pairwise(path))
                    if a != b and a in inside and b in inside]
        actual = []
        served = set()
        sources = sliced["bbox_slice"]["sources"]
        self.assertEqual(set(sources), {line["id"] for line in sliced["lines"]})
        for line in sliced["lines"]:
            key = line["id"]
            self.assertTrue(line["paths"])
            self.assertEqual(len(line["paths"]), len(sources[key]))
            for run, origin in zip(line["paths"], sources[key]):
                self.assertGreater(len(set(run)), 1)
                served.update(run)
                j, i = origin["path_index"], origin["start_index"]
                path = original[key][j]
                for a, b in pairwise(run):
                    if i == len(path) - 1:
                        self.assertEqual(path[-1], path[0])
                        i = 0
                    self.assertEqual([a, b], path[i:i + 2])
                    if a != b:
                        actual.append((key, j, i))
                    i += 1
        self.assertCountEqual(actual, expected)
        self.assertEqual(sliced["stations"], [s for s in source["stations"] if s["id"] in served])

    def test_multiple_excursions_do_not_create_shortcuts(self):
        source = network({"a": (0, 0), "b": (1, 1), "x": (3, 1), "c": (1, 0),
                          "y": (1, -1), "d": (2, 1), "e": (2, 2)}, "abxcyde")
        result = run_cli(json.dumps(source), "0", "0", "2", "2")
        self.assertEqual(result.returncode, 0, result.stderr)
        sliced = json.loads(result.stdout)
        self.assertEqual(sliced["lines"][0]["paths"], [["a", "b"], ["d", "e"]])
        self.assertEqual([s["id"] for s in sliced["stations"]], list("abde"))
        self.assertEqual(sliced["bbox_slice"]["discarded"], [
            {"line_id": "L", "path_index": 0, "start_index": 3, "station_id": "c"},
        ])
        self.assert_tracks(source, sliced, "abcde")

    def test_loop_seams_and_open_paths(self):
        coords = {s: (i, 0) for i, s in enumerate("abcdefxy")}
        source = network(coords, "abxcdyefa", "axbca", "abxa", "axbya", "abcda",
                         "xabycdx", "axbyc", "aabb", "cc", "", "d")
        sliced = bbox_slice.slice_network(source, 0, -1, 5, 1)
        self.assertEqual(sliced["lines"][0]["paths"], [
            list(path) for path in ("efab", "cd", "bca", "ab", "abcda", "ab", "cd", "aabb")
        ])
        dropped = sliced["bbox_slice"]["discarded"]
        self.assertEqual([(d["path_index"], d["start_index"], d["station_id"]) for d in dropped], [
            (3, 0, "a"), (3, 2, "b"), (6, 0, "a"), (6, 2, "b"), (6, 4, "c"),
            (8, 0, "c"), (10, 0, "d"),
        ])
        self.assert_tracks(source, sliced, "abcdef")

    def test_branches_walks_credits_and_uncut_water(self):
        coords = {s: (0, i) for i, s in enumerate("abcdefxy")}
        source = network(coords, "abx", "abcy", "xda", "xbx")
        source["lines"][0].update(mode="rail", short="1")
        source["lines"].extend([
            {"id": "gone", "color": "#000000", "name": "Hill", "paths": [list("xey")]},
            {"id": "T", "color": "#00aa00", "name": "Tram", "paths": [list("ydc")]},
        ])
        source["stations"][0]["names"] = {"zh": "港口"}
        source.update(
            attribution="Local survey", names={"zh": "线网"}, source="survey-1",
            links=[["a", "c"], ["a", "x"], ["e", "a"], ["f", "b"], ["d", "b"]],
            water=[
                {"kind": "river", "name": "Stream", "width_m": 5, "points": [[0, 0], [5, 5]]},
                {"kind": "area", "name": "Lake", "rings": [[[6, 6], [7, 6], [7, 7]]]},
            ])
        before = deepcopy(source)
        sliced = bbox_slice.slice_network(source, 0, 0, 0, 5)
        self.assertEqual(source, before)
        self.assertEqual(sliced["lines"], [
            {**source["lines"][0], "paths": [list("ab"), list("abc"), list("da")]},
            {**source["lines"][2], "paths": [list("dc")]},
        ])
        self.assertEqual(sliced["links"], [["a", "c"], ["d", "b"]])
        for field in ("name", "names", "source", "attribution", "water"):
            self.assertEqual(sliced[field], source[field])
        report = sliced["bbox_slice"]
        self.assertEqual(report["water"], "unchanged")
        self.assertEqual([(d["line_id"], d["station_id"]) for d in report["discarded"]],
                         [("L", "b"), ("gone", "e")])
        self.assert_tracks(source, sliced, "abcdef")

    def test_date_line_and_all_four_inclusive_bounds(self):
        source = network({"a": (170, -10), "b": (180, 1), "x": (0, 0), "c": (-180, 1),
                          "d": (-170, 10), "y": (175, 10.01), "z": (-172, -10.01)},
                         "yabxcdz", "bc")
        sliced = bbox_slice.slice_network(source, 170, -10, -170, 10)
        self.assertEqual(sliced["lines"][0]["paths"], [list("ab"), list("cd"), list("bc")])
        self.assertEqual(sliced["bbox_slice"]["bbox"], [170, -10, -170, 10])
        self.assertNotIn("water", sliced)
        self.assert_tracks(source, sliced, "abcd")
        world = bbox_slice.slice_network(source, -180, -90, 180, 90)
        self.assertEqual(world["lines"], source["lines"])
        self.assert_tracks(source, world, "abcdxyz")

    def test_bad_references_and_fields_cannot_hide_outside_the_box(self):
        source = network({"a": (0, 0), "b": (1, 1), "x": (3, 3)}, "ab")
        line = source["lines"][0]
        for changes, message in [
            ({"lines": [dict(line, paths=[list("ab"), ["x", "missing"]])]}, "unknown station"),
            ({"links": [["x", "missing"]]}, "unknown station"),
            ({"links": [["x"]]}, "pair"),
            ({"lines": [line, line]}, "duplicate"),
            ({"stations": source["stations"] * 2}, "duplicate"),
            ({"stations": [*source["stations"], dict(id="other", name="", lon=True, lat=3)]}, "lon"),
            ({"lines": [dict(line, color="blue")]}, "color"),
            ({"water": [dict(kind="area", name="Lake", rings=[])]}, "ring"),
        ]:
            with self.subTest(changes=changes), self.assertRaisesRegex(ValueError, message):
                bbox_slice.slice_network({**source, **changes}, 0, 0, 1, 1)


class CommandTests(unittest.TestCase):
    def test_help_example(self):
        help_text = subprocess.run([sys.executable, "-B", "tools/bbox_slice.py", "--help"],
                                   check=True, capture_output=True, encoding="utf-8").stdout
        example = help_text.split("<<'JSON'\n")[1].split("\nJSON")[0]
        result = run_cli(example, "170", "-10", "-170", "10")
        self.assertEqual((result.returncode, result.stderr), (0, ""))
        self.assertEqual(json.loads(result.stdout)["lines"][0]["paths"], [["B", "C", "A"]])

    def test_walks_and_repeated_calls_do_not_count_as_track(self):
        source = network({"a": (0, 0), "b": (1, 1), "x": (3, 3)}, "axb", "aa")
        source["links"] = [["a", "b"]]
        result = run_cli(json.dumps(source), "0", "0", "1", "1")
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(result.stdout, "")
        self.assertIn("no track", result.stderr)
        self.assertIn('"station_id": "b"', result.stderr)
        self.assertNotIn("Traceback", result.stderr)

    def test_invalid_json_and_bounds(self):
        data = json.dumps(network({"a": (0, 0), "b": (1, 1)}, "ab"))
        for raw, bounds, message in [
            ("{", "0 0 1 1", "error"),
            (data, "0 2 1 1", "south"),
            (data, "-181 0 1 1", "west"),
            (data, "0 0 1 91", "north"),
            (data, "0 0 nan 1", "east"),
            (data, "0 0 1 inf", "north"),
        ]:
            with self.subTest(bounds=bounds):
                result = run_cli(raw, *bounds.split())
                self.assertNotEqual(result.returncode, 0)
                self.assertEqual(result.stdout, "")
                self.assertIn(message, result.stderr)
                self.assertNotIn("Traceback", result.stderr)

    def test_file_output_requires_a_new_file(self):
        source = network({"a": (0, 0), "b": (1, 1)}, "ab")
        source["name"] = "港口"
        data = json.dumps(source, ensure_ascii=False).encode("utf-8-sig")
        args = ["city.json", "--bbox", "0", "0", "1", "1", "-o"]
        with patch.object(Path, "read_bytes", return_value=data), patch.object(Path, "open", autospec=True) as create:
            bbox_slice.main([*args, "slice.json"])
            create.assert_called_once_with(Path("slice.json"), "xb")
            output = create.return_value.__enter__.return_value.write.call_args.args[0]
            self.assertEqual(json.loads(output), bbox_slice.slice_network(source, 0, 0, 1, 1))

            create.reset_mock()
            create.side_effect = FileExistsError("already exists")
            error = io.StringIO()
            with redirect_stderr(error), self.assertRaises(SystemExit) as stopped:
                bbox_slice.main([*args, "city.json"])
            self.assertNotEqual(stopped.exception.code, 0)
            create.assert_called_once_with(Path("city.json"), "xb")
            self.assertIn("already exists", error.getvalue())


if __name__ == "__main__":
    unittest.main()
