"""Solve a local integer problem, then refit the whole map with fixed directions."""

from dataclasses import dataclass
from time import monotonic

from .clearance import Clearance, Cuts
from .directions import Directions, Layout
from .model import ChoiceLimits, RouteModel, Window
from .network import distance


@dataclass
class Result:
    layout: Layout
    cost: float
    cuts: Cuts


def neighborhood(layout: Layout, free: Window) -> Window:
    def nearest(node: int) -> float:
        return min(distance(layout.points[node], layout.points[v]) for v in free)

    return frozenset(sorted(layout.points, key=nearest)[: 24 + len(free)])


def combine(cuts: Cuts, extra: Cuts) -> None:
    for pair, axes in extra.items():
        cuts[pair] = tuple(sorted(set(cuts.get(pair, ())) | set(axes)))


class Optimizer:
    def __init__(self, data: Directions) -> None:
        self.data = data
        self.clearance = Clearance(data)

    def fit(
        self, layout: Layout, deadline: float, free: Window = frozenset(),
        known: Cuts | None = None, seconds: float = 10,
        limits: ChoiceLimits | None = None, movable: Window | None = None,
    ) -> Result | None:
        """Add separating constraints only where the proposed solution collides."""
        movable_nodes = movable if movable is not None else (
            neighborhood(layout, free) if free else frozenset(self.data.nodes)
        )
        affected = {
            arm for arm in range(len(self.data.owner))
            if not free.isdisjoint(self.data.segments[arm // 2].ends)
        }
        if movable is not None:
            affected = set(range(len(self.data.owner)))
        cuts = {
            pair: axes for pair, axes in (known or {}).items()
            if not affected.isdisjoint(pair)
        }
        before = self.clearance.signed(layout)
        added: Cuts = {}
        end = min(deadline, monotonic() + 3 * seconds)
        for iteration in range(10 if free else 40):
            if monotonic() >= end:
                return None
            problem = RouteModel(self.data, layout, free, movable_nodes, limits)
            problem.constrain(self.clearance, cuts, before, added)
            solution = problem.model.solve(min(seconds, end - monotonic()))
            if solution is None:
                return None
            values, cost = solution
            proposed = problem.layout(values)
            after = self.clearance.signed(proposed)
            bad = self.clearance.collisions(proposed, after)
            if not bad:
                if limits is not None:
                    if proposed.choices == layout.choices:
                        return None
                    return Result(proposed, cost, added)
                if not free:
                    return Result(proposed, cost, added)
                if proposed.choices == layout.choices:
                    return None
                # A local objective omits fixed parts. Compare only global fits.
                result = self.fit(proposed, deadline)
                if result:
                    combine(result.cuts, added)
                return result
            extra = self.clearance.separate(cuts, bad, before, after, iteration)
            cuts.update(extra)
            added.update(extra)
        return None

    def merge(
        self, original: Layout, current: Layout, candidate: Layout, deadline: float
    ) -> Result | None:
        """Recheck concurrent changes in the context of already accepted moves."""
        changed = frozenset(
            v for v in self.data.nodes if original.choices[v] != candidate.choices[v]
        )
        if not changed or any(current.choices[v] != original.choices[v] for v in changed):
            return None
        nearby = neighborhood(candidate, changed)
        choices = current.choices | {v: candidate.choices[v] for v in changed}
        points = current.points | {v: candidate.points[v] for v in nearby}
        bends = list(current.bends)
        for k, segment in enumerate(self.data.segments):
            if not changed.isdisjoint(segment.ends) or nearby.issuperset(segment.ends):
                bends[k] = candidate.bends[k]
        return self.fit(Layout(choices, points, bends), deadline, seconds=8)
