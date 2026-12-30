import json
import random
import subprocess
import sys
import unittest
from copy import deepcopy
from itertools import combinations
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent.parent))
from tools import weak_links


def network(stations, **lines):
    return {
        "name": "Test",
        "stations": [
            {"id": key, "name": key, "lat": 0, "lon": i % 180}
            for i, key in enumerate(stations)
        ],
        "lines": [
            {"id": key, "name": key, "color": "#123456", "paths": paths}
            for key, paths in lines.items()
        ],
    }


def run_cli(data, *options):
    return subprocess.run(
        [sys.executable, "-B", weak_links.__file__, "-", *options],
        input=json.dumps(data), capture_output=True, text=True,
    )


def components(stations, edges):
    """Rebuild connectivity from the surviving stations and edges."""
    neighbors = {station: set() for station in stations}
    for a, b, _ in edges:
        if a in neighbors and b in neighbors:
            neighbors[a].add(b)
            neighbors[b].add(a)
    unseen = set(stations)
    while unseen:
        group = {unseen.pop()}
        pending = list(group)
        while pending:
            found = neighbors[pending.pop()] & unseen
            pending.extend(found)
            unseen.difference_update(found)
            group.update(found)
        yield group


def by_removal(stations, edges, include_walks):
    groups = list(components(stations, edges))
    original = {station: group for group in groups for station in group}
    bridges = []
    points = []
    for edge in sorted(edges):
        a, b, kind = edge
        sizes = sorted(map(len, components(original[a], edges.keys() - {edge})))
        if len(sizes) > 1:
            bridges.append({
                "stations": [a, b], "kind": kind, "lines": edges[edge], "part_sizes": sizes,
            })
    for station in sorted(stations):
        sizes = sorted(map(len, components(original[station] - {station}, edges)))
        if len(sizes) > 1:
            lines = set()
            for (a, b, _), carriers in edges.items():
                if station in (a, b):
                    lines.update(carriers)
            points.append({"station": station, "lines": sorted(lines), "part_sizes": sizes})
    return {
        "include_walks": include_walks,
        "component_sizes": sorted(map(len, groups)),
        "bridges": bridges,
        "articulation_points": points,
    }


