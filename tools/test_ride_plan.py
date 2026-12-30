import io
import json
import subprocess
import sys
import unittest
from collections import defaultdict
from contextlib import redirect_stdout
from copy import deepcopy
from itertools import product
from unittest.mock import mock_open, patch

if __package__:
    from . import ride_plan
else:
    import ride_plan


def network(stations, *, links=(), **lines):
    return {
        "name": "Test metro",
        "stations": [
            {"id": key, "name": key, "lon": 0, "lat": 0} for key in stations
        ],
        "lines": [
            {"id": key, "name": key, "color": "#123456", "paths": paths}
            for key, paths in lines.items()
        ],
        "links": list(links),
    }


def simple_trips(data, origin):
    """Enumerate simple state paths directly from the small networks' stops."""
    services = {}
    for line in data["lines"]:
        for i, stops in enumerate(line["paths"]):
            loop = len(stops) > 1 and stops[0] == stops[-1]
            services[line["id"], i] = (stops[:-1] if loop else stops, loop)

    def neighbors(state):
        if isinstance(state, str):
            for a, b in data["links"]:
                if state in (a, b):
                    yield b if state == a else a
            for (line, path), (stops, _) in services.items():
                for i, stop in enumerate(stops):
                    if state == stop:
                        yield line, path, i
        else:
            line, path, i = state
            stops, loop = services[line, path]
            yield stops[i]
            for j in (i - 1, i + 1):
                if loop or 0 <= j < len(stops):
                    yield line, path, j % len(stops)

    trips = defaultdict(list)

    def visit(trace):
        if isinstance(trace[-1], str):
            # Every ride starts a run of calls and ends at one off-train state.
            calls = sum(isinstance(state, tuple) for state in trace)
            rides = sum(isinstance(a, str) and isinstance(b, tuple)
                        for a, b in zip(trace, trace[1:]))
            walks = len(trace) - 1 - calls - rides
            trips[trace[-1]].append(((rides, walks, calls - rides), trace))
        for state in neighbors(trace[-1]):
            if state not in trace:
                visit(trace + (state,))

    visit((origin,))
    return trips


