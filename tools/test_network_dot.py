import sys
import unittest
from copy import deepcopy
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent.parent))
from tools import network_dot


class NetworkDotTests(unittest.TestCase):
    def test_emits_stable_nodes_and_a_coloured_service_edge(self):
        network = {
            "name": "City \"Core\"",
            "stations": [
                {"id": "b", "name": "Beta", "lon": 1, "lat": 0},
                {"id": "a", "name": "Alpha", "lon": 0, "lat": 0},
            ],
            "lines": [{
                "id": "R1",
                "name": "Red",
                "color": "#d7263d",
                "paths": [["a", "b"], ["b", "a"]],
            }],
        }
        self.assertEqual(network_dot.to_dot(network), '''graph "City \\\"Core\\\"" {
  s0 [label="Alpha"];
  s1 [label="Beta"];
  s0 -- s1 [color="#d7263d", label="R1"];
}
''')

    def test_edges_cover_shared_track_loop_and_unique_walking_links(self):
        network = {
            "name": 'Map "Q"\\',
            "stations": [
                {"id": "e", "name": 'Same "name"\\', "lon": 10, "lat": 10},
                {"id": "c", "name": "Same name", "lon": 0, "lat": 10},
                {"id": "b", "name": 'Same "name"\\', "lon": 10, "lat": 0},
                {"id": "a", "name": 'A\\B', "lon": 0, "lat": 0},
                {"id": "f", "name": "Isolated", "lon": 20, "lat": 20},
            ],
            "lines": [
                {
                    "id": "blue",
                    "short": "2",
                    "name": "Blue",
                    "color": "#0000ff",
                    "paths": [["b", "a"], ["a", "b"]],
                },
                {
                    "id": "red",
                    "short": "1",
                    "name": "Red",
                    "color": "#ff0000",
                    "paths": [["a", "b", "c", "a"], ["c", "b"]],
                },
            ],
            "links": [["b", "a"], ["a", "b"], ["a", "e"], ["e", "a"]],
        }
        expected = '\n'.join([
            r'graph "Map \"Q\"\\" {',
            r'  s0 [label="A\\B"];',
            r'  s1 [label="Same \"name\"\\"];',
            r'  s2 [label="Same name"];',
            r'  s3 [label="Same \"name\"\\"];',
            r'  s4 [label="Isolated"];',
            r'  s0 -- s1 [color="#ff0000:#0000ff", label="1, 2"];',
            r'  s0 -- s2 [color="#ff0000", label="1"];',
            r'  s1 -- s2 [color="#ff0000", label="1"];',
            r'  s0 -- s1 [color="#777777", style=dashed, label="walk"];',
            r'  s0 -- s3 [color="#777777", style=dashed, label="walk"];',
            r'}',
        ]) + '\n'
        self.assertEqual(network_dot.to_dot(network), expected)

        reordered = deepcopy(network)
        reordered["stations"].reverse()
        reordered["lines"].reverse()
        reordered["lines"][0]["paths"].reverse()
        reordered["links"].reverse()
        self.assertEqual(network_dot.to_dot(reordered), expected)

    def test_unknown_station_reports_the_exact_path(self):
        network = {
            "name": "Test",
            "stations": [{"id": "a", "name": "A"}],
            "lines": [{
                "id": "L",
                "name": "Line",
                "color": "#123456",
                "paths": [["a"], ["a", "missing"]],
            }],
        }
        with self.assertRaisesRegex(
            network_dot.NetworkError,
            r"lines\[0\]\.paths\[1\]\[1\].*missing",
        ):
            network_dot.to_dot(network)


if __name__ == "__main__":
    unittest.main()
