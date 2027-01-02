"""Enumerate ordered departures at each junction and price passenger turns."""

from collections import Counter
from dataclasses import dataclass

from .constants import (
    BETWEEN_BEND_MULTIPLIER,
    DIAGONAL_COST,
    FRAME_MARGIN,
    MAIN_LINE_MULTIPLIER,
    RING_TURN_MULTIPLIER,
    TURN_COST,
)
from .network import Network, Pair, Point, bearing, distance
from .segments import Segment, segments

Choice = tuple[int, ...]  # octants in the node's rotation order
Choices = dict[int, Choice]


def turn(a: int, b: int) -> int:
    """Signed eighth-turns when travelling in along a and out along b."""
    return (b - a) % 8 - 4


def bend_cost(a: int, b: int) -> float:
    return TURN_COST[abs(turn(a, b))]


def weight(count: int) -> float:
    return 1 + 0.35 * (count - 1)


@dataclass
class Layout:
    choices: Choices
    points: dict[int, Point]
    bends: list[Point]


def _candidates(graph: Network, stops: list[int], initial: int) -> dict[int, float]:
    start, end = stops[0], stops[-1]
    costs: dict[int, float] = {}

    def near(angle: float, penalty: float, radius: float) -> None:
        for d in range(round(angle) - 2, round(angle) + 3):
            delta = abs(d - angle)
            if delta <= radius:
                costs[d % 8] = min(costs.get(d % 8, 9), delta + penalty)

    near(initial, 0, 1.25)
    near(bearing(graph.points[start], graph.points[stops[min(3, len(stops) - 1)]]), 0.4, 1.25)
    if graph.geographic[start] != graph.geographic[end]:
        near(bearing(graph.geographic[start], graph.geographic[end]), 0.5, 0.6)
    return costs


def ordered_choices(
    original: Choice, candidates: list[dict[int, float]], through: list[Pair]
) -> list[Choice]:
    """Unwrap one revolution so directions strictly increase across north and east."""
    result = {original}  # Existing sharp turns must remain representable.

    def visit(prefix: Choice) -> None:
        if len(prefix) == len(candidates):
            choice = tuple(d % 8 for d in prefix)
            if all(abs(turn(choice[i], choice[j])) < 3 for i, j in through):
                result.add(choice)
            return
        for d in candidates[len(prefix)]:
            if prefix:
                d = prefix[0] + (d - prefix[0]) % 8
                if d <= prefix[-1]:
                    continue
            visit((*prefix, d))

    visit(())
    return sorted(result)