class RidePlanTests(unittest.TestCase):
    def test_same_line_branches_require_another_boarding(self):
        data = network("ABCD", red=[["A", "B", "C"], ["A", "B", "D"]])
        result = ride_plan.plan(data, "C", "D")
        self.assertEqual(result["status"], "ok")
        self.assertEqual(result["cost"], {"boardings": 2, "walks": 0, "stops": 2})
        self.assertEqual(
            [(s["kind"], s["line"], s["path"], s["from"], s["to"], s["stops"])
             for s in result["steps"]],
            [("ride", "red", 0, "C", "B", ["C", "B"]),
             ("ride", "red", 1, "B", "D", ["B", "D"])],
        )

    def test_loop_seam_in_both_directions(self):
        data = network("ABCDE", ring=[list("ABCDEA")])
        for start, end, indices in [("E", "B", [4, 0, 1]), ("B", "E", [1, 0, 4])]:
            result = ride_plan.plan(data, start, end)
            self.assertEqual(result["cost"], {"boardings": 1, "walks": 0, "stops": 2})
            step, = result["steps"]
            self.assertEqual(step["stops"], [start, "A", end])
            self.assertEqual(step["stop_indices"], indices)

    def test_repeated_interior_stop_cannot_skip_a_turnback(self):
        data = network("ABCD", red=[list("ABCBD")])
        result = ride_plan.plan(data, "A", "D")
        self.assertEqual(result["cost"], {"boardings": 1, "walks": 0, "stops": 4})
        self.assertEqual(result["steps"][0]["stops"], list("ABCBD"))
        self.assertEqual(ride_plan.plan(data, "B", "D")["steps"][0]["stop_indices"], [3, 4])

    def test_boardings_then_walking_links_then_ride_stops(self):
        data = network("ABCDE", red=[list("ABCDE"), ["A", "C"], ["C", "E"]])
        # A long through ride beats two short rides, and a walk plus a ride.
        data["links"] = [["A", "C"]]
        self.assertEqual(ride_plan.plan(data, "A", "E")["steps"][0]["stops"], list("ABCDE"))
        data["lines"][0]["paths"].append(["A", "E"])
        express = ride_plan.plan(data, "A", "E")
        self.assertEqual(express["steps"][0]["path"], 3)
        self.assertEqual(express["steps"][0]["stops"], ["A", "E"])
        data["links"].append(["E", "C"])
        walk = ride_plan.plan(data, "A", "E")
        self.assertEqual(walk["cost"], {"boardings": 0, "walks": 2, "stops": 0})
        self.assertEqual(walk["steps"], [
            {"kind": "walk", "from": "A", "to": "C"},
            {"kind": "walk", "from": "C", "to": "E"},
        ])

    def test_walk_between_rides_and_disconnected_station(self):
        data = network("ABCDE", red=[["A", "B"]], blue=[["D", "C"]],
                       links=[["C", "B"], ["B", "C"], ["C", "C"]])
        result = ride_plan.plan(data, "A", "D")
        self.assertEqual(result["cost"], {"boardings": 2, "walks": 1, "stops": 2})
        self.assertEqual([s["kind"] for s in result["steps"]], ["ride", "walk", "ride"])
        self.assertEqual(result["steps"][1], {"kind": "walk", "from": "B", "to": "C"})
        # All coordinates coincide. E has no link to any other station.
        missing = ride_plan.plan(data, "A", "E")
        self.assertEqual(missing["status"], "unreachable")
        self.assertIsNone(missing["cost"])
        self.assertEqual(missing["steps"], [])
        same = ride_plan.plan(data, "E", "E")
        self.assertEqual(same["status"], "same_station")
        self.assertEqual(same["cost"], {"boardings": 0, "walks": 0, "stops": 0})
        self.assertEqual(same["steps"], [])

    def test_tied_services_keep_the_first_discovered_itinerary(self):
        data = network("ABCD", west=[list("ABD")], east=[list("ACD")])
        result = ride_plan.plan(data, "A", "D")
        self.assertEqual(result["steps"][0]["line"], "west")
        self.assertEqual(result["steps"][0]["stops"], list("ABD"))

    def assert_optimal_trip(self, result, trips, paths):
        if not trips:
            self.assertEqual(result["status"], "unreachable")
            self.assertIsNone(result["cost"])
            self.assertEqual(result["steps"], [])
            return
        best = min(cost for cost, _ in trips)
        optima = {trace for cost, trace in trips if cost == best}
        same = result["from"] == result["to"]
        self.assertEqual(result["status"], "same_station" if same else "ok")
        cost = result["cost"]
        self.assertEqual((cost["boardings"], cost["walks"], cost["stops"]), best)

        # Recreate the full state path, including the exact calls used on a loop
        # or a turnback. A correct total alone doesn't guarantee a usable trip.
        trace = [result["from"]]
        for step in result["steps"]:
            self.assertEqual(step["from"], trace[-1])
            if step["kind"] == "ride":
                line, path = step["line"], step["path"]
                indices = step["stop_indices"]
                self.assertEqual(step["stops"], [paths[line][path][i] for i in indices])
                trace.extend((line, path, i) for i in indices)
            else:
                self.assertEqual(step["kind"], "walk")
            trace.append(step["to"])
        self.assertIn(tuple(trace), optima)

    def test_all_pairs_against_simple_state_paths(self):
        cases = [
            network("ABCDE", ring=[list("ABCDEA")]),
            network("ABCDE", red=[list("ABCDE"), list("ACE")]),
            network("ABCDE", red=[list("ABCBD"), ["C", "E"]]),
            network("ABCDEF", links=[["C", "B"], ["D", "E"]],
                    red=[list("AB")], blue=[list("DC")]),
            network("ABCD", blue=[list("ABD")], red=[list("ACD")]),
            network("ABCD", red=[[], ["B"], list("ABC"), list("ABD")]),
            network("ABCDE", red=[list("ABBC"), list("CDE")], links=[["A", "D"]]),
            network("ABCDE", ring=[list("ABA"), list("BCD")], links=[["C", "E"]]),
        ]
        # Vary every call on one service while keeping a branch and a walk.
        cases.extend(
            network("ABCD", local=[list(stops), ["C", "D"]], links=[["B", "C"]])
            for stops in product("ABCD", repeat=4)
        )
        for data in cases:
            original = deepcopy(data)
            ids = [s["id"] for s in data["stations"]]
            paths = {line["id"]: line["paths"] for line in data["lines"]}
            for start in ids:
                trips = simple_trips(data, start)
                for end in ids:
                    with self.subTest(paths=paths, start=start, end=end):
                        result = ride_plan.plan(data, start, end)
                        self.assertEqual((result["from"], result["to"]), (start, end))
                        self.assert_optimal_trip(result, trips[end], paths)
            self.assertEqual(data, original)


