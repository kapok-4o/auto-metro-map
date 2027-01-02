"""Rank overlapping neighborhoods and accept cheaper whole-map layouts."""

import math
import multiprocessing
import signal
from collections import Counter, defaultdict
from collections.abc import Callable, Iterator
from dataclasses import dataclass
from multiprocessing.pool import Pool
from time import monotonic

from .constants import COARSE_TIME_RATIO, PULL_CANDIDATE_LIMIT, PULL_MAX_SPAN, PULL_SOLVE_SECONDS
from .clearance import Cuts
from .directions import Choice, Directions, Layout, turn
from .model import Window
from .network import Pair, distance
from .optimize import Optimizer, Result, combine

INITIAL_SIZE = 9
MAX_SIZE = 20
MIN_GAIN = 0.05
Job = tuple[Layout, float, Window, Cuts, float]
PullJob = tuple[Layout, float, Window, Cuts, float, dict[int, tuple[Choice, ...]], Window]
_worker: Optimizer


@dataclass(frozen=True)
class PullCandidate:
    score: float
    nodes: Window
    axis: int
    limits: dict[int, tuple[Choice, ...]]


def _initialize(data: Directions) -> None:
    global _worker
    signal.signal(signal.SIGINT, signal.SIG_IGN)
    _worker = Optimizer(data)


def _run(job: Job) -> Result | None:
    return _worker.fit(*job)


def _run_pull(job: PullJob) -> Result | None:
    layout, deadline, free, cuts, seconds, limits, movable = job
    return _worker.fit(
        layout, deadline, free, cuts, seconds, limits=limits, movable=movable
    )


def _walks(edges: list[Pair]) -> Iterator[list[int]]:
    """Cover branches and rings with walks along a single line."""
    neighbors: dict[int, list[int]] = defaultdict(list)
    for a, b in edges:
        neighbors[a].append(b)
        neighbors[b].append(a)
    remaining = set(neighbors)
    while remaining:
        ends = (v for v in remaining if len(neighbors[v]) == 1)
        first = min(ends, default=min(remaining))
        walk = [first]
        remaining.remove(first)
        while True:
            node = next((v for v in neighbors[walk[-1]] if v in remaining), None)
            if node is None:
                break
            walk.append(node)
            remaining.remove(node)
        yield walk


def _windows(data: Directions, layout: Layout, size: int) -> Iterator[Window]:
    neighbors: dict[int, set[int]] = defaultdict(set)
    lines: dict[str, list[Pair]] = defaultdict(list)
    for segment in data.segments:
        a, b = segment.ends
        neighbors[a].add(b)
        neighbors[b].add(a)
        for line in sorted(segment.lines):
            lines[line].append((a, b))

    for v in data.nodes:
        nearby = sorted(
            data.nodes,
            key=lambda w: distance(layout.points[v], layout.points[w])
            + (0 if w == v or w in neighbors[v] else 1.5),
        )
        yield frozenset(nearby[:size])
    stride = size // 2
    for edges in lines.values():
        for walk in _walks(edges):
            for i in range(0, max(1, len(walk) - stride), stride):
                yield frozenset(walk[i : i + size])


