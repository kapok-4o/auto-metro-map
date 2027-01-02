"""Check geometry and acceptance rules without a timed city benchmark."""

import json
import unittest
from importlib.util import find_spec
from itertools import pairwise
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

from .directions import Directions, Layout, ordered_choices, turn
from .network import Network, Pair, Point, direction
from .output import route_data, save

HAS_SOLVER = all(find_spec(name) for name in ("highspy", "numpy", "scipy"))
if HAS_SOLVER:
    from .clearance import Clearance
    from .model import RouteModel
    from .optimize import Optimizer
    from .search import Search

ROOT = Path(__file__).resolve().parents[2]


def fixture(
    points: list[Point], paths: list[list[int]], links: tuple[Pair, ...] = ()
) -> Network:
    """A small graph in mathematical coordinates, with one service per path."""
    nodes = [
        dict(id=i, stations=[str(i)], crossing=False, at=[x, -y], geographic_at=[x, y])
        for i, (x, y) in enumerate(points)
    ]
    rotation: list[list[int]] = [[] for _ in points]
    lines, edges = [], []
    for i, path in enumerate(paths):
        lines.append(dict(id=str(i), paths=[list(map(str, path))]))
        for a, b in pairwise(path):
            for v in (a, b):
                rotation[v].append(len(edges))
            edges.append(dict(
                id=len(edges), ends=[a, b], lines=[str(i)],
                path=[nodes[a]["at"], nodes[b]["at"]],
            ))
    route = dict(nodes=nodes, edges=edges, links=list(links), rotation=rotation)
    return Network.from_data(dict(lines=lines), route)


def small_city(city: str) -> Network:
    """Use real single-line services with a fixed one-turn test drawing."""
    network = json.loads((ROOT / "examples" / f"{city}.json").read_bytes())
    line = network["lines"][0]
    stops = line["paths"][0]
    points = [(2 * i, 2 * max(0, i - 1)) for i in range(len(stops))]
    route = fixture(points, [list(range(len(stops)))]).route
    for node, station in zip(route["nodes"], stops):
        node["stations"] = [station]
    for edge in route["edges"]:
        edge["lines"] = [line["id"]]
    return Network.from_data(network, route)


class SkeletonTests(unittest.TestCase):
    def test_split_preserves_existing_turns(self) -> None:
        graph = fixture([(0, 0), (2, 0), (2, 2), (4, 2), (4, 4)], [[0, 1, 2, 3, 4]])
        data = Directions(graph)
        self.assertEqual([s.edges for s in data.segments], [[0, 1], [2, 3]])
        self.assertEqual(data.initial.bends, [(2, 0), (4, 2)])
        for node, choice in data.initial.choices.items():
            self.assertIn(choice, data.costs[node])
        for segment in data.segments:
            headings = [direction(graph.points[a], graph.points[b]) for a, b in pairwise(segment.nodes)]
            self.assertLessEqual(sum(a != b for a, b in pairwise(headings)), 1)

    def test_multiple_bends_inside_one_exported_edge(self) -> None:
        graph = fixture([(0, 0), (5, 2)], [[0, 1]])
        graph.route["edges"][0]["path"] = [[0, 0], [2, 0], [2, -2], [5, -2]]
        data = Directions(Network.from_data(dict(lines=graph.lines), graph.route))
        self.assertEqual(len(data.segments), 2)
        self.assertEqual(route_data(data, data.initial), graph.route)

    def test_rotation_can_wrap_but_never_reverse(self) -> None:
        original = (7, 0, 2, 5)
        options = ordered_choices(original, [dict.fromkeys(range(8), 0)] * 4, [(0, 1)])
        self.assertIn(original, options)  # Even the existing acute angle is feasible.
        self.assertGreater(len(options), 1)
        for row in options:
            self.assertEqual(len(set(row)), 4)
            self.assertEqual(sum((b - a) % 8 for a, b in pairwise(row + row[:1])), 8)

    def test_disconnected_ring_counts_closing_turn(self) -> None:
        graph = fixture(
            [(0, 0), (2, 0), (4, 0), (6, 0), (6, 2), (4, 2)],
            [[0, 1], [2, 3, 4, 5, 2]],
        )
        data = Directions(graph)
        self.assertEqual(sum(len(s.edges) for s in data.segments), 5)
        self.assertEqual(sum(data.pairs[2].values()), 1)
        self.assertEqual(abs(turn(*data.initial.choices[2])), 2)

    def test_interrupted_write_keeps_last_complete_file(self) -> None:
        with TemporaryDirectory(dir=".") as folder:
            path = Path(folder) / "out.json"
            original = small_city("vienna").route
            save(path, original)
            with patch("json.dump", side_effect=KeyboardInterrupt):
                with self.assertRaises(KeyboardInterrupt):
                    save(path, {})
            self.assertEqual(json.loads(path.read_bytes()), original)
            self.assertEqual(list(path.parent.iterdir()), [path])


