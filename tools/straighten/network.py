"""Read an exported route and trace passenger services through its graph."""

import json
import math
from collections import defaultdict, deque
from dataclasses import dataclass
from pathlib import Path
from typing import Any

Point = tuple[float, float]
Pair = tuple[int, int]
Step = tuple[int, int, int]  # edge, from, to
Document = dict[str, Any]

# Work with y up, like geographic_at. Octants increase counterclockwise.
VECTORS = ((1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1))


def bearing(a: Point, b: Point) -> float:
    return math.atan2(b[1] - a[1], b[0] - a[0]) / (math.pi / 4)


def distance(a: Point, b: Point) -> float:
    """Length in grid steps, counting a diagonal step as one."""
    return max(abs(a[0] - b[0]), abs(a[1] - b[1]))


def direction(a: Point, b: Point) -> int:
    return round(bearing(a, b)) % 8


@dataclass(frozen=True)
class Edge:
    ends: Pair
    lines: frozenset[str]
    path: tuple[Point, ...]

    def other(self, node: int) -> int:
        return self.ends[1] if node == self.ends[0] else self.ends[0]

    def from_node(self, node: int) -> tuple[Point, ...]:
        return self.path if node == self.ends[0] else self.path[::-1]

    def heading(self, node: int) -> int:
        start, next_point = self.from_node(node)[:2]
        return direction(start, next_point)


@dataclass
class Network:
    route: Document
    lines: list[Document]
    points: list[Point]
    geographic: list[Point]
    crossings: set[int]
    links: list[Pair]
    rotation: list[list[int]]
    edges: list[Edge]
    # Each exported edge may need several internal edges. Keep their order.
    parts: list[list[int]]

    @classmethod
    def load(cls, network: Path, route: Path) -> "Network":
        return cls.from_data(json.loads(network.read_bytes()), json.loads(route.read_bytes()))

    @classmethod
    def from_data(cls, network: Document, route: Document) -> "Network":
        nodes = route["nodes"]
        if [node["id"] for node in nodes] != list(range(len(nodes))):
            raise ValueError("expected route nodes in ID order")
        points = [(n["at"][0], -n["at"][1]) for n in nodes]
        geographic = [(n["geographic_at"][0], n["geographic_at"][1]) for n in nodes]
        crossings = {n["id"] for n in nodes if n["crossing"]}
        rotation = [list(row) for row in route["rotation"]]
        edges: list[Edge] = []
        parts: list[list[int]] = []
        for index, raw in enumerate(route["edges"]):
            if raw["id"] != index:
                raise ValueError("expected route edges in ID order")
            start, end = raw["ends"]
            lines = frozenset(raw["lines"])
            path: list[Point] = []
            for x, y in raw["path"]:
                point = (x, -y)
                if path and distance(path[-1], point) < 1e-8:
                    continue
                if len(path) >= 2 and direction(*path[-2:]) == direction(path[-1], point):
                    path.pop()
                path.append(point)
            if len(path) < 2 or path[0] != points[start] or path[-1] != points[end]:
                raise ValueError(f"invalid path for edge {index}")

            # Add temporary vertices only when one bend cannot express the edge.
            group = []
            while len(path) > 3:
                vertex = len(points)
                points.append(path[2])
                geographic.append(geographic[end])
                group.append(len(edges))
                rotation.append([len(edges), len(edges) + 1])
                edges.append(Edge((start, vertex), lines, tuple(path[:3])))
                start, path = vertex, path[2:]
            group.append(len(edges))
            parts.append(group)
            edges.append(Edge((start, end), lines, tuple(path)))

        for node in range(len(nodes)):
            row = rotation[node]
            for i, edge in enumerate(row):
                side = 0 if route["edges"][edge]["ends"][0] == node else -1
                row[i] = parts[edge][side]
            # The file stores cyclic order. Normalize its orientation internally.
            headings = [edges[e].heading(node) for e in row]
            if len(set(headings)) != len(row):
                raise ValueError(f"overlapping departures at node {node}")
            if len(row) > 2:
                winding = sum((b - a) % 8 for a, b in zip(headings, headings[1:] + headings[:1]))
                if winding > 8:
                    row.reverse()
        return cls(
            route, network["lines"], points, geographic, crossings,
            [(a, b) for a, b in route["links"]], rotation, edges, parts,
        )

    def service_pairs(self, arms: dict[Pair, int]) -> dict[str, list[tuple[int, Pair]]]:
        """Return each through movement once per line, excluding branch turns."""
        station = {s: n["id"] for n in self.route["nodes"] for s in n["stations"]}
        pairs: dict[str, list[tuple[int, Pair]]] = {}
        for line in sorted(self.lines, key=lambda item: item["id"]):
            graph: dict[int, list[Pair]] = defaultdict(list)
            for index, edge in enumerate(self.edges):
                if line["id"] in edge.lines:
                    a, b = edge.ends
                    graph[a].append((b, index))
                    graph[b].append((a, index))
            seen: set[tuple[int, Pair]] = set()
            for path in line["paths"]:
                steps: list[Step] = []
                for src, dst in zip(path, path[1:]):
                    a, b = station.get(src), station.get(dst)
                    if a is not None and b is not None and a != b:
                        steps.extend(_trace(graph, a, b))
                if steps and path[0] == path[-1]:
                    steps.append(steps[0])
                for (e, _, v), (f, w, _) in zip(steps, steps[1:]):
                    if v == w and e != f and (v, e) in arms and (v, f) in arms:
                        i, j = arms[v, e], arms[v, f]
                        seen.add((v, (min(i, j), max(i, j))))
            pairs[line["id"]] = sorted(seen)
        return pairs

    def services(self, arms: dict[Pair, int]) -> dict[int, list[Pair]]:
        """Count each through movement once per line, excluding branch turns."""
        pairs: dict[int, list[Pair]] = defaultdict(list)
        for movements in self.service_pairs(arms).values():
            for node, pair in movements:
                pairs[node].append(pair)
        return pairs


def _trace(graph: dict[int, list[Pair]], start: int, end: int) -> list[Step]:
    """Consecutive served stations may have unserved crossings between them."""
    previous: dict[int, Pair] = {}
    queue = deque([start])
    while queue and end not in previous:
        node = queue.popleft()
        for other, edge in graph[node]:
            if other != start and other not in previous:
                previous[other] = (node, edge)
                queue.append(other)
    steps = []
    while end in previous:
        node, edge = previous[end]
        steps.append((edge, node, end))
        end = node
    return steps[::-1]
