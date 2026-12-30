"""Reduce a Network JSON file while a layout problem still reproduces.

    python3 -B tools/shrink_case.py city.json small.json --draw target/debug/examples/draw --bends-over 5
    python3 -B tools/shrink_case.py city.json small.json --draw target/debug/examples/draw --missing-names

The output must be a new file. Stdout reports the counts and stop reason as
JSON. A fixed point means no single remaining edit worked. The call budget
includes the original. A failed draw stops the search with a nonzero exit
status and leaves the last verified case, if any, in the output file.
"""

import argparse
import json
import math
from pathlib import Path
import subprocess
import sys
import tempfile


def read_json(data):
    # The default decoder allows NaN and silently keeps the last repeated key.
    def invalid_number(value):
        raise ValueError(f"invalid JSON number: {value}")

    def unique_keys(pairs):
        obj = dict(pairs)
        if len(obj) != len(pairs):
            raise ValueError("duplicate JSON key")
        return obj

    return json.loads(data, parse_constant=invalid_number, object_pairs_hook=unique_keys)


def has_segment(lines):
    return any(a != b for line in lines for path in line["paths"]
               for a, b in zip(path, path[1:]))


def check_network(network):
    """Check the structure needed for edits. Leave layout validation to draw."""
    if not isinstance(network, dict):
        raise ValueError("expected a Network object")

    def table_ids(table):
        if not isinstance(network.get(table), list):
            raise ValueError(f"expected a {table} array")
        ids = set()
        for row in network[table]:
            key = row.get("id") if isinstance(row, dict) else None
            if not isinstance(key, str) or not key.strip() or key in ids:
                raise ValueError(f"invalid or duplicate ID in {table}")
            ids.add(key)
        return ids

    stations = table_ids("stations")
    table_ids("lines")

    def valid_path(path):
        return isinstance(path, list) and all(isinstance(s, str) and s in stations for s in path)

    for line in network["lines"]:
        paths = line.get("paths")
        if not isinstance(paths, list) or not all(valid_path(p) for p in paths):
            raise ValueError("expected paths of known station IDs")
    links = network.get("links", [])
    if not isinstance(links, list) or not all(valid_path(p) and len(p) == 2 for p in links):
        raise ValueError("expected links between pairs of known stations")
    if not has_segment(network["lines"]):
        raise ValueError("expected a segment between distinct stations")


def without(items, index):
    return items[:index] + items[index + 1:]


def edits(lines):
    """Try one deletion at a time, in input order, sharing untouched data."""
    for i in range(len(lines)):
        yield without(lines, i)

    for i, line in enumerate(lines):
        paths = line["paths"]
        if len(paths) > 1:
            for j in range(len(paths)):
                changed = lines.copy()
                changed[i] = dict(line, paths=without(paths, j))
                yield changed

    for i, line in enumerate(lines):
        for j, path in enumerate(line["paths"]):
            for k in range(1, len(path) - 1):
                paths = line["paths"].copy()
                paths[j] = without(path, k)
                changed = lines.copy()
                changed[i] = dict(line, paths=paths)
                yield changed


def candidates(network):
    for lines in edits(network["lines"]):
        if not has_segment(lines):
            continue
        served = {s for line in lines for path in line["paths"] for s in path}
        stations = [s for s in network["stations"] if s["id"] in served]
        trial = dict(network, lines=lines, stations=stations)
        if "links" in network:
            trial["links"] = [[a, b] for a, b in network["links"] if a in served and b in served]
        yield trial


class DrawError(Exception):
    def __init__(self, reason, message):
        super().__init__(message)
        self.reason = reason


def measure(args, data):
    with tempfile.TemporaryDirectory(dir=args.output.parent, prefix=".shrink-") as work:
        (Path(work) / "network.json").write_bytes(data)
        try:
            result = subprocess.run(
                [args.draw, "network.json", "map.svg"], cwd=work, capture_output=True,
                check=True, timeout=args.timeout,
            )
        except subprocess.TimeoutExpired:
            raise DrawError("timeout", "draw timed out") from None
        except subprocess.CalledProcessError as error:
            raise DrawError("draw_failed", f"draw exited with status {error.returncode}") from None
        except OSError as error:
            raise DrawError("draw_failed", f"cannot run draw: {error.strerror}") from None

    fields = ("missing_important_names", "missing_ordinary_names") if args.missing_names else ("bends",)
    try:
        report = read_json(result.stdout)
        counts = {key: report[key] for key in fields}
        if any(type(n) is not int or n < 0 for n in counts.values()):
            raise ValueError
    except (ValueError, KeyError, TypeError, RecursionError):
        raise DrawError("invalid_report", f"invalid draw report: expected counts for {', '.join(fields)}") from None
    return counts


def describe(network, counts):
    return {
        "lines": len(network["lines"]),
        "paths": sum(len(line["paths"]) for line in network["lines"]),
        "stations": len(network["stations"]),
        "links": len(network.get("links", [])),
        **counts,
    }


def shrink(args):
    # Keep the exact bytes passed to draw, including for a one-call budget.
    verified = args.network.read_bytes()
    best = read_json(verified)
    check_network(best)
    limit = 0 if args.missing_names else args.bends_over
    initial = measure(args, verified)
    if sum(initial.values()) <= limit:
        raise ValueError("original network does not reproduce the requested condition")

    before = describe(best, initial)
    summary = {"calls": 1, "before": before, "after": before}
    while True:
        for trial in candidates(best):
            if summary["calls"] >= args.max_calls:
                return verified, dict(summary, stop_reason="budget")
            data = (json.dumps(trial, ensure_ascii=False, allow_nan=False, indent=2) + "\n").encode()
            summary["calls"] += 1
            try:
                counts = measure(args, data)
            except DrawError as error:
                return verified, dict(summary, stop_reason=error.reason, error=str(error))
            if sum(counts.values()) > limit:
                best, verified = trial, data
                summary["after"] = describe(best, counts)
                # An earlier deletion may now work. Restart with whole lines.
                break
        else:
            return verified, dict(summary, stop_reason="fixed_point")


def main(argv=None):
    cli = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    cli.add_argument("network", type=Path)
    cli.add_argument("output", type=Path, help="new file for the reduced Network JSON")
    cli.add_argument("--draw", type=Path, required=True, help="path to a built draw executable")
    condition = cli.add_mutually_exclusive_group(required=True)
    condition.add_argument("--bends-over", type=int, metavar="N", help="require strictly more than N bends")
    condition.add_argument("--missing-names", action="store_true", help="require any missing important or ordinary name")
    cli.add_argument("--max-calls", type=int, default=100, help="total draw calls including the original (default: 100)")
    cli.add_argument("--timeout", type=float, default=30, help="seconds per draw call (default: 30)")
    args = cli.parse_args(argv)
    if args.bends_over is not None and args.bends_over < 0:
        cli.error("--bends-over must be non-negative")
    if args.max_calls < 1:
        cli.error("--max-calls must be positive")
    if not math.isfinite(args.timeout) or args.timeout <= 0:
        cli.error("--timeout must be positive and finite")
    try:
        if args.output.exists() or args.output.is_symlink():
            raise ValueError("output already exists, choose a new path")
        args.draw = args.draw.absolute()
        verified, summary = shrink(args)
        with args.output.open("xb") as output:
            output.write(verified)
    except (ValueError, OSError, RecursionError, DrawError) as error:
        print(f"shrink_case: {error}", file=sys.stderr)
        return 1
    print(json.dumps(summary, sort_keys=True))
    if "error" in summary:
        print(f"shrink_case: {summary['error']}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