@unittest.skipUnless(HAS_SOLVER, "optional straightening dependencies are absent")
class OptimizationTests(unittest.TestCase):
    def test_original_geometry_fits(self) -> None:
        graph = fixture([(0, 0), (2, 0), (2, 2), (4, 2), (4, 4)], [[0, 1, 2, 3, 4]])
        data = Directions(graph)
        problem = RouteModel(data, data.initial, frozenset(), frozenset(data.nodes))
        for node, columns in problem.positions.items():
            for column, value in zip(columns, graph.points[node]):
                problem.model.row([(column, 1)], value, value)
        solution = problem.model.solve(float("inf"))
        self.assertIsNotNone(solution)
        self.assertEqual(problem.layout(solution[0]), data.initial)

    def test_walking_transfer_across_window_boundary(self) -> None:
        graph = fixture(
            [(0, 0), (2, 0), (4, 0), (2, 2), (4, 2)],
            [[0, 1, 2], [3, 4]], ((1, 3),),
        )
        data = Directions(graph)
        self.assertIn(1, data.nodes)
        problem = RouteModel(data, data.initial, frozenset(), frozenset([0, 1, 2]))
        self.assertIsNotNone(problem.model.solve(float("inf")))
        # Shift the entire lower line down. Segment lengths alone would allow it.
        problem.model.row([(problem.positions[1][1], 1)], -2, -2)
        self.assertIsNone(problem.model.solve(float("inf")))

    def test_crossings_and_contacts_rejected(self) -> None:
        data = Directions(fixture([(0, 0), (4, 0), (2, 1), (2, 5)], [[0, 1], [2, 3]]))
        check = Clearance(data)
        initial = data.initial
        self.assertFalse(check.collisions(initial, check.signed(initial)))
        for y in (-2, 0):
            points = initial.points | {2: (2, y), 3: (2, y + 4)}
            layout = Layout(initial.choices, points, [(2, 0), (2, y + 2)])
            self.assertTrue(check.collisions(layout, check.signed(layout)))

    def test_only_cheaper_complete_layouts_are_accepted(self) -> None:
        for city in ("vienna", "chengdu", "london"):
            with self.subTest(city=city):
                data = Directions(small_city(city))
                accepted = []
                Search(data).run(float("inf"), 1, accepted.append)
                self.assertTrue(accepted)
                for previous, current in pairwise(accepted):
                    self.assertLess(current.cost, previous.cost)
                check = Clearance(data)
                for result in accepted:
                    self.assertFalse(check.collisions(result.layout, check.signed(result.layout)))
                    route = route_data(data, result.layout)
                    self.assertEqual(route["rotation"], data.graph.route["rotation"])
                    for edge in route["edges"]:
                        a, b = edge["ends"]
                        self.assertEqual(edge["path"][0], route["nodes"][a]["at"])
                        self.assertEqual(edge["path"][-1], route["nodes"][b]["at"])

    def test_diagonal_leg_is_flattened_when_free(self) -> None:
        data = Directions(fixture([(0, 0), (3, 3)], [[0, 1]]), split_mode="coarse")
        result = Optimizer(data).fit(
            data.initial, float("inf"), frozenset(data.nodes), seconds=5
        )
        self.assertIsNotNone(result)
        self.assertEqual(data.diagonal_fraction(result.layout), 0.0)

    def test_trunk_turn_wins_against_branch_turn(self) -> None:
        graph = fixture(
            [(0, 0), (2, 2), (4, 0), (6, 2), (8, 0), (2, 5), (4, 5), (6, 5)],
            [[0, 1, 2, 3, 4], [5, 1], [6, 2], [7, 3]],
        )
        data = Directions(graph, split_mode="coarse")
        choice = min(data.costs[2], key=data.costs[2].get)
        main_arms = [data.index[arm] for arm in data.arms[2][:2]]
        self.assertEqual(turn(choice[main_arms[0]], choice[main_arms[1]]), 0)

    def test_line_pull_flattens_a_four_turn_chain(self) -> None:
        graph = fixture(
            [(0, 0), (2, 2), (4, 0), (6, 2), (8, 0), (10, 2), (2, 5), (4, 5),
             (6, 5), (8, 5)],
            [[0, 1, 2, 3, 4, 5], [6, 1], [7, 2], [8, 3], [9, 4]],
        )
        data = Directions(graph, split_mode="coarse")
        search = Search(data, pull_lines=True)
        candidates = search._pull_candidates(data.initial)
        candidate = max(candidates, key=lambda item: len(item.nodes))
        result = Optimizer(data).fit(
            data.initial,
            float("inf"),
            candidate.nodes,
            seconds=10,
            limits=candidate.limits,
            movable=frozenset(data.nodes),
        )
        self.assertIsNotNone(result)
        self.assertEqual(data.diagonal_fraction(result.layout), 0.0)

    def test_coarse_route_can_start_the_fine_split(self) -> None:
        graph = fixture(
            [(0, 0), (2, 0), (4, 0), (6, 0), (8, 0), (0, 2), (8, 2)],
            [[0, 1, 2, 3, 4], [5, 0], [6, 4]],
        )
        coarse = Directions(graph, split_mode="coarse")
        route = route_data(coarse, coarse.initial)
        fine_graph = Network.from_data(dict(lines=coarse.graph.lines), route)
        fine = Directions(fine_graph, split_mode="fine")
        self.assertLess(len(coarse.segments), len(fine.segments))
        result = Optimizer(fine).fit(fine.initial, float("inf"), seconds=5)
        self.assertIsNotNone(result)


if __name__ == "__main__":
    unittest.main()
