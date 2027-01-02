"""Sparse row builder and single-threaded integer solver."""

from collections.abc import Iterable
from math import inf

import highspy
import numpy as np
from scipy.sparse import coo_matrix

Terms = list[tuple[int, float]]


class Model:
    def __init__(self) -> None:
        self.costs: list[float] = []
        self.lower: list[float] = []
        self.upper: list[float] = []
        self.types: list[highspy.HighsVarType] = []
        self.rows: list[int] = []
        self.columns: list[int] = []
        self.values: list[float] = []
        self.minimum: list[float] = []
        self.maximum: list[float] = []
        self.start: dict[int, float] = {}

    def variable(
        self, cost: float = 0, low: float = 0, high: float = 1, *, binary: bool = False
    ) -> int:
        index = len(self.costs)
        self.costs.append(cost)
        self.lower.append(low)
        self.upper.append(high)
        kind = highspy.HighsVarType
        self.types.append(kind.kInteger if binary else kind.kContinuous)
        return index

    def row(self, terms: Iterable[tuple[int, float]], low: float, high: float = inf) -> None:
        for column, value in terms:
            if value:
                self.rows.append(len(self.minimum))
                self.columns.append(column)
                self.values.append(value)
        self.minimum.append(low)
        self.maximum.append(high)

    def deviation(self, terms: Terms, target: float, cost: float, limit: float) -> None:
        """Bound and charge the absolute difference from a target."""
        slack = self.variable(cost, high=limit)
        self.row([(slack, 1)] + [(i, -a) for i, a in terms], -target)
        self.row([(slack, 1)] + terms, target)

    def solve(self, seconds: float) -> tuple[list[float], float] | None:
        if seconds <= 0:
            return None
        solver = highspy.Highs()
        solver.setOptionValue("output_flag", False)
        solver.setOptionValue("threads", 1)
        solver.setOptionValue("time_limit", float(seconds))
        solver.setOptionValue("mip_rel_gap", 1e-4)
        solver.setOptionValue("mip_abs_gap", 0.3)
        solver.setOptionValue("mip_heuristic_effort", 0.2)

        lp = highspy.HighsLp()
        lp.num_col_ = len(self.costs)
        lp.num_row_ = len(self.minimum)
        lp.col_cost_ = np.asarray(self.costs, dtype=float)
        lp.col_lower_ = np.asarray(self.lower, dtype=float)
        lp.col_upper_ = np.asarray(self.upper, dtype=float)
        lp.row_lower_ = np.asarray(self.minimum, dtype=float)
        lp.row_upper_ = np.asarray(self.maximum, dtype=float)
        matrix = coo_matrix(
            (self.values, (self.rows, self.columns)), shape=(lp.num_row_, lp.num_col_)
        ).tocsc()
        lp.a_matrix_.format_ = highspy.MatrixFormat.kColwise
        lp.a_matrix_.start_ = matrix.indptr
        lp.a_matrix_.index_ = matrix.indices
        lp.a_matrix_.value_ = matrix.data
        lp.integrality_ = self.types
        if solver.passModel(lp) == highspy.HighsStatus.kError:
            raise ValueError("could not load the route model")
        if self.start:
            columns = np.array(sorted(self.start), dtype=np.int32)
            values = np.array([self.start[i] for i in columns], dtype=float)
            solver.setSolution(len(columns), columns, values)
        solver.run()
        solution = solver.getSolution()
        info = solver.getInfo()
        if info.primal_solution_status != highspy.SolutionStatus.kSolutionStatusFeasible:
            return None
        return solution.col_value, info.objective_function_value
