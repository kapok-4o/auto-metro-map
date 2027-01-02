"""Contract ordinary stops, keeping a faithful two-arm representation."""

from dataclasses import dataclass
from itertools import pairwise

from .network import Network, Pair, Point, direction, distance
from .constants import FINE_SPLIT_LENGTH, TAIL_FINE_SPLIT_LENGTH, TAIL_RETENTION


@dataclass(frozen=True)
class Segment:
    nodes: list[int]
    edges: list[int]
    lines: frozenset[str]
    bend: Point
    length: float
    crossing: bool
    tail: bool

    @property
    def ends(self) -> Pair:
        return self.nodes[0], self.nodes[-1]

    @property
    def minimum(self) -> float:
        spacing = 0.55 if self.crossing else 1.0
        retention = TAIL_RETENTION if self.tail else 0.8
        return min(0.999 * self.length, max(spacing * len(self.edges), retention * self.length))


def midpoint(a: Point, b: Point) -> Point:
    return (a[0] + b[0]) / 2, (a[1] + b[1]) / 2


def _split(graph: Network, nodes: list[int], edges: list[int], mode: str) -> list[Segment]:
    cuts = [0]
    previous = None
    turns = 0
    for index, (node, edge) in enumerate(zip(nodes, edges)):
        path = graph.edges[edge].from_node(node)
        headings = [direction(a, b) for a, b in pairwise(path)]
        internal = len(headings) - 1  # Collinear vertices were removed on input.
        joint = previous is not None and previous != headings[0]
        if turns + internal + joint > 1:
            cuts.append(index)
            turns = internal  # The turn at the new endpoint now belongs to the node.
        else:
            turns += internal + joint
        previous = headings[-1]
    cuts.append(len(edges))

    if mode == "fine":
        extra = []
        for a, b in pairwise(cuts):
            terminal = len(graph.rotation[nodes[a]]) == 1 or len(graph.rotation[nodes[b]]) == 1
            if (b - a >= FINE_SPLIT_LENGTH and not terminal) or (
                b - a >= TAIL_FINE_SPLIT_LENGTH and terminal
            ):
                extra.append((a + b) // 2)
        cuts = sorted(set(cuts + extra))

    result = []
    for start, end in pairwise(cuts):
        stops = nodes[start : end + 1]
        run = edges[start:end]
        points = [graph.points[stops[0]]]
        for node, edge in zip(stops, run):
            points.extend(graph.edges[edge].from_node(node)[1:])
        length = sum(distance(a, b) for a, b in pairwise(points))
        bend = midpoint(points[0], points[-1])
        for a, b, c in zip(points, points[1:], points[2:]):
            if direction(a, b) != direction(b, c):
                bend = b
                break
        crossing = stops[0] in graph.crossings or stops[-1] in graph.crossings
        tail = len(graph.rotation[stops[0]]) == 1 or len(graph.rotation[stops[-1]]) == 1
        result.append(Segment(stops, run, graph.edges[run[0]].lines, bend, length, crossing, tail))
    return result


def segments(graph: Network, mode: str = "fine") -> list[Segment]:
    """Walk each edge once, stopping at a change of service or a transfer."""
    boundary = {node for link in graph.links for node in link} | graph.crossings
    for node, row in enumerate(graph.rotation):
        if len(row) != 2 or graph.edges[row[0]].lines != graph.edges[row[1]].lines:
            boundary.add(node)

    seen: set[int] = set()
    result = []
    # A disconnected ring may have no natural boundary. Start it at its first stop.
    for start in [*sorted(boundary), *range(len(graph.rotation))]:
        for first in graph.rotation[start]:
            if first in seen:
                continue
            nodes = [start]
            edges = []
            edge = first
            while True:
                if edge in seen:
                    raise ValueError("route rotation does not match its edges")
                seen.add(edge)
                edges.append(edge)
                node = graph.edges[edge].other(nodes[-1])
                nodes.append(node)
                if node in boundary or node == start:
                    break
                a, b = graph.rotation[node]
                edge = b if edge == a else a
            result.extend(_split(graph, nodes, edges, mode))
    if len(seen) != len(graph.edges):
        raise ValueError("route rotation omits an edge")
    return result