class Directions:
    """Arm 2*k starts at the first node of segment k, arm 2*k+1 at the last."""

    def __init__(self, graph: Network, split_mode: str = "fine") -> None:
        self.graph = graph
        self.segments: list[Segment] = segments(graph, split_mode)
        self.nodes = sorted({v for segment in self.segments for v in segment.ends})
        self.busy = {
            v for v in self.nodes
            if v in graph.crossings
            or len({line for e in graph.rotation[v] for line in graph.edges[e].lines}) > 1
        }
        self.owner: list[int] = []
        lookup: dict[Pair, int] = {}
        headings = []
        candidates = []
        for segment in self.segments:
            for side in (0, -1):
                node, edge = segment.nodes[side], segment.edges[side]
                lookup[node, edge] = len(self.owner)
                self.owner.append(node)
                heading = graph.edges[edge].heading(node)
                headings.append(heading)
                stops = segment.nodes if side == 0 else segment.nodes[::-1]
                candidates.append(_candidates(graph, stops, heading))

        self.arms = {v: [lookup[v, e] for e in graph.rotation[v]] for v in self.nodes}
        self.index = {arm: i for row in self.arms.values() for i, arm in enumerate(row)}
        service_pairs = graph.service_pairs(lookup)
        self.line_weights = self._line_weights()
        movements: dict[int, list[Pair]] = {v: [] for v in self.nodes}
        self.pair_weights: dict[tuple[int, Pair], float] = {}
        for line, entries in service_pairs.items():
            for node, pair in entries:
                movements[node].append(pair)
                self.pair_weights[node, pair] = max(
                    self.pair_weights.get((node, pair), 1.0), self.line_weights.get(line, 1.0)
                )
        self.pairs = {v: Counter(movements[v]) for v in self.nodes}
        self.costs: dict[int, dict[Choice, float]] = {}
        original = {}
        for v, arms in self.arms.items():
            original[v] = tuple(headings[i] for i in arms)
            through = [(self.index[i], self.index[j]) for i, j in self.pairs[v]]
            options = ordered_choices(original[v], [candidates[i] for i in arms], through)
            scale = 6 if v in graph.crossings else 4 if v in self.busy else 1
            self.costs[v] = {}
            for choice in options:
                turns = sum(
                    weight(count)
                    * self.pair_weights.get((v, (i, j)), 1.0)
                    * bend_cost(choice[self.index[i]], choice[self.index[j]])
                    for (i, j), count in self.pairs[v].items()
                )
                deviation = sum(candidates[i][d] for i, d in zip(arms, choice))
                self.costs[v][choice] = scale * turns + 0.08 * deviation

        self.initial = Layout(
            original, {v: graph.points[v] for v in self.nodes}, [s.bend for s in self.segments]
        )
        lengths = sorted(
            distance(graph.points[a], graph.points[b])
            for edge in graph.edges
            for a, b in [edge.ends]
            if a not in graph.crossings and b not in graph.crossings
        )
        self.spacing = max(1.0, lengths[len(lengths) // 2]) if lengths else 1.0
        hubs = [v for v in self.nodes if v in self.busy and v not in graph.crossings] or self.nodes
        xs = [graph.points[v][0] for v in hubs]
        ys = [graph.points[v][1] for v in hubs]
        width = max(max(xs) - min(xs), 1.0) if xs else 1.0
        height = max(max(ys) - min(ys), 1.0) if ys else 1.0
        center_x, center_y = (max(xs) + min(xs)) / 2 if xs else 0, (max(ys) + min(ys)) / 2 if ys else 0
        width *= 1 + 2 * FRAME_MARGIN
        height *= 1 + 2 * FRAME_MARGIN
        self.frame = (
            (center_x - width / 2, center_x + width / 2),
            (center_y - height / 2, center_y + height / 2),
        )
        self.outward_weights = {
            v: 1.0 if len(graph.rotation[v]) == 1 else 0.35 for v in self.nodes
        }

    def _line_weights(self) -> dict[str, float]:
        """Price turns by the number of interchange stations on each line."""
        counts = Counter()
        for node in self.busy - self.graph.crossings:
            for line in {
                line for edge in self.graph.rotation[node] for line in self.graph.edges[edge].lines
            }:
                counts[line] += 1
        highest = max(counts.values(), default=0)
        ring_lines = {
            line["id"]
            for line in self.graph.lines
            if any(path and len(path) > 6 and path[0] == path[-1] for path in line["paths"])
        }
        result = {}
        for line in self.graph.lines:
            line_id = line["id"]
            ratio = counts.get(line_id, 0) / highest if highest else 0.0
            result[line_id] = (1 + MAIN_LINE_MULTIPLIER * ratio * ratio) * (
                RING_TURN_MULTIPLIER if line_id in ring_lines else 1.0
            )
        return result

    def line_factor(self, lines: frozenset[str]) -> float:
        """Use the strongest service factor when several lines share a segment."""
        return max((self.line_weights.get(line, 1.0) for line in lines), default=1.0)

    def pair_factor(self, node: int, pair: Pair) -> float:
        return self.pair_weights.get((node, pair), 1.0)

    def heading(self, choices: Choices, arm: int) -> int:
        return choices[self.owner[arm]][self.index[arm]]

    def interchange_bends(self, choices: Choices) -> int:
        return sum(
            count
            for v in self.busy - self.graph.crossings
            for (i, j), count in self.pairs[v].items()
            if turn(self.heading(choices, i), self.heading(choices, j))
        )

    def priorities(self, choices: Choices) -> dict[int, float]:
        costs = {v: self.costs[v][choices[v]] for v in self.nodes}
        for k, segment in enumerate(self.segments):
            a, b = self.heading(choices, 2 * k), self.heading(choices, 2 * k + 1)
            segment_cost = (
                weight(len(segment.lines))
                * self.line_factor(segment.lines)
                * BETWEEN_BEND_MULTIPLIER
                * bend_cost(a, b)
            )
            for v in segment.ends:
                costs[v] += segment_cost / 2
            for v, heading in zip(segment.ends, (a, b)):
                if heading % 2:
                    costs[v] += DIAGONAL_COST * weight(len(segment.lines)) * segment.length / 2
        return costs

    def diagonal_fraction(self, layout: Layout) -> float:
        """Return the length share of segment legs that use diagonal headings."""
        diagonal, total = 0.0, 0.0
        for index, segment in enumerate(self.segments):
            start, end = (layout.points[node] for node in segment.ends)
            bend = layout.bends[index]
            for point, other, arm in ((start, bend, 2 * index), (end, bend, 2 * index + 1)):
                length = distance(point, other)
                total += length
                if length > 1e-8 and self.heading(layout.choices, arm) % 2:
                    diagonal += length
        return diagonal / total if total else 0.0
