"""Detect collisions by projecting octilinear arms onto four separating axes."""

import numpy as np
from numpy.typing import NDArray

from .directions import Directions, Layout
from .network import Pair

Array = NDArray[np.float64]
Cuts = dict[Pair, tuple[int, ...]]
AXES = ((1, 0), (0, 1), (1, 1), (1, -1))
NORMALS = (*AXES, *((-x, -y) for x, y in AXES))
SCALE = np.array([1, 1, 2, 2], dtype=float)


class Clearance:
    def __init__(self, directions: Directions) -> None:
        self.owner = np.asarray(directions.owner, dtype=int)
        self.ends = [
            (a, directions.index[2 * k], b, directions.index[2 * k + 1])
            for k, segment in enumerate(directions.segments)
            for a, b in [segment.ends]
        ]
        arms = np.arange(len(self.owner))
        self.opposite = self.owner[arms ^ 1]
        self.same = self.owner[:, None] == self.owner[None, :]
        self.test = np.tril(~self.same, -1) & (arms[:, None] // 2 != arms[None, :] // 2)
        # Use the minimum over both halves. A straight segment can be divided
        # anywhere without changing its required distance from another track.
        initial = self.signed(directions.initial).max(axis=2)
        gap = np.clip(initial * 0.98, 0, 1.05)
        both = np.minimum(gap, gap[arms ^ 1])
        self.required = np.minimum(both, both[:, arms ^ 1])
        # A common endpoint makes the segment-wide minimum zero. Other arms
        # of the same two segments still must not cross, overlap or even touch.
        self.required = np.maximum(self.required, 1e-4)

    def signed(self, layout: Layout) -> Array:
        origins = np.array([layout.points[v] for v in self.owner]).reshape(-1, 2)
        bends = np.repeat(np.asarray(layout.bends).reshape(-1, 2), 2, axis=0)
        axes = np.asarray(AXES).T
        start = origins @ axes
        end = bends @ axes
        low, high = np.minimum(start, end), np.maximum(start, end)
        gap = (low[:, None, :] - high[None, :, :]) / SCALE
        return np.concatenate([gap, gap.transpose(1, 0, 2)], axis=2)

    def collisions(self, layout: Layout, gaps: Array) -> list[Pair]:
        bad = self.test & (gaps.max(axis=2) < self.required * 0.97 - 1e-6)
        if not bad.any():
            return []
        # Two rays leaving the same junction in different directions diverge.
        # When one is straight, its artificial midpoint is irrelevant as well.
        straight = np.repeat(
            [(a - b) % 8 == 4 for a, b in self._headings(layout)], 2
        )
        bad &= ~((self.owner[:, None] == self.opposite[None, :]) & straight[None, :])
        bad &= ~((self.opposite[:, None] == self.owner[None, :]) & straight[:, None])
        bad &= ~(
            (self.opposite[:, None] == self.opposite[None, :])
            & straight[:, None] & straight[None, :]
        )

        def halves(i: int) -> tuple[int, ...]:
            return (i, i ^ 1) if straight[i] else (i,)

        return sorted({
            (max(a, b), min(a, b))
            for i, j in np.argwhere(bad)
            for a in halves(int(i))
            for b in halves(int(j))
            if not self.same[a, b]
        })

    def _headings(self, layout: Layout) -> list[Pair]:
        return [
            (layout.choices[v][i], layout.choices[w][j])
            for v, i, w, j in self.ends
        ]

    def separate(
        self, cuts: Cuts, bad: list[Pair], before: Array, after: Array, iteration: int
    ) -> Cuts:
        """Keep feasible old separators and try the least violated new ones."""
        extra = {}
        for pair in bad:
            options = set(cuts.get(pair, ()))
            for axis in np.argsort(-before[pair])[:2]:
                if before[pair][axis] >= self.required[pair] * 0.97 - 1e-6:
                    options.add(int(axis))
            options.update(map(int, np.argsort(-after[pair])[: 2 if iteration < 5 else 4]))
            extra[pair] = tuple(sorted(options))
        return extra