class Search:
    def __init__(self, data: Directions, pull_lines: bool = False) -> None:
        self.data = data
        self.optimizer = Optimizer(data)
        self.size = INITIAL_SIZE
        self.version: Counter[int] = Counter()
        self.tried: dict[Window, Pair] = {}
        self.cuts: Cuts = {}
        self.pull_lines = pull_lines
        self.pull_tried: dict[tuple[Window, int], Pair] = {}

    def _stamp(self, window: Window) -> Pair:
        return self.size, sum(self.version[v] for v in window)

    def _batch(self, layout: Layout, workers: int) -> list[Window]:
        priorities = self.data.priorities(layout.choices)
        ranked = []
        for window in dict.fromkeys(_windows(self.data, layout, self.size)):
            if self.tried.get(window) == self._stamp(window):
                continue
            score = sum(priorities[v] for v in window) / math.sqrt(len(window))
            if score > 0.6:
                ranked.append((score, window))
        batch: list[Window] = []
        for _, window in sorted(ranked, key=lambda item: -item[0]):
            if all(len(window & other) <= len(window) / 4 for other in batch):
                batch.append(window)
                self.tried[window] = self._stamp(window)
                if len(batch) == workers:
                    break
        return batch

    def _steps(
        self, current: Result, deadline: float, workers: int, pool: Pool | None
    ) -> Iterator[Result]:
        round_number = 0
        while monotonic() < deadline:
            if self.pull_lines and round_number % 3 < 2:
                pulled = self._pull_step(current, deadline, workers, pool)
                round_number += 1
                if pulled is not None:
                    current = pulled
                    yield pulled
                    continue
            round_number += 1
            batch = self._batch(current.layout, workers)
            if not batch:
                if self.size >= MAX_SIZE:
                    break
                self.size = round(self.size * 1.5)
                continue

            original = current.layout
            seconds = 6 * (self.size / INITIAL_SIZE) ** 1.5
            jobs = [(original, deadline, window, self.cuts, seconds) for window in batch]
            if pool is None:
                results = [self.optimizer.fit(*job) for job in jobs]
            else:
                results = pool.map(_run, jobs, chunksize=1)

            improved = []
            for window, result in zip(batch, results):
                if result:
                    combine(self.cuts, result.cuts)
                    if result.cost < current.cost - MIN_GAIN:
                        improved.append((window, result))
            for window, result in sorted(improved, key=lambda item: item[1].cost):
                if current.layout is not original:
                    merged = self.optimizer.merge(original, current.layout, result.layout, deadline)
                    if merged is None or merged.cost >= current.cost - MIN_GAIN:
                        self.tried.pop(window, None)
                        continue
                    result = merged
                    combine(self.cuts, result.cuts)
                for node in window:
                    if current.layout.choices[node] != result.layout.choices[node]:
                        self.version[node] += 1
                current = result
                yield current

    def _pull_candidates(self, layout: Layout) -> list[PullCandidate]:
        lines: dict[str, list[Pair]] = defaultdict(list)
        for segment in self.data.segments:
            for line in segment.lines:
                lines[line].append(segment.ends)
        candidates: dict[tuple[Window, int], PullCandidate] = {}
        arm_for: dict[Pair, tuple[int, int]] = {}
        for index, segment in enumerate(self.data.segments):
            start, end = segment.ends
            arm_for[start, end] = 2 * index, 2 * index + 1
            arm_for[end, start] = 2 * index + 1, 2 * index

        for line, edges in lines.items():
            for walk in _walks(edges):
                legs = [arm_for.get((a, b)) for a, b in zip(walk, walk[1:])]
                if len(legs) < 2 or any(leg is None for leg in legs):
                    continue
                for start in range(len(legs)):
                    for end in range(start + 1, min(len(legs), start + PULL_MAX_SPAN) + 1):
                        if end - start < 2:
                            continue
                        current_headings = [
                            (self.data.heading(layout.choices, leg[0]),
                             self.data.heading(layout.choices, leg[1]))
                            for leg in legs
                        ]
                        crooked = [
                            int(left % 4 != 0)
                            + int(right % 4 != 0)
                            + int(turn(left, right) != 0)
                            for left, right in current_headings
                        ]
                        bad = sum(crooked[start:end]) + sum(
                            int(turn(current_headings[index][1], current_headings[index + 1][0]) != 0)
                            for index in range(start, end - 1)
                        )
                        if bad < 2:
                            continue
                        for axis in (0, 2, 4, 6):
                            desired: dict[int, dict[int, int]] = defaultdict(dict)
                            for index in range(start, end):
                                left, right = legs[index]
                                desired[walk[index]][left] = axis
                                desired[walk[index + 1]][right] = (axis + 4) % 8
                            limits: dict[int, tuple[Choice, ...]] = {}
                            valid = True
                            for node, arms in desired.items():
                                positions = {
                                    self.data.index[arm]: heading for arm, heading in arms.items()
                                }
                                choices = tuple(
                                    choice
                                    for choice in self.data.costs[node]
                                    if all(choice[index] == heading for index, heading in positions.items())
                                )
                                if not choices:
                                    valid = False
                                    break
                                limits[node] = choices
                            if not valid or all(
                                layout.choices[node] in choices for node, choices in limits.items()
                            ):
                                continue
                            nodes = frozenset(limits)
                            key = nodes, axis
                            score = self.data.line_factor(frozenset({line})) * bad / (end - start) ** 0.35
                            candidates[key] = PullCandidate(score, nodes, axis, limits)
        return sorted(candidates.values(), key=lambda candidate: -candidate.score)[:PULL_CANDIDATE_LIMIT]

    def _pull_step(
        self, current: Result, deadline: float, workers: int, pool: Pool | None
    ) -> Result | None:
        candidates = []
        for candidate in self._pull_candidates(current.layout):
            stamp = (len(candidate.nodes), sum(self.version[node] for node in candidate.nodes))
            key = candidate.nodes, candidate.axis
            if self.pull_tried.get(key) == stamp:
                continue
            self.pull_tried[key] = stamp
            candidates.append(candidate)
            if len(candidates) == workers:
                break
        if not candidates:
            return None
        jobs = [
            (
                current.layout,
                deadline,
                candidate.nodes,
                self.cuts,
                PULL_SOLVE_SECONDS,
                candidate.limits,
                frozenset(self.data.nodes),
            )
            for candidate in candidates
        ]
        if pool is None:
            results = [
                self.optimizer.fit(
                    job[0], job[1], job[2], job[3], job[4], limits=job[5], movable=job[6]
                )
                for job in jobs
            ]
        else:
            results = pool.map(_run_pull, jobs, chunksize=1)
        for result in results:
            if result:
                combine(self.cuts, result.cuts)
        improved = [result for result in results if result and result.cost < current.cost - MIN_GAIN]
        if not improved:
            return None
        result = min(improved, key=lambda candidate: candidate.cost)
        for node in current.layout.choices:
            if current.layout.choices[node] != result.layout.choices[node]:
                self.version[node] += 1
        return result

    def run(self, deadline: float, workers: int, accept: Callable[[Result], None]) -> None:
        if not self.data.nodes:
            return
        baseline = self.optimizer.fit(self.data.initial, deadline, seconds=60)
        if baseline is None:
            if monotonic() >= deadline:
                return
            raise ValueError("could not fit the initial directions, kept the input route")
        accept(baseline)
        self.cuts.update(baseline.cuts)
        if workers == 1:
            for result in self._steps(baseline, deadline, workers, None):
                accept(result)
            return
        context = multiprocessing.get_context("spawn")
        with context.Pool(workers, _initialize, (self.data,)) as pool:
            for result in self._steps(baseline, deadline, workers, pool):
                accept(result)