def run_cli(*args, source=""):
    return subprocess.run(
        [sys.executable, "-B", ride_plan.__file__, *args],
        input=source, text=True, capture_output=True,
    )


class CommandTests(unittest.TestCase):
    def test_help_and_example(self):
        help_text = run_cli("--help")
        self.assertEqual(help_text.returncode, 0, help_text.stderr)
        self.assertIn("network origin destination", help_text.stdout)
        self.assertIn("--json", help_text.stdout)
        sample = help_text.stdout.split("<<'JSON'\n")[1].split("\nJSON")[0]
        result = run_cli("-", "A", "C", "--json", source=sample)
        self.assertEqual(result.returncode, 0, result.stderr)
        report = json.loads(result.stdout)
        self.assertEqual(report["cost"]["boardings"], 2)
        self.assertIn("times", report["note"])
        self.assertEqual([s["path"] for s in report["steps"]], [0, 1])

    def test_directions_and_statuses(self):
        data = network("ABCDX", red=[list("ABC")], links=[["C", "D"]])
        data["stations"][1]["name"] = "广场"
        source = "\ufeff" + json.dumps(data, ensure_ascii=False)
        for target, expected in [
            ("D", ["Board 'red' path[0] at 'A'", "via '广场' ('B')", "alight at 'C'",
                   "Walk from 'C' to 'D'", "Boardings: 1", "Stops ridden: 2"]),
            ("A", ["Already at the destination", "Boardings: 0"]),
            ("X", ["Unreachable"]),
        ]:
            with self.subTest(target=target):
                result = run_cli("-", "A", target, source=source)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(result.stderr, "")
                self.assertIn("times are ignored", result.stdout)
                for text in expected:
                    self.assertIn(text, result.stdout)

    def test_file_is_only_opened_for_reading(self):
        data = network("AB", red=[["A", "B"]])
        stream = mock_open(read_data=json.dumps(data))
        output = io.StringIO()
        with patch("builtins.open", stream), redirect_stdout(output):
            ride_plan.main(["mini.json", "B", "A", "--json"])
        stream.assert_called_once_with("mini.json", encoding="utf-8-sig")
        stream.return_value.write.assert_not_called()
        self.assertEqual(json.loads(output.getvalue()), ride_plan.plan(data, "B", "A"))

    def test_bad_input_exits_with_diagnostic_only(self):
        good = network("AB", red=[["A", "B"]])
        bad_mode = deepcopy(good)
        bad_mode["lines"][0]["mode"] = []
        bad_lon = deepcopy(good)
        bad_lon["stations"][0]["lon"] = 10 ** 400
        for source, start, end, message in [
            ("{", "A", "B", "Expecting"),
            (json.dumps(good), "X", "X", "unknown station ID"),
            (json.dumps(good), "A", "X", "unknown station ID"),
            (json.dumps(network("AAB", red=[["A", "B"]])), "A", "B", "duplicate station ID"),
            (json.dumps(network("AB", red=[["A", "X"]])), "A", "B", "paths[0][1]"),
            (json.dumps(dict(good, links=[["A"]])), "A", "B", "links[0]"),
            (json.dumps(dict(good, links=[["A", "X"]])), "A", "A", "links[0][1]"),
            (json.dumps(bad_mode), "A", "B", "line mode"),
            (json.dumps(bad_lon), "A", "B", "station coordinate"),
        ]:
            with self.subTest(message=message, start=start, end=end):
                result = run_cli("-", start, end, "--json", source=source)
                self.assertEqual(result.returncode, 2)
                self.assertEqual(result.stdout, "")
                self.assertIn(message, result.stderr)
                self.assertNotIn("Traceback", result.stderr)


if __name__ == "__main__":
    unittest.main()
