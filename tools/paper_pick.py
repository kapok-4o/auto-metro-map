"""Try paper ratios and text sizes on one network and save the best draw SVG.

    python3 -B tools/paper_pick.py examples/tiny.json print.svg --aspect 0.72 1.4 --text-size 0.3 0.35 --tolerance 0.03

For each width/height ratio, try every text size in the order given.
Require zero hard violations, all station names and an absolute relative
aspect error at most the tolerance. Prefer larger text, then higher score,
then the first trial. Each draw runs once, including the winner.

The full JSON table goes to stdout and beside the SVG (print.report.json
in the example). Each trial lists its rejection reasons, empty if eligible.
Timeouts, failed commands and invalid reports or SVGs reject only that trial.
If none qualify, winner is null, no SVG is written and the command exits
with status 1. Both output paths must be new.
"""

import argparse
from itertools import product
import json
import math
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import xml.etree.ElementTree as ET


DEFAULT_DRAW = Path(__file__).resolve().parents[1] / "target/release/examples/draw"
MAX_COMBINATIONS = 60
COUNTS = ("hard_violations", "stations", "labelled", "missing_important_names", "missing_ordinary_names")


def finite_float(token):
    value = float(token)
    if not math.isfinite(value):
        raise ValueError("non-finite number")
    return value


def positive(token):
    value = finite_float(token)
    if value <= 0:
        raise argparse.ArgumentTypeError("expected a positive number")
    return value


def unique_object(pairs):
    obj = dict(pairs)
    if len(obj) != len(pairs):
        raise ValueError("duplicate field")
    return obj


def measurements(data, target, size):
    report = json.loads(data, parse_float=finite_float, parse_constant=finite_float,
                        object_pairs_hook=unique_object)
    counts = {key: report[key] for key in COUNTS}
    if any(type(n) is not int or n < 0 for n in counts.values()):
        raise ValueError("invalid counts")
    if not counts["stations"] or counts["labelled"] > counts["stations"]:
        raise ValueError("invalid station coverage")

    fit = report["aspect"]
    actual, error = fit["actual"], fit["relative_error"]
    values = (report["target_aspect_ratio"], report["text_size"], fit["target"], actual, error, report["score"])
    if any(type(n) not in (int, float) or not math.isfinite(n) for n in values):
        raise ValueError("invalid measurement")
    if report["target_aspect_ratio"] != target or fit["target"] != target or report["text_size"] != size:
        raise ValueError("report for a different trial")
    if actual <= 0 or not math.isclose(error, actual / target - 1, rel_tol=1e-12, abs_tol=1e-15):
        raise ValueError("inconsistent aspect fit")
    return dict(counts, score=report["score"], actual_aspect_ratio=actual, relative_error=error)


def draw_once(args, network, row):
    target, size = row["target_aspect_ratio"], row["text_size"]
    reasons = row["reasons"]
    # Isolate each draw so a missing output can never reuse an earlier SVG.
    with tempfile.TemporaryDirectory(dir=args.output.parent, prefix=".paper-") as directory:
        work = Path(directory)
        (work / "network.json").write_bytes(network)
        svg = work / "map.svg"
        try:
            result = subprocess.run(
                [args.draw, "network.json", "map.svg", "--aspect", str(target), "--text-size", str(size)],
                cwd=work, capture_output=True, timeout=args.timeout, check=True,
            )
        except subprocess.TimeoutExpired:
            reasons.append("timeout")
            return
        except subprocess.CalledProcessError as exc:
            reasons.append("draw_failed")
            row["exit_code"] = exc.returncode
            return
        except OSError as exc:
            reasons.append("draw_failed")
            row["error"] = exc.strerror
            return

        try:
            row.update(measurements(result.stdout, target, size))
        except (ValueError, TypeError, KeyError, OverflowError, RecursionError):
            reasons.append("invalid_report")
            return

        if row["hard_violations"]:
            reasons.append("hard_violations")
        if row["missing_important_names"] or row["missing_ordinary_names"] or row["labelled"] != row["stations"]:
            reasons.append("missing_names")
        # The fit consistency check allows roundoff, the cutoff uses draw's exact value.
        if abs(row["relative_error"]) > args.tolerance:
            reasons.append("aspect_tolerance")

        try:
            if svg.is_symlink() or not svg.is_file():
                raise ValueError("missing SVG")
            art = svg.read_bytes()
            if ET.fromstring(art).tag not in ("svg", "{http://www.w3.org/2000/svg}svg"):
                raise ValueError("expected SVG")
        except (OSError, ET.ParseError, ValueError, LookupError):
            reasons.append("invalid_svg")
            return
        if not reasons:
            return art


def pick(args):
    network = args.network.read_bytes()
    trials = []
    winner = None
    best_svg = None
    for number, (target, size) in enumerate(product(args.aspect, args.text_size), 1):
        row = dict(trial=number, target_aspect_ratio=target, text_size=size, reasons=[])
        trials.append(row)
        art = draw_once(args, network, row)
        if art is None:
            continue
        if winner is None or (size, row["score"]) > (winner["text_size"], winner["score"]):
            winner, best_svg = row, art
    return dict(tolerance=args.tolerance, trials=trials, winner=winner), best_svg


def main(argv=None):
    cli = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter,
                                  allow_abbrev=False)
    cli.add_argument("network", type=Path, help="input Network JSON")
    cli.add_argument("output", type=Path, help="new .svg path for the winning trial")
    cli.add_argument("--aspect", type=positive, nargs="+", action="extend", required=True, metavar="RATIO",
                     help="positive page width/height ratios")
    cli.add_argument("--text-size", type=positive, nargs="+", action="extend", required=True, metavar="SIZE",
                     help="positive text heights in grid cells")
    cli.add_argument("--tolerance", type=finite_float, default=0.03,
                     help="maximum absolute relative aspect error (default 0.03 = 3%%)")
    cli.add_argument("--timeout", type=positive, default=30, help="seconds per draw (default 30)")
    cli.add_argument("--max-combinations", type=int, default=MAX_COMBINATIONS,
                     help=f"reject larger grids before drawing (default and maximum {MAX_COMBINATIONS})")
    cli.add_argument("--draw", type=Path, default=DEFAULT_DRAW,
                     help="built executable (default target/release/examples/draw)")
    args = cli.parse_args(argv)
    if args.tolerance < 0:
        cli.error("--tolerance must be non-negative and finite")
    if not 1 <= args.max_combinations <= MAX_COMBINATIONS:
        cli.error(f"--max-combinations must be between 1 and {MAX_COMBINATIONS}")
    if len(args.aspect) * len(args.text_size) > args.max_combinations:
        cli.error("too many combinations for --max-combinations")
    if args.output.suffix.lower() != ".svg":
        cli.error("expected a .svg output path")
    table = args.output.with_suffix(".report.json")
    for path in (args.output, table):
        if path.exists() or path.is_symlink():
            cli.error(f"{path.name} already exists, choose a new output path")
    if not args.draw.is_file() or not os.access(args.draw, os.X_OK):
        cli.error("--draw must point to a built executable")
    args.draw = args.draw.resolve()
    try:
        summary, svg = pick(args)
        data = json.dumps(summary, indent=2, allow_nan=False) + "\n"
        with table.open("x", encoding="utf-8") as output:
            output.write(data)
        if svg is not None:
            with args.output.open("xb") as output:
                output.write(svg)
    except (OSError, OverflowError) as exc:
        print(f"paper_pick: {exc}", file=sys.stderr)
        return 1
    sys.stdout.write(data)
    if svg is None:
        print(f"paper_pick: no eligible combination (see {table.name})", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
