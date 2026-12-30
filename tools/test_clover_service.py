"""Through services on four triangular loops sharing only station 0."""

import sys
import unittest
from itertools import permutations
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent.parent))
from tools import service_diff


# The smallest outer station is visited second on its loop, so the
# lexicographically first undirected trip runs in the opposite direction.
LOOPS = ("21", "34", "56", "78")


def trip(order):
    return list("0" + "0".join(order) + "0")


def network(paths):
    return {
        "stations": [{"id": key, "name": key} for key in "012345678"],
        "lines": [{"id": "clover", "name": "Clover", "paths": paths}],
    }


def variants(path, directed):
    """Try every station as the start, including every visit to the hub."""
    for i in range(len(path) - 1):
        closed = path[i:-1] + path[:i + 1]
        yield closed
        if not directed:
            yield closed[::-1]


def directed_segments(path):
    return sorted([a, b] for a, b in zip(path, path[1:]))


class CloverServiceTests(unittest.TestCase):
    maxDiff = None

    def check_report(self, order, directed, before, after, *, service=None, paths=None):
        with self.subTest(order=order, directed=directed, before="".join(before),
                          after=["".join(path) for path in after]):
            report = service_diff.compare(network([before]), network(after), directed=directed)
            self.assertEqual(report["service_changes"], [service] if service else [])
            self.assertEqual(report["path_changes"], [paths] if paths else [])
            self.assertEqual(report["directed"], directed)
            for table in ("stations", "lines"):
                self.assertEqual(report[table], {"added": [], "removed": [], "renamed": []})

    def test_loop_permutations(self):
        for directed in (False, True):
            for old in permutations(LOOPS):
                before = trip(old)
                equivalent = list(variants(before, directed))
                for new in permutations(LOOPS):
                    after = trip(new)
                    expected = None
                    if after not in equivalent:
                        expected = {
                            "id": "clover",
                            "removed": [min(equivalent)],
                            "added": [min(variants(after, directed))],
                        }
                    self.check_report(f"{old} -> {new}", directed, before, [after],
                                      paths=expected)

    def test_every_start_and_full_reversal(self):
        for order in permutations(LOOPS):
            before = trip(order)
            # No triangle contains both directions of any edge.
            reversal = {
                "id": "clover",
                "stops": {"added": [], "removed": []},
                "segments": {
                    "removed": directed_segments(before),
                    "added": directed_segments(before[::-1]),
                },
            }
            for rotated in variants(before, directed=True):
                for directed in (False, True):
                    self.check_report(order, directed, before, [rotated])
                    self.check_report(order, directed, before, [rotated[::-1]],
                                      service=reversal if directed else None)

    def test_duplicate_stops_and_trips(self):
        for order in permutations(LOOPS):
            before = trip(order)
            repeated = [stop for stop in before for _ in range(2)]
            for directed in (False, True):
                self.check_report(order, directed, before, [repeated])
                self.check_report(order, directed, before, [before, before])
                self.check_report(order, directed, before, [repeated, repeated, before])


if __name__ == "__main__":
    unittest.main(failfast=True)
