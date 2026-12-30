"""Offline tests. Run python3 -B tools/test_id_match.py from the repository root."""

import csv
import io
import json
import math
import subprocess
import sys
import unittest
from contextlib import redirect_stdout
from copy import deepcopy
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).parent.parent))
from tools import id_match


def network(stops, *paths):
    return {
        "name": "Example",
        "stations": [{"id": key, "name": name, "lon": lon, "lat": 0}
                     for key, name, lon in stops],
        "lines": [{"id": "L", "name": "Line", "color": "#112233",
                   "paths": [list(path) for path in paths]}],
    }


def pairs(rows, status):
    return {(row["old_id"], row["new_id"]) for row in rows if row["status"] == status}


def parks(*positions):
    stops = [("end", "Terminus", .02)] + [(key, "Park", lon) for key, lon in positions]
    return network(stops, *[[key, "end"] for key, _ in positions])


def cli(*inputs, options=()):
    data = "".join(json.dumps(value) + "\n" for value in inputs)
    return subprocess.run(
        [sys.executable, "-B", str(Path(__file__).with_name("id_match.py")), "-", "-", *options],
        input=data, text=True, capture_output=True,
    )


class IdMatchTests(unittest.TestCase):
    def check_coverage(self, rows, old, new):
        for side, net in (("old_id", old), ("new_id", new)):
            self.assertCountEqual([r[side] for r in rows if r[side] is not None],
                                  [s["id"] for s in net["stations"]])
            high = [r[side] for r in rows if r["status"] == "high"]
            self.assertEqual(len(high), len(set(high)))
        for row in rows:
            self.assertEqual(bool(row["old_id"] and row["new_id"]), row["status"] in ("high", "locked"))

    def test_all_ids_replaced_and_service_reversed(self):
        old = network([("a", "West End", 0), ("b", "中央", .01), ("c", "Park", .02)],
                      ["a", "b", "c"])
        new = network([("7", "中央", .0101), ("9", "ＷＥＳＴ-End", .0001), ("2", "park", .02)],
                      ["2", "7", "9"])
        rows = id_match.match(old, new)
        self.assertEqual(pairs(rows, "high"), {("a", "9"), ("b", "7"), ("c", "2")})
        self.assertEqual(len(rows), 3)
        self.check_coverage(rows, old, new)
        candidate = rows[0]["old_candidates"][0]
        self.assertEqual(candidate["old_normalized"], "westend")
        self.assertEqual(candidate["new_normalized"], "westend")
        self.assertEqual(candidate["old_neighbors"], ["中央"])
        self.assertEqual(candidate["name_score"], 40)
        self.assertEqual(candidate["neighbor_score"], 20)
        self.assertAlmostEqual(candidate["distance_m"], math.radians(.0001) * 6_371_000, places=3)
        self.assertEqual(candidate["score"], round(100 - 40 * candidate["distance_m"] / 500, 2))

    def test_neighbors_distinguish_namesakes_even_when_ids_are_reused(self):
        old = network([("a", "Park", 0), ("b", "Park", 0), ("c", "East", .01), ("d", "West", -.01)],
                      ["a", "c"], ["b", "d"])
        new = network([("a", "PARK", 0), ("b", "Park", 0), ("x", "east", .01), ("y", "West", -.01)],
                      ["a", "y"], ["x", "b"])
        rows = id_match.match(old, new)
        self.check_coverage(rows, old, new)
        self.assertEqual(pairs(rows, "high"), {("a", "b"), ("b", "a"), ("c", "x"), ("d", "y")})
        winner, rival = rows[0]["old_candidates"]
        self.assertEqual((winner["old_margin"], winner["new_margin"]), (20, 20))
        self.assertEqual((winner["neighbor_score"], rival["neighbor_score"]), (20, 0))

    def test_neighbor_sets_ignore_self_loops_walks_and_duplicate_service(self):
        old = network([("a", "Hub", 0), ("b", "Bay", .01), ("c", "BAY", .02),
                       ("d", "Hill", .03), ("e", "Lake", .04)],
                      ["a", "a", "b", "a", "c"], ["a", "d"], ["d", "a"])
        old["links"] = [["a", "e"]]
        new = network([("x", "Hub", 0), ("y", "Bay", .01), ("z", "Lake", .04)], ["y", "x", "z"])
        best = id_match.match(old, new)[0]["old_candidates"][0]
        self.assertEqual(best["old_neighbors"], ["bay", "hill"])
        self.assertEqual(best["new_neighbors"], ["bay", "lake"])
        self.assertEqual(best["neighbor_score"], round(20 / 3, 2))

    def test_closest_is_new_and_proximity_alone_cannot_match(self):
        old = parks(("a", 0), ("gone", .05))
        new = parks(("x", .0003), ("extra", 0), ("far", .06))
        new["stations"][2]["name"] = "New stop"
        rows = id_match.match(old, new)
        self.check_coverage(rows, old, new)
        self.assertEqual(pairs(rows, "high"), {("a", "x"), ("end", "end")})
        self.assertEqual(pairs(rows, "unmatched"), {("gone", None), (None, "extra"), (None, "far")})
        extra = next(row for row in rows if row["new_id"] == "extra")
        self.assertEqual(extra["new_candidates"][0]["score"], 60)
        self.assertEqual(extra["reason"], "below minimum score")

    def test_ties_and_small_leads_block_both_directions(self):
        one = parks(("a", 0))
        for offset in (0, .0001):
            two = parks(("y", offset), ("x", 0))
            for old, new in ((one, two), (two, one)):
                with self.subTest(offset=offset, reverse=old is two):
                    rows = id_match.match(old, new)
                    self.check_coverage(rows, old, new)
                    self.assertEqual(pairs(rows, "high"), {("end", "end")})
                    self.assertEqual(len(pairs(rows, "conflict")), 3)
                    single = next(row for row in rows if "a" in (row["old_id"], row["new_id"]))
                    self.assertIn("small lead" if offset else "tie", single["reason"])
                    choices = single["old_candidates"] or single["new_candidates"]
                    self.assertEqual(len(choices), 2)

    def test_winners_do_not_promote_non_mutual_runners_up(self):
        old = parks(("a", 0), ("b", .0014))
        new = parks(("x", 0), ("y", .0044))
        rows = id_match.match(old, new)
        self.check_coverage(rows, old, new)
        self.assertEqual(pairs(rows, "high"), {("a", "x"), ("end", "end")})
        self.assertEqual(pairs(rows, "conflict"), {("b", None), (None, "y")})
        self.assertEqual(rows[1]["reason"], "not best on new side")
        self.assertLess(rows[1]["old_candidates"][0]["new_margin"], 0)

    def test_locks_reserve_both_sides_before_ranking_and_allow_large_moves(self):
        old = parks(("a", 0), ("b", 0), ("c", .06))
        new = parks(("x", 0), ("y", 0), ("z", .1))
        new["stations"][-1]["name"] = "Relocated"
        locks = [["c", "z"], ["a", "y"]]
        original = deepcopy((old, new, locks))
        rows = id_match.match(old, new, locks)
        self.assertEqual((old, new, locks), original)
        self.check_coverage(rows, old, new)
        self.assertEqual(pairs(rows, "locked"), {("a", "y"), ("c", "z")})
        self.assertEqual(pairs(rows, "high"), {("b", "x"), ("end", "end")})
        self.assertEqual(rows[2]["old_candidates"][0]["geo_score"], 0)
        self.assertEqual(len(rows[1]["old_candidates"]), 1)
        self.assertEqual(len(rows[1]["new_candidates"]), 1)

    def test_station_line_path_and_lock_order_do_not_affect_report(self):
        old = parks(("a", 0), ("b", 0), ("c", .05), ("d", .06))
        new = parks(("x", 0), ("y", 0), ("z", .05), ("w", .06))
        locks = [["d", "w"], ["c", "z"]]
        for net in (old, new):
            net["lines"].append(dict(net["lines"][0], id="other", paths=net["lines"][0]["paths"][:2]))
        expected = id_match.match(old, new, locks)
        for net in (old, new):
            net["stations"].reverse()
            net["lines"].reverse()
            for line in net["lines"]:
                line["paths"] = [p[::-1] for p in reversed(line["paths"])]
        self.assertEqual(id_match.match(old, new, locks[::-1]), expected)
        self.check_coverage(expected, old, new)

    def test_date_line_and_empty_evidence(self):
        old = network([("a", "Port", 179.9999), ("b", "Pier", 179.98), ("c", "...", 0)], ["a", "b"])
        new = network([("x", "Port", -179.9999), ("y", "Pier", 179.98), ("z", " ", 0)], ["x", "y"])
        rows = id_match.match(old, new)
        self.assertEqual(pairs(rows, "high"), {("a", "x"), ("b", "y")})
        self.assertEqual(pairs(rows, "unmatched"), {("c", None), (None, "z")})
        self.assertEqual(rows[2]["old_candidates"][0]["score"], 40)

    def test_score_and_lead_boundaries_include_weak_rivals_in_ranking(self):
        old = parks(("a", 0))
        for distances, expected in [
            ([375], "high"),             # 70 points
            ([376], "unmatched"),
            ([0, 125], "high"),          # 10 points ahead
            ([0, 124], "conflict"),
            ([375, 400], "conflict"),    # 70 vs 68, still too close
        ]:
            new = parks(*[(str(i), 0) for i in range(len(distances))])
            for station, distance in zip(new["stations"][1:], distances):
                station["lat"] = math.degrees(distance / 6_371_000)
            with self.subTest(distances=distances):
                rows = id_match.match(old, new)
                self.check_coverage(rows, old, new)
                self.assertEqual(rows[0]["status"], expected)

    def test_invalid_networks_even_for_stations_outside_radius(self):
        good = parks(("a", 0))
        for field, value in (("lon", True), ("lon", 181), ("lat", -91), ("lat", math.nan),
                             ("lat", math.inf), ("name", None), ("id", "  "), ("id", "end")):
            bad = parks(("far", 40))
            bad["stations"][1][field] = value
            with self.subTest(field=field, value=value), self.assertRaises(ValueError):
                id_match.match(good, bad)
        for bad in (None, {}, dict(good, lines=good["lines"] * 2),
                    dict(good, links=[["end"]]), dict(good, links=[["a", "unknown"]])):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                id_match.match(bad, good)

    def test_cli_csv_and_json_keep_candidates_separate_from_pairs(self):
        old = parks(("a", 0), ("b", .05))
        new = parks(("y", 0), ("x", 0), ("z", .05), ("added", .1))
        old["stations"][2]["name"] = '中央, "West"\nEnd'
        new["stations"][3]["name"] = "中央 west-end"
        locks = [["end", "end"]]
        args = ("--locks", "-")
        result = cli(old, new, locks, options=args)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stderr, "")
        rows = list(csv.DictReader(io.StringIO(result.stdout)))
        self.assertEqual(pairs(rows, "high"), {("b", "z")})
        self.assertEqual(pairs(rows, "locked"), {("end", "end")})
        self.assertEqual(pairs(rows, "conflict"), {("a", ""), ("", "x"), ("", "y")})
        self.assertEqual(pairs(rows, "unmatched"), {("", "added")})
        self.assertEqual(rows[0]["best_candidate_id"], "x")
        self.assertEqual(float(rows[0]["old_margin"]), 0)
        self.assertEqual(rows[1]["old_name"], old["stations"][2]["name"])
        self.assertEqual(float(rows[1]["score"]), 100)
        evidence = cli(old, new, locks, options=(*args, "--json"))
        self.assertEqual(evidence.returncode, 0, evidence.stderr)
        report = json.loads(evidence.stdout)
        self.assertEqual(report, id_match.match(old, new, locks))
        self.assertEqual([c["new_id"] for c in report[0]["old_candidates"]], ["x", "y"])

    def test_cli_rejects_conflicting_and_unknown_locks_without_partial_csv(self):
        old, new = parks(("a", 0), ("b", 0)), parks(("x", 0), ("y", 0))
        for locks, message in [
            ([["a", "x"], ["a", "y"]], "locked twice"),
            ([["a", "x"], ["b", "x"]], "locked twice"),
            ([["a", "x"], ["a", "x"]], "locked twice"),
            ([["missing", "x"]], "unknown old"),
            ([["a", "missing"]], "unknown new"),
            ([["a"]], "expected"),
            ({"a": "x"}, "array"),
            (None, "array"),
        ]:
            with self.subTest(locks=locks):
                result = cli(old, new, locks, options=("--locks", "-"))
                self.assertEqual(result.returncode, 2)
                self.assertIn(message, result.stderr)
                self.assertNotIn("Traceback", result.stderr)
                self.assertEqual(result.stdout, "")

    def test_cli_rejects_broken_path_and_missing_json(self):
        net = parks(("a", 0))
        bad = deepcopy(net)
        bad["lines"][0]["paths"][0].append("missing")
        for args, message in [((net, bad), "unknown station"), ((net,), "Expecting value")]:
            result = cli(*args, options=("--json",))
            self.assertEqual(result.returncode, 2)
            self.assertIn(message, result.stderr)
            self.assertEqual(result.stdout, "")

    def test_file_arguments_are_read_only(self):
        files = {"old.json": parks(("a", 0)), "new.json": parks(("x", 0)), "locks.json": [["a", "x"]]}
        opened = []

        def read_only(path, mode="r", **kwargs):
            self.assertEqual(mode, "r")
            opened.append(str(path))
            return io.StringIO(json.dumps(files[str(path)]))

        output = io.StringIO()
        with patch.object(Path, "open", read_only), redirect_stdout(output):
            id_match.main(["old.json", "new.json", "--locks", "locks.json"])
        self.assertCountEqual(opened, files.keys())
        self.assertEqual(pairs(csv.DictReader(io.StringIO(output.getvalue())), "locked"), {("a", "x")})


if __name__ == "__main__":
    unittest.main()
