"""Run python3 -B tools/test_starter_net.py from the repository root."""

import json
import shlex
import subprocess
import sys
import unittest
from collections import defaultdict


def run_cli(*args):
    return subprocess.run(
        [sys.executable, "-B", "tools/starter_net.py", *args],
        capture_output=True,
    )


def connections(network):
    neighbours = defaultdict(set)
    services = defaultdict(set)
    for line in network["lines"]:
        for path in line["paths"]:
            for stop in path:
                services[stop].add(line["id"])
            for a, b in zip(path, path[1:]):
                neighbours[a].add(b)
                neighbours[b].add(a)
    endpoints = {stop for stop, adjacent in neighbours.items() if len(adjacent) == 1}
    transfers = {stop for stop, lines in services.items() if len(lines) > 1}
    return endpoints, transfers


class StarterNetTest(unittest.TestCase):
    def output(self, *args):
        result = run_cli(*args)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stderr, b"")
        return result.stdout

    def rejected(self, *args, message):
        result = run_cli(*args)
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(result.stdout, b"")
        self.assertIn(message, result.stderr.decode())
        self.assertNotIn(b"Traceback", result.stderr)

    def test_straight_runs_east_from_the_origin(self):
        network = json.loads(self.output("straight", "--stations", "5", "--origin", "-2.5", "8.75"))
        line, = network["lines"]
        path, = line["paths"]
        self.assertEqual(path, ["s1", "s2", "s3", "s4", "s5"])
        self.assertEqual(connections(network), ({"s1", "s5"}, set()))
        points = [(s["lon"], s["lat"]) for s in network["stations"]]
        self.assertEqual(points[0], (-2.5, 8.75))
        self.assertEqual({lat for lon, lat in points}, {8.75})
        self.assertEqual(points, sorted(points))

    def test_branch_joins_the_trunk_at_an_interior_stop(self):
        network = json.loads(self.output("branch", "--stations", "7"))
        line, = network["lines"]
        trunk, spur = line["paths"]
        self.assertIn(spur[0], trunk[1:-1])
        self.assertEqual(set(trunk) & set(spur), {spur[0]})
        self.assertEqual(connections(network), ({"s1", "s5", "s7"}, set()))
        self.assertEqual({s["id"] for s in network["stations"]}, set(trunk + spur))

    def test_ring_closes_once_and_has_two_distinct_transfers(self):
        network = json.loads(self.output("ring", "--stations", "9"))
        loop, across = network["lines"]
        ring, = loop["paths"]
        crossing, = across["paths"]
        self.assertEqual(ring[-1], ring[0])
        self.assertEqual(len(set(ring)), len(ring) - 1)
        self.assertEqual((crossing[0], crossing[-1]), ("s7", "s9"))
        self.assertEqual(connections(network), ({"s7", "s9"}, {"s1", "s4"}))

    def test_both_transfers_keep_the_crossing_latitude(self):
        network = json.loads(self.output("ring", "--origin", "10", "33.87654321"))
        crossing, = network["lines"][1]["paths"]
        latitudes = {s["lat"] for s in network["stations"] if s["id"] in crossing}
        self.assertEqual(latitudes, {33.87654321})

    def test_help_examples_round_trip_through_web_parser(self):
        help_text = self.output("--help").decode()
        examples = [shlex.split(row) for row in help_text.splitlines() if row.strip().startswith("python3 ")]
        self.assertCountEqual([cmd[2] for cmd in examples], ["straight", "branch", "ring"])
        for cmd in examples:
            with self.subTest(example=cmd):
                self.assertEqual(cmd[:2], ["python3", "tools/starter_net.py"])
                data = self.output(*cmd[2:])
                check = subprocess.run(
                    ["node", "--experimental-strip-types", "--input-type=module", "-e", """
                        import { readFileSync } from 'node:fs'
                        import { firstUnservedStation, parseNetwork } from './web/src/network.ts'
                        const map = parseNetwork(readFileSync(0, 'utf8'))
                        const missing = firstUnservedStation(map)
                        if (missing) throw new Error(missing)
                        process.stdout.write(JSON.stringify(map))
                    """],
                    input=data, capture_output=True,
                )
                self.assertEqual(check.returncode, 0, check.stderr)
                self.assertEqual(json.loads(check.stdout), {**json.loads(data), "links": []})

    def test_seed_reproduces_bytes_between_processes(self):
        for shape in ("straight", "branch", "ring"):
            with self.subTest(shape=shape):
                data = self.output(shape, "--seed", "42")
                self.assertEqual(data, self.output(shape, "--seed", "42"))
                other = self.output(shape, "--seed", "43")
                self.assertNotEqual(json.loads(data)["stations"], json.loads(other)["stations"])

    def test_size_limits_count_distinct_served_stations(self):
        for shape, minimum in (("straight", 2), ("branch", 4), ("ring", 6)):
            for size in (minimum, 64):
                with self.subTest(shape=shape, size=size):
                    network = json.loads(self.output(shape, "--stations", str(size), "--origin", "1", "-3"))
                    stops = network["stations"]
                    self.assertEqual((stops[0]["lon"], stops[0]["lat"]), (1, -3))
                    self.assertEqual(len(stops), size)
                    self.assertEqual(len({s["name"] for s in stops}), size)
                    self.assertEqual(len({(s["lon"], s["lat"]) for s in stops}), size)
                    ids = {s["id"] for s in stops}
                    self.assertEqual(len(ids), size)
                    lines = network["lines"]
                    self.assertEqual(len({line["color"] for line in lines}), len(lines))
                    self.assertEqual(ids, {s for line in lines for path in line["paths"] for s in path})
            for size in (minimum - 1, 65):
                with self.subTest(shape=shape, size=size):
                    self.rejected(shape, "--stations", str(size), message="--stations")

    def test_coordinate_limits_apply_to_the_whole_network(self):
        self.output("straight", "--stations", "2", "--origin", "179.99", "90")
        self.output("straight", "--origin", "-180", "-90")
        for shape, lon, lat, field in (
            ("straight", "-181", "0", "longitude"),
            ("straight", "0", "91", "latitude"),
            ("branch", "nan", "0", "longitude"),
            ("ring", "0", "inf", "latitude"),
            ("straight", "179.999", "0", "longitude"),
            ("branch", "0", "89.999", "latitude"),
            ("ring", "-179.999", "0", "longitude"),
            ("ring", "0", "-89.999", "latitude"),
        ):
            with self.subTest(shape=shape, lon=lon, lat=lat):
                self.rejected(shape, "--origin", lon, lat, message=field)

    def test_invalid_arguments(self):
        self.rejected("unknown", message="unknown")
        self.rejected("ring", "--stations", "2.5", message="--stations")
        self.rejected("branch", "--seed", "abc", message="--seed")
        self.rejected("straight", "--origin", "10", message="--origin")


if __name__ == "__main__":
    unittest.main()
