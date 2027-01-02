"""Straighten an exported route without changing its graph."""

import argparse
import math
import sys
from pathlib import Path
from time import monotonic

from .constants import COARSE_TIME_RATIO
from .directions import Directions
from .network import Network
from .output import route_data, save


def main() -> int:
    parser = argparse.ArgumentParser(prog="python3 -m tools.straighten", description=__doc__)
    parser.add_argument("network", type=Path, help="input network JSON")
    parser.add_argument("route", type=Path, help="matching route_export JSON")
    parser.add_argument("out", type=Path, help="best complete route for draw --route")
    parser.add_argument(
        "--seconds", type=float, default=60, help="search time budget in seconds (default 60)"
    )
    parser.add_argument(
        "--workers", type=int, default=3, help="parallel single-threaded solves (default 3)"
    )
    args = parser.parse_args()
    if not math.isfinite(args.seconds) or args.seconds <= 0 or args.workers < 1:
        parser.error("--seconds and --workers must be positive")
    if args.out.resolve() == args.network.resolve():
        parser.error("the output would overwrite the network")

    try:
        from .search import Result, Search
    except ImportError:
        print(
            "Install the optional dependencies with "
            "python3 -m pip install -r tools/straighten/requirements.txt",
            file=sys.stderr,
        )
        return 1

    started = monotonic()
    try:
        graph = Network.load(args.network, args.route)
        save(args.out, graph.route)
        step = 0

        def run_stage(data: Directions, deadline: float, pull_lines: bool, name: str) -> None:
            nonlocal step

            def accept(result: Result) -> None:
                nonlocal step
                save(args.out, route_data(data, result.layout))
                bends = data.interchange_bends(result.layout.choices)
                diagonal = 100 * data.diagonal_fraction(result.layout)
                print(
                    f"{monotonic() - started:.1f}s {name} step {step} cost {result.cost:.2f} "
                    f"interchange bends {bends} diagonal {diagonal:.1f}%",
                    flush=True,
                )
                step += 1

            Search(data, pull_lines=pull_lines).run(deadline, args.workers, accept)

        coarse = Directions(graph, split_mode="coarse")
        run_stage(coarse, started + COARSE_TIME_RATIO * args.seconds, True, "coarse")

        fine_graph = Network.load(args.network, args.out)
        fine = Directions(fine_graph, split_mode="fine")
        run_stage(fine, started + args.seconds, False, "fine")
    except KeyboardInterrupt:
        print("Interrupted. Kept the last complete route.", file=sys.stderr)
        return 130
    except (OSError, ValueError, KeyError, IndexError, TypeError) as error:
        print(f"Could not straighten route: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
