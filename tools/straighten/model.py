"""Choose one rotation per node and join the two arms of each live segment."""

from math import inf, sqrt

from .clearance import NORMALS, Array, Clearance, Cuts
from .constants import (
    BETWEEN_BEND_MULTIPLIER,
    DIAGONAL_COST,
    NORMAL_COMPRESSION,
    OUTWARD_COST,
    TAIL_COMPRESSION,
)
from .directions import Choice, Directions, Layout, bend_cost, turn, weight
from .network import VECTORS, Pair, distance
from .segments import midpoint
from .solver import Model, Terms

Window = frozenset[int]
Expression = tuple[Terms, float]  # variable terms plus constant
Leg = tuple[Expression, Expression, Expression]  # left, right, distance / 5
ChoiceLimits = dict[int, tuple[Choice, ...]]


class RouteModel:
    def __init__(
        self,
        directions: Directions,
        current: Layout,
        free: Window,
        movable: Window,
        limits: ChoiceLimits | None = None,
    ) -> None:
        self.data = directions
        self.current = current
        self.free = free
        self.limits = limits or {}
        self.model = Model()
        self.one = self.model.variable(low=1)
        self.positions: dict[int, Pair] = {}
        self.options: dict[int, dict[Choice, int]] = {}
        self.active: list[dict[int, list[int]]] = [{} for _ in directions.owner]
        self.lengths: dict[Pair, int] = {}
        self.joints: dict[int, dict[Pair, int]] = {}
        self.live = [not movable.isdisjoint(s.ends) for s in directions.segments]
        used = {v for s, live in zip(directions.segments, self.live) if live for v in s.ends}
        self._positions(movable, used)
        self._departures(used)
        for k, live in enumerate(self.live):
            if live:
                self._segment(k)
        self._reversals(used)

    def _positions(self, movable: Window, used: set[int]) -> None:
        model, graph = self.model, self.data.graph
        for v in self.data.nodes:
            point = self.current.points[v]
            if v not in movable:
                if v in used:
                    x, y = point
                    self.positions[v] = (model.variable(0, x, x), model.variable(0, y, y))
                continue
            # Limit displacement both from the export and from the previous step.
            origin = graph.points[v]
            x, y = [
                model.variable(0, max(a - 14, b - 7), min(a + 14, b + 7))
                for a, b in zip(origin, point)
            ]
            self.positions[v] = (x, y)
            cost = 0.03 * (1.6 if v in self.data.busy else 0.8)
            for column, target in zip((x, y), origin):
                model.deviation([(column, 1)], target, cost, 28)

            for axis, column in enumerate((x, y)):
                outside = model.variable(OUTWARD_COST * self.data.outward_weights[v], high=inf)
                low, high = self.data.frame[axis]
                model.row([(outside, 1), (column, -1)], -high)
                model.row([(outside, 1), (column, 1)], low)

        for u, v in graph.links:
            if u not in movable and v not in movable:
                continue
            for axis in (0, 1):
                # Keep the original offset even across the edge of a local window.
                terms = []
                offset = graph.points[u][axis] - graph.points[v][axis]
                for node, sign in ((u, 1), (v, -1)):
                    if node in self.positions:
                        terms.append((self.positions[node][axis], sign))
                    else:
                        offset -= sign * self.current.points.get(node, graph.points[node])[axis]
                model.deviation(terms, offset, 0.5, 1.5)

    def _departures(self, used: set[int]) -> None:
        for v in self.data.nodes:
            if v not in used:
                continue
            current = self.current.choices[v]
            options: dict[Choice, int] = {}
            choices = self.limits.get(v, tuple(self.data.costs[v])) if v in self.free else (current,)
            for choice in choices:
                select = self.model.variable(self.data.costs[v][choice], binary=v in self.free)
                options[choice] = select
                if v in self.free:
                    self.model.start[select] = float(choice == current)
                for arm, heading in zip(self.data.arms[v], choice):
                    self.active[arm].setdefault(heading, []).append(select)
            self.model.row(((z, 1) for z in options.values()), 1, 1)
            self.options[v] = options

    def _segment(self, k: int) -> None:
        model, segment = self.model, self.data.segments[k]
        count = len(segment.edges)
        cap = max(2.2 * segment.length, segment.minimum + 10)
        preferred = 0.4 if segment.crossing else 0.6 if count == 1 else 0.85
        # The marginals match the two endpoint choices. They already force
        # exactly one pair, so these joint variables can stay continuous.
        joint = {
            (a, b): model.variable(
                weight(len(segment.lines))
                * self.data.line_factor(segment.lines)
                * BETWEEN_BEND_MULTIPLIER
                * bend_cost(a, b)
            )
            for a in self.active[2 * k]
            for b in self.active[2 * k + 1]
            if a != b
        }
        self.joints[k] = joint
        offsets: list[Terms] = [[], []]
        total: Terms = []
        for side, sign in enumerate((1, -1)):
            arm = 2 * k + side
            for d, selectors in self.active[arm].items():
                matching = [(z, 1) for pair, z in joint.items() if pair[side] == d]
                model.row(matching + [(z, -1) for z in selectors], 0, 0)
                length_cost = 0.004 + (
                    DIAGONAL_COST * weight(len(segment.lines)) if d % 2 else 0.0
                )
                length = model.variable(length_cost, high=cap)
                self.lengths[arm, d] = length
                total.append((length, 1))
                model.row([(length, 1)] + [(z, -cap) for z in selectors], -inf, 0)
                # A short arm only crowds a station when there is a real bend.
                slack = model.variable(0.9)
                terms = [(length, 1), (slack, 1)] + [(z, -preferred) for z in selectors]
                opposite = (d + 4) % 8
                straight = joint.get((d, opposite) if side == 0 else (opposite, d))
                if straight is not None:
                    terms.append((straight, preferred))
                model.row(terms, 0)
                model.row([(length, 1)] + [(z, -0.05) for z in selectors], 0)
                for axis, delta in enumerate(VECTORS[d]):
                    offsets[axis].append((length, sign * delta))

        start, end = (self.positions[v] for v in segment.ends)
        for a, b, terms in zip(start, end, offsets):
            model.row([(b, 1), (a, -1)] + [(i, -c) for i, c in terms], 0, 0)
        model.row(total, segment.minimum)
        usual = self.data.spacing * count
        for factor, cost in ((1.2, 0.3), (1.7, 0.45)):
            excess = model.variable(cost / sqrt(count), high=inf)
            model.row(total + [(excess, -1)], -inf, factor * usual)
        if not segment.crossing:
            shortfall = model.variable(0.5 / sqrt(count), high=inf)
            target = TAIL_COMPRESSION if segment.tail else NORMAL_COMPRESSION
            model.row(total + [(shortfall, 1)], target * usual)

    def _leg(self, arm: int) -> Leg:
        """Turns seen on the way into this node. Reverse the first arm's sign."""
        k = arm // 2
        sign = 1 if arm % 2 else -1
        if self.live[k]:
            joint = self.joints[k]
            left = [(z, 1) for (a, b), z in joint.items() if sign * turn(a, b) > 0]
            right = [(z, 1) for (a, b), z in joint.items() if sign * turn(a, b) < 0]
            length = [(self.lengths[arm, d], 0.2) for d in self.active[arm]]
            return (left, 0), (right, 0), (length, 0)

        a, b = (self.data.heading(self.current.choices, i) for i in (2 * k, 2 * k + 1))
        side = sign * turn(a, b)
        point = self.current.points[self.data.owner[arm]]
        length_fixed = distance(point, self.current.bends[k])
        return ([], int(side > 0)), ([], int(side < 0)), ([], length_fixed / 5)

    def _penalty(
        self, slack: int, first: Expression, second: Expression, lengths: list[Expression]
    ) -> None:
        # For consecutive opposite turns, charge max(0, 1 - distance / 5).
        if not any(first) or not any(second):
            return
        terms = [(slack, 1)] + [(z, -c) for z, c in first[0] + second[0]]
        bound = first[1] + second[1] - 1
        for variables, constant in lengths:
            terms.extend(variables)
            bound -= constant
        self.model.row(terms, bound)

    def _reversals(self, used: set[int]) -> None:
        for v in self.data.nodes:
            if v not in used:
                continue
            for (i, j), count in self.data.pairs[v].items():
                if not self.live[i // 2] and not self.live[j // 2]:
                    continue
                cost = 1.2 * weight(count) * self.data.pair_factor(v, (i, j))
                first, second = self._leg(i), self._leg(j)
                side: list[Terms] = [[], []]
                for choice, z in self.options[v].items():
                    change = turn(choice[self.data.index[i]], choice[self.data.index[j]])
                    if change:
                        side[int(change < 0)].append((z, 1))
                slack = self.model.variable(cost)
                for q in (0, 1):
                    self._penalty(slack, first[q], second[q], [first[2], second[2]])
                if any(side):
                    for index, leg in enumerate((first, second)):
                        slack = self.model.variable(cost)
                        for q in (0, 1):
                            at_node = side[1 - q if index == 0 else q]
                            self._penalty(slack, (at_node, 0), leg[q], [leg[2]])

    def _projection(self, arm: int, tip: bool, normal: Pair) -> Terms:
        node = self.data.owner[arm]
        if not self.live[arm // 2]:
            point = self.current.bends[arm // 2] if tip else self.current.points[node]
            return [(self.one, sum(a * b for a, b in zip(normal, point)))]
        terms = list(zip(self.positions[node], normal))
        if tip:
            for d in self.active[arm]:
                delta = sum(a * b for a, b in zip(normal, VECTORS[d]))
                terms.append((self.lengths[arm, d], delta))
        return terms

    def constrain(self, clearance: Clearance, cuts: Cuts, gaps: Array, forced: Cuts) -> None:
        """Separate both endpoints of both arms on at least one selected axis."""
        for (i, j), options in cuts.items():
            if not self.live[i // 2] and not self.live[j // 2]:
                continue
            flexible = any(
                not self.free.isdisjoint(self.data.segments[arm // 2].ends) for arm in (i, j)
            )
            best = max(options, key=lambda d: gaps[i, j, d])
            if (i, j) not in forced and gaps[i, j, best] > (12 if flexible else 3.5):
                continue
            axes = options if flexible else (best,)
            selectors = [self.model.variable(binary=True) for _ in axes] if len(axes) > 1 else []
            for index, axis in enumerate(axes):
                normal = NORMALS[axis]
                scale = sum(map(abs, normal))
                minimum = clearance.required[i, j] * scale
                for tip_i in (False, True):
                    for tip_j in (False, True):
                        terms = self._projection(i, tip_i, normal)
                        terms += [(z, -c) for z, c in self._projection(j, tip_j, normal)]
                        bound = minimum
                        if selectors:
                            z = selectors[index]
                            self.model.start[z] = float(axis == best)
                            # Relax inactive axes by the possible relative movement
                            # of two endpoints and an allowance for moving bends.
                            big = minimum + (52 + abs(gaps[i, j, axis])) * scale
                            terms.append((z, -big))
                            bound -= big
                        self.model.row(terms, bound)
            if selectors:
                self.model.row(((z, 1) for z in selectors), 1)

    def layout(self, values: list[float]) -> Layout:
        choices = dict(self.current.choices)
        for v in self.free:
            choices[v] = max(self.options[v], key=lambda s: values[self.options[v][s]])
        points = dict(self.current.points)
        points.update({v: (values[x], values[y]) for v, (x, y) in self.positions.items()})
        bends = list(self.current.bends)
        for k in self.joints:
            a, b = (points[v] for v in self.data.segments[k].ends)
            d, f = (self.data.heading(choices, i) for i in (2 * k, 2 * k + 1))
            if (d - f) % 8 == 4:
                bends[k] = midpoint(a, b)
            else:
                length = values[self.lengths[2 * k, d]]
                x, y = VECTORS[d]
                bends[k] = a[0] + length * x, a[1] + length * y
        return Layout(choices, points, bends)
