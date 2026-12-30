import json
import math
import subprocess
import sys
import unittest
from pathlib import Path


def network(*lines):
    ids = sorted({s for _, _, paths in lines for path in paths for s in path})
    return {
        "name": "Test network",
        "stations": [
            {"id": s, "name": s, "lon": i, "lat": 0} for i, s in enumerate(ids)
        ],
        "lines": [
            {"id": key, "name": key, "color": color, "paths": paths}
            for key, color, paths in lines
        ],
    }


def run_tool(data, *args):
    script = Path(__file__).with_name("line_colours.py")
    return subprocess.run(
        [sys.executable, "-B", str(script), *args, "-"],
        input=json.dumps(data), capture_output=True, text=True,
    )


def two_lines(first, second):
    return network(
        ("1", first, [["a", "b"]]),
        ("2", second, [["b", "c"]]),
    )


class LineColourTests(unittest.TestCase):
    def test_same_colour_and_reversed_segment(self):
        data = network(
            ("2", "#aB1234", [["b", "a"], ["a", "b"]]),
            ("1", "#Ab1234", [["a", "b"]]),
        )
        result = run_tool(data, "--json")
        self.assertEqual(result.returncode, 1)
        report = json.loads(result.stdout)
        pair, = report["conflicts"]
        self.assertEqual(pair["lines"], ["1", "2"])
        self.assertEqual(pair["contact"], "shared_segment")
        self.assertEqual(pair["segments"], [["a", "b"]])
        self.assertEqual(pair["distance"], 0)
        self.assertEqual(pair["luminance_delta"], 0)
        self.assertEqual(pair["reasons"], ["distance", "luminance_delta"])
        self.assertEqual(pair["colors"], ["#Ab1234", "#aB1234"])
        self.assertEqual(report["markers"], {"1": "A", "2": "B"})

    def test_different_hues_nearly_equal_in_grayscale(self):
        result = run_tool(two_lines("#ff0000", "#009400"), "--json")
        self.assertEqual(result.returncode, 1)
        pair, = json.loads(result.stdout)["conflicts"]
        self.assertEqual(pair["reasons"], ["luminance_delta"])
        self.assertAlmostEqual(pair["distance"], 1.0429275504230482)
        self.assertAlmostEqual(pair["luminance_delta"], 0.0008019087250407675)
        self.assertEqual(pair["contact"], "shared_station")
        self.assertEqual(pair["stations"], ["b"])

    def test_black_and_white_only_meet_the_maximum_thresholds(self):
        data = two_lines("#000000", "#ffffff")
        result = run_tool(data, "--json")
        self.assertEqual(result.returncode, 0)
        report = json.loads(result.stdout)
        self.assertEqual(report["conflicts"], [])
        self.assertEqual(report["markers"], {})
        result = run_tool(data, "--json", "--distance", str(math.sqrt(3)), "--luminance", "1")
        self.assertEqual(result.returncode, 1)
        pair, = json.loads(result.stdout)["conflicts"]
        self.assertEqual(pair["reasons"], ["distance", "luminance_delta"])
        self.assertAlmostEqual(pair["distance"], math.sqrt(3))
        self.assertAlmostEqual(pair["luminance_delta"], 1)

    def test_thresholds_independently_below_at_and_above_the_metric(self):
        data = two_lines("#000000", "#ff0000")
        for distance, luminance, reasons in (
            ("0.99999", "0.21259", []),
            ("1", "0", ["distance"]),
            ("1.00001", "0", ["distance"]),
            ("0", "0.2126", ["luminance_delta"]),
            ("0", "0.21261", ["luminance_delta"]),
        ):
            with self.subTest(distance=distance, luminance=luminance):
                result = run_tool(data, "--json", "--distance", distance, "--luminance", luminance)
                self.assertEqual(result.returncode, 1 if reasons else 0)
                pairs = json.loads(result.stdout)["conflicts"]
                self.assertEqual([p["reasons"] for p in pairs], [reasons] if reasons else [])

    def test_srgb_channels_on_both_sides_of_the_linear_cutoff(self):
        # Byte values 10 and 11 straddle 0.04045 after normalisation.
        result = run_tool(two_lines("#000000", "#0a000b"), "--json", "--luminance", "0")
        self.assertEqual(result.returncode, 1)
        pair, = json.loads(result.stdout)["conflicts"]
        red, blue = 0.003035269835488375, 0.003346535763899161
        self.assertAlmostEqual(pair["distance"], math.hypot(red, blue), places=12)
        self.assertAlmostEqual(pair["luminance_delta"], 0.2126 * red + 0.0722 * blue, places=12)
        self.assertEqual(pair["reasons"], ["distance"])

    def test_contact_priority_branches_ring_and_stable_json(self):
        data = network(
            ("1", "#000000", [["x", "y"]]),
            ("2", "#000000", [["c", "d"]]),
            ("3", "#000000", [["b", "a", "c"], ["d", "z"]]),
            ("4", "#000000", [["a", "b", "c", "a"], ["d", "e"]]),
            ("5", "#ffffff", [["x", "y"]]),
        )
        result = run_tool(data, "--json")
        self.assertEqual(result.returncode, 1)
        report = json.loads(result.stdout)
        pairs = report["conflicts"]
        self.assertEqual(
            [(p["lines"], p["contact"]) for p in pairs],
            [
                (["3", "4"], "shared_segment"),
                (["2", "3"], "shared_station"),
                (["2", "4"], "shared_station"),
                (["1", "2"], "none"),
                (["1", "3"], "none"),
                (["1", "4"], "none"),
            ],
        )
        self.assertEqual(pairs[0]["segments"], [["a", "b"], ["a", "c"]])
        self.assertEqual(pairs[0]["stations"], ["d"])
        self.assertEqual(pairs[1]["stations"], ["c", "d"])
        self.assertEqual(pairs[1]["segments"], [])
        self.assertEqual(pairs[-1]["stations"], [])
        self.assertEqual(pairs[-1]["segments"], [])
        self.assertEqual(report["markers"], {"1": "A", "2": "B", "3": "C", "4": "D"})
        data["stations"].reverse()
        data["lines"].reverse()
        for line in data["lines"]:
            line["paths"].reverse()
            for path in line["paths"]:
                path.reverse()
        reordered = run_tool(data, "--json")
        self.assertEqual(reordered.returncode, 1)
        self.assertEqual(reordered.stdout, result.stdout)

    def test_markers_avoid_existing_line_ids_and_badges(self):
        data = network(
            ("A", "#123456", [["a", "b"]]),
            ("C", "#123456", [["a", "b"]]),
            ("9", "#ffffff", [["b", "c"]]),
        )
        data["lines"][2]["short"] = "B"
        result = run_tool(data, "--json")
        self.assertEqual(result.returncode, 1)
        self.assertEqual(json.loads(result.stdout)["markers"], {"A": "D", "C": "E"})

    def test_marker_names_do_not_wrap_after_z(self):
        data = network(*[(str(i), "#123456", [["a", "b"]]) for i in range(27)])
        result = run_tool(data, "--json")
        self.assertEqual(result.returncode, 1)
        markers = json.loads(result.stdout)["markers"]
        self.assertEqual(len(set(markers.values())), 27)
        self.assertIn("AA", markers.values())

    def test_bad_colour_is_an_input_error_even_if_other_lines_conflict(self):
        for bad in ("#abc", "123456", "#12345678", "#abxdef", "#112233\n", None, 123):
            with self.subTest(color=bad):
                data = network(
                    ("1", "#000000", [["a", "b"]]),
                    ("2", "#000000", [["b", "c"]]),
                    ("bad", bad, [["a", "c"]]),
                )
                result = run_tool(data, "--json")
                self.assertEqual(result.returncode, 2)
                self.assertEqual(result.stdout, "")
                self.assertIn("bad", result.stderr)
                self.assertIn("#RRGGBB", result.stderr)

    def test_invalid_thresholds(self):
        data = two_lines("#000000", "#000000")
        for flag, value in (
            ("--distance", "-0.01"), ("--distance", "1.74"), ("--distance", "nan"),
            ("--luminance", "-1"), ("--luminance", "1.01"), ("--luminance", "inf"),
        ):
            with self.subTest(flag=flag, value=value):
                self.assertEqual(run_tool(data, flag, value).returncode, 2)

    def test_invalid_network(self):
        data = two_lines("#000000", "#ffffff")
        for invalid in (
            None, {}, dict(data, stations=[]), dict(data, lines=data["lines"] * 2),
            dict(data, lines=[dict(data["lines"][0], paths=["ab"])]),
        ):
            with self.subTest(network=invalid):
                result = run_tool(invalid, "--json")
                self.assertEqual(result.returncode, 2)
                self.assertNotIn("Traceback", result.stderr)

    def test_text_report(self):
        result = run_tool(two_lines("#ff0000", "#009400"))
        self.assertEqual(result.returncode, 1)
        for part in ("1 #ff0000 [A]", "2 #009400 [B]", "shared_station b",
                     "distance=", "luminance_delta=", "triggered by luminance_delta"):
            self.assertIn(part, result.stdout)


if __name__ == "__main__":
    unittest.main()