class WeakLinksTests(unittest.TestCase):
    def test_chain_across_lines_excludes_unrelated_station(self):
        data = network("abcx", red=[["a", "b"]], blue=[["b", "c"]])
        self.assertEqual(weak_links.analyze(data), {
            "include_walks": False,
            "component_sizes": [1, 3],
            "bridges": [
                {"stations": ["a", "b"], "kind": "rail", "lines": ["red"], "part_sizes": [1, 2]},
                {"stations": ["b", "c"], "kind": "rail", "lines": ["blue"], "part_sizes": [1, 2]},
            ],
            "articulation_points": [
                {"station": "b", "lines": ["blue", "red"], "part_sizes": [1, 1]},
            ],
        })

    def test_ring_and_isolated_stations(self):
        data = network("abcdef", red=[list("abcda"), ["e"], ["f", "f"]])
        self.assertEqual(weak_links.analyze(data), {
            "include_walks": False, "component_sizes": [1, 1, 4],
            "bridges": [], "articulation_points": [],
        })

    def test_same_track_in_both_directions_and_multiple_services(self):
        data = network("ab", red=[list("aab"), list("ba")], blue=[list("ba")])
        report = weak_links.analyze(data)
        self.assertEqual(report["bridges"], [{
            "stations": ["a", "b"], "kind": "rail",
            "lines": ["blue", "red"], "part_sizes": [1, 1],
        }])
        self.assertEqual(report["articulation_points"], [])

    def test_rings_sharing_one_station(self):
        data = network("abcdef", red=[list("abca")], blue=[list("adefa")])
        for stations in (data["stations"], data["stations"][::-1]):
            # Exercise both a search root and a non-root at the interchange.
            data["stations"] = stations
            report = weak_links.analyze(data)
            self.assertEqual(report["bridges"], [])
            self.assertEqual(report["articulation_points"], [
                {"station": "a", "lines": ["blue", "red"], "part_sizes": [2, 3]},
            ])

    def test_walking_detour_and_parallel_edge(self):
        data = network("abc", red=[list("abc")])
        data["links"] = [["a", "c"]]
        self.assertEqual(len(weak_links.analyze(data)["bridges"]), 2)
        self.assertEqual(weak_links.analyze(data, include_walks=True), {
            "include_walks": True, "component_sizes": [3],
            "bridges": [], "articulation_points": [],
        })
        data["links"] = [["b", "a"]]
        self.assertEqual(weak_links.analyze(data, include_walks=True), {
            "include_walks": True, "component_sizes": [3],
            "bridges": [
                {"stations": ["b", "c"], "kind": "rail", "lines": ["red"], "part_sizes": [1, 2]},
            ],
            "articulation_points": [
                {"station": "b", "lines": ["red"], "part_sizes": [1, 1]},
            ],
        })

    def test_distinct_walks_at_a_station_without_trains(self):
        data = network("abcde", red=[list("ab")])
        data["links"] = [list(pair) for pair in ("bc", "cb", "cc", "dc", "ce")]
        report = weak_links.analyze(data, include_walks=True)
        self.assertEqual(report["bridges"], [
            {"stations": ["a", "b"], "kind": "rail", "lines": ["red"], "part_sizes": [1, 4]},
            {"stations": ["b", "c"], "kind": "walk", "lines": [], "part_sizes": [2, 3]},
            {"stations": ["c", "d"], "kind": "walk", "lines": [], "part_sizes": [1, 4]},
            {"stations": ["c", "e"], "kind": "walk", "lines": [], "part_sizes": [1, 4]},
        ])
        self.assertEqual(report["articulation_points"], [
            {"station": "b", "lines": ["red"], "part_sizes": [1, 3]},
            {"station": "c", "lines": [], "part_sizes": [1, 1, 2]},
        ])

    def test_cli_output_does_not_depend_on_input_order(self):
        data = network("abcdefg", red=[list("abc"), list("cd")], blue=[list("cbf")])
        data["links"] = [list("ac"), list("de")]
        other = deepcopy(data)
        other["stations"].reverse()
        other["lines"].reverse()
        other["links"].reverse()
        for link in other["links"]:
            link.reverse()
        for line in other["lines"]:
            line["paths"].reverse()
            for path in line["paths"]:
                path.reverse()
        for options in ([], ["--json"]):
            first = run_cli(data, "--include-walks", *options)
            second = run_cli(other, "--include-walks", *options)
            self.assertEqual(first.returncode, 0, first.stderr)
            self.assertEqual(second.returncode, 0, second.stderr)
            self.assertEqual(first.stdout, second.stdout)
            if options:
                expected = weak_links.analyze(data, include_walks=True)
                self.assertEqual(json.loads(first.stdout), expected)
            else:
                self.assertIn("walk 'd' -- 'e'", first.stdout)
                self.assertIn("Articulation points", first.stdout)

    def test_cli_rejects_bad_references_even_when_walks_are_off(self):
        for data, location in [
            (network("ab", red=[["missing"]]), "paths[0][0]"),
            (network("ab", red=[["a", {}]]), "paths[0][1]"),
            (dict(network("ab"), links=[["a", "missing"]]), "links[0][1]"),
            (dict(network("ab"), links=[["a"]]), "links[0]"),
            (network("aa"), "stations[1]"),
        ]:
            with self.subTest(location=location):
                result = run_cli(data, "--json")
                self.assertNotEqual(result.returncode, 0)
                self.assertEqual(result.stdout, "")
                self.assertIn(location, result.stderr)
                self.assertNotIn("Traceback", result.stderr)

    def test_chain_longer_than_the_recursion_limit(self):
        stops = [str(i) for i in range(sys.getrecursionlimit() + 10)]
        result = weak_links.analyze(network(stops, red=[stops]))
        self.assertEqual(len(result["bridges"]), len(stops) - 1)
        self.assertEqual(len(result["articulation_points"]), len(stops) - 2)

    def test_random_networks_against_removing_every_edge_and_station(self):
        rng = random.Random(7421)
        for case in range(100):
            stations = "abcdefgh"[:rng.randint(1, 8)]
            paths = {"red": [], "green": [], "blue": []}
            rails = {}
            walks = {}
            # Generate physical edges first, independently of the path parser.
            for a, b in combinations(stations, 2):
                if rng.random() < 0.3:
                    carriers = rng.sample(list(paths), rng.randint(1, len(paths)))
                    rails[a, b, "rail"] = sorted(carriers)
                    for line in carriers:
                        paths[line].append(rng.sample([a, b], 2))
                if rng.random() < 0.2:
                    walks[a, b, "walk"] = []
            data = network(stations, **paths)
            data["links"] = [[a, b] for a, b, _ in walks]
            for include_walks in (False, True):
                with self.subTest(case=case, include_walks=include_walks):
                    edges = {**rails, **walks} if include_walks else rails
                    self.assertEqual(
                        weak_links.analyze(data, include_walks=include_walks),
                        by_removal(stations, edges, include_walks),
                    )


if __name__ == "__main__":
    unittest.main()
