import io
import json
import math
import random
import subprocess
import sys
import unittest
from contextlib import redirect_stdout
from copy import deepcopy
from itertools import combinations
from pathlib import Path
from unittest.mock import mock_open, patch

if __package__:
    from . import walk_candidates
else:
    import walk_candidates


SCRIPT = Path(__file__).with_name("walk_candidates.py")
EARTH_M = 6_371_000


def network(points, **lines):
    return {
        "name": "Test",
        "stations": [
            {"id": key, "name": key, "lon": lon, "lat": lat}
            for key, (lon, lat) in points.items()
        ],
        "lines": [
            {"id": key, "name": key, "color": "#123456", "paths": paths}
            for key, paths in lines.items()
        ],
    }


def run_cli(*args, stdin=None):
    return subprocess.run(
        [sys.executable, "-B", str(SCRIPT), *args],
        input=stdin, capture_output=True, text=True,
    )


def detour():
    data = network(
        {"A": (0, 0), "B": (.001, 0), "X": (1, 0), "Y": (2, 0),
         "Z": (3, 0), "T": (4, 0), "U": (5, 0)},
        red=[list("AXYZA"), list("YX")], blue=[list("BTUZ")],
    )
    data["links"] = [["T", "A"]]
    return data


def arc_metres(a, b):
    # Compute the central angle with atan2, independently of the haversine.
    p, q = math.radians(a["lat"]), math.radians(b["lat"])
    delta = math.radians(b["lon"] - a["lon"])
    east = math.cos(q) * math.sin(delta)
    north = math.cos(p) * math.sin(q) - math.sin(p) * math.cos(q) * math.cos(delta)
    dot = math.sin(p) * math.sin(q) + math.cos(p) * math.cos(q) * math.cos(delta)
    return EARTH_M * math.atan2(math.hypot(east, north), dot)


def all_pairs(data, radius, minimum):
    """Exhaustive reference using Floyd-Warshall and no spatial index."""
    stations = {s["id"]: s for s in data["stations"]}
    lines = {s: set() for s in stations}
    hops = {(a, b): 0 if a == b else math.inf for a in stations for b in stations}
    for line in data["lines"]:
        for path in line["paths"]:
            for stop in path:
                lines[stop].add(line["id"])
            for a, b in zip(path, path[1:]):
                if a != b:
                    hops[a, b] = hops[b, a] = 1
    for via in stations:
        for a in stations:
            for b in stations:
                hops[a, b] = min(hops[a, b], hops[a, via] + hops[via, b])

    expected = {}
    for a, b in combinations(sorted(stations), 2):
        if not lines[a] or not lines[b] or lines[a] & lines[b]:
            continue
        if [a, b] in data["links"] or [b, a] in data["links"]:
            continue
        distance = arc_metres(stations[a], stations[b])
        if distance <= radius and hops[a, b] >= minimum:
            count = None if hops[a, b] == math.inf else hops[a, b]
            expected[a, b] = (count, distance, sorted(lines[a]), sorted(lines[b]))
    return expected


class WalkCandidatesTests(unittest.TestCase):
    def test_seeded_networks_against_all_pairs(self):
        rng = random.Random(4703)
        keys = list("ABCDEFGHIJKL")
        for trial in range(60):
            lon, lat = rng.choice([(0, 0), (179.999, 45), (20, -89.997)])
            spread = 180 if lat < -89 else .005
            points = {
                key: (math.remainder(lon + rng.uniform(-spread, spread), 360),
                      lat + rng.uniform(-.002, .002))
                for key in keys
            }
            paths = {
                f"L{i}": [rng.sample(keys, rng.randint(2, 4)) for _ in range(rng.randint(1, 2))]
                for i in range(rng.randint(3, 6))
            }
            data = network(points, **paths)
            data["links"] = [rng.sample(keys, 2) for _ in range(4)]
            radius, minimum = rng.randint(50, 600), rng.randint(2, 5)
            with self.subTest(trial=trial, radius=radius, minimum=minimum):
                expected = all_pairs(data, radius, minimum)
                report = walk_candidates.analyze(data, radius, minimum)
                for group in ("detours", "disconnected"):
                    for row in report[group]:
                        key = row["from"], row["to"]
                        self.assertIn(key, expected)
                        count, distance, left, right = expected.pop(key)
                        self.assertEqual(group == "disconnected", count is None)
                        self.assertEqual(row["rail_hops"], count)
                        self.assertAlmostEqual(row["distance_m"], distance, places=6)
                        self.assertEqual((row["from_lines"], row["to_lines"]), (left, right))
                self.assertEqual(expected, {})

    def test_same_name_across_date_line(self):
        data = network(
            {"A": (179.999, 0), "B": (-179.999, 0), "X": (178, 0), "Y": (-178, 0)},
            red=[["A", "X"]], blue=[["B", "Y"]],
        )
        data["stations"][0]["name"] = data["stations"][1]["name"] = "Park"
        result = run_cli("-", "--radius-m", "225", "--json", stdin=json.dumps(data))
        self.assertEqual(result.returncode, 0, result.stderr)
        report = json.loads(result.stdout)
        self.assertEqual(report["detours"], [])
        pair, = report["disconnected"]
        self.assertEqual((pair["from"], pair["to"]), ("A", "B"))
        self.assertEqual((pair["from_lines"], pair["to_lines"]), (["red"], ["blue"]))
        self.assertAlmostEqual(pair["distance_m"], 222.39, places=2)
        self.assertIsNone(pair["rail_hops"])
        self.assertIn("rail", pair["reason"])
        self.assertIn("unverified", report["notice"])
        self.assertIn("No links", report["notice"])

    def test_shortest_path_uses_ring_closure_but_not_walk(self):
        data = detour()
        original = deepcopy(data)
        report = walk_candidates.analyze(data, min_hops=4)
        self.assertEqual(report["disconnected"], [])
        pair, = report["detours"]
        self.assertEqual((pair["from"], pair["to"]), ("A", "B"))
        # A-Z-U-T-B beats A-X-Y-Z-U-T-B. The walk A-T isn't a train.
        self.assertEqual(pair["rail_hops"], 4)
        self.assertIn("4", pair["reason"])
        self.assertEqual(walk_candidates.analyze(data, min_hops=5)["detours"], [])
        self.assertEqual(data, original)
        # A new short branch makes the pair uninteresting despite its proximity.
        data["lines"][1]["paths"].append(["B", "X"])
        self.assertEqual(walk_candidates.analyze(data)["detours"], [])
        pair, = walk_candidates.analyze(data, min_hops=2)["detours"]
        self.assertEqual(pair["rail_hops"], 2)

    def test_same_origin_has_both_kinds_of_candidate(self):
        data = network(
            {"A": (0, 0), "B": (.001, 0), "C": (.002, 0), "D": (-.001, 0),
             "X": (1, 0), "Y": (2, 0), "Z": (3, 0)},
            red=[list("AXY")], blue=[list("YBC")], green=[list("DZ")],
        )
        report = walk_candidates.analyze(data, min_hops=3)
        self.assertEqual([(p["from"], p["to"]) for p in report["disconnected"]],
                         [("A", "D"), ("B", "D")])
        self.assertEqual([(p["from"], p["to"], p["rail_hops"]) for p in report["detours"]],
                         [("A", "C", 4), ("A", "B", 3)])

    def test_reverse_links_shared_lines_and_unserved_station(self):
        data = network(
            {"A": (0, 0), "B": (0, 0), "C": (0, 0), "unused": (0, 0),
             "X": (1, 0), "Y": (2, 0), "Z": (3, 0)},
            red=[list("AXA")], also=[list("XA"), list("BY")],
            blue=[list("YB")], green=[list("CZ")],
        )
        data["links"] = [["C", "B"], ["Z", "X"], ["C", "B"]]
        report = walk_candidates.analyze(data, min_hops=1)
        self.assertEqual(report["detours"], [])
        pair, = report["disconnected"]
        self.assertEqual((pair["from"], pair["to"]), ("A", "C"))
        self.assertEqual(pair["from_lines"], ["also", "red"])
        self.assertEqual(pair["distance_m"], 0)
        for table in ("stations", "lines", "links"):
            data[table].reverse()
        self.assertEqual(walk_candidates.analyze(data, min_hops=1), report)

    def test_inclusive_radius_before_display_rounding(self):
        # On the equator the arc length is R times the change in longitude.
        data = network(
            {"A": (110, 0), "B": (110 + math.degrees(200 / EARTH_M), 0),
             "X": (1, 0), "Y": (2, 0)},
            red=[list("AX")], blue=[list("YB")],
        )
        pair, = walk_candidates.analyze(data, radius_m=200)["disconnected"]
        self.assertAlmostEqual(pair["distance_m"], 200)
        self.assertEqual(walk_candidates.analyze(data, radius_m=199.999)["disconnected"], [])

    def test_pole_and_distinct_longitudes(self):
        data = network(
            {"A": (0, 90), "B": (180, 90), "X": (0, 89.999), "Y": (180, 89.999)},
            red=[list("AX")], blue=[list("BY")],
        )
        pairs = walk_candidates.analyze(data, radius_m=120)["disconnected"]
        self.assertEqual([(p["from"], p["to"]) for p in pairs],
                         [("A", "B"), ("A", "Y"), ("B", "X")])

    def test_cli_example_and_empty_report(self):
        help_result = run_cli("--help")
        self.assertEqual(help_result.returncode, 0)
        example = help_result.stdout.split("<<'JSON'\n")[1].split("\nJSON")[0]
        result = run_cli("-", "--min-hops", "3", stdin=example)
        self.assertEqual(result.returncode, 0, result.stderr)
        for phrase in ("unverified", "No links", "Disconnected by rail (1)", "Rail detours (1)",
                       "'Park'", "'R'", "'B'", "111.19 m", "3 hops"):
            self.assertIn(phrase, result.stdout)
        empty = run_cli("-", "--radius-m", "100", "--json", stdin=example)
        self.assertEqual(empty.returncode, 0, empty.stderr)
        report = json.loads(empty.stdout)
        self.assertEqual((report["disconnected"], report["detours"]), ([], []))

    def test_file_is_only_opened_for_reading(self):
        source = mock_open(read_data=json.dumps(detour()))
        output = io.StringIO()
        with patch("builtins.open", source), redirect_stdout(output):
            walk_candidates.main(["sample.json", "--json"])
        source.assert_called_once_with("sample.json", encoding="utf-8-sig")
        source.return_value.write.assert_not_called()
        self.assertEqual(json.loads(output.getvalue()), walk_candidates.analyze(detour()))

    def test_cli_rejects_bad_inputs_without_partial_reports(self):
        data = detour()
        good = json.dumps(data)
        bad_ref = dict(data, links=[["A", "missing"]])
        for args, raw, message in [
            ([], "{", "error"),
            ([], json.dumps(bad_ref), "unknown station"),
            (["--radius-m", "nan"], good, "--radius-m"),
            (["--radius-m", "-1"], good, "--radius-m"),
            (["--min-hops", "0"], good, "--min-hops"),
            (["--min-hops", "2.5"], good, "--min-hops"),
        ]:
            with self.subTest(args=args, message=message):
                result = run_cli("-", *args, stdin=raw)
                self.assertNotEqual(result.returncode, 0)
                self.assertEqual(result.stdout, "")
                self.assertIn(message, result.stderr)
                self.assertNotIn("Traceback", result.stderr)

    def test_invalid_network_fields(self):
        data = detour()
        for bad in [
            None, {}, dict(data, links=[["A"]]), dict(data, links="AB"),
            dict(data, lines=data["lines"] * 2), dict(data, stations=data["stations"] * 2),
            dict(data, lines=[{"id": "L", "paths": [["A", "unknown"]]}]),
            dict(data, lines=[{"id": "L", "paths": ["AB"]}]),
        ]:
            with self.assertRaises(ValueError):
                walk_candidates.analyze(bad)
        for value in (True, None, "0", 91, math.nan, math.inf):
            data["stations"][0]["lat"] = value
            with self.assertRaisesRegex(ValueError, "lat"):
                walk_candidates.analyze(data)


if __name__ == "__main__":
    unittest.main()
