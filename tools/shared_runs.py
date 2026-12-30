"""List maximal runs of consecutive stops shared by two or more lines.

    python3 -B tools/shared_runs.py network.json [--json]

Station and line IDs are compared as strings. A run continues through a
station only when exactly two shared edges meet there with identical lines.
Single-line edges count when comparing the ends, as do other shared runs.
Read changes in station order, from each neighbor into the start and from
the end to each neighbor. A null neighbor means there is no other edge,
so the comparison uses an empty set of lines. Pure rings have no ends.
"""

import argparse
import json
import sys
from itertools import pairwise
from pathlib import Path


NOTE = "Only consecutive stops in either direction count. Shared service does not imply shared physical track."


def _array(value, where):
    if not isinstance(value, list):
        raise ValueError(f"{where} must be an array")
    return value


def _records(network, table):
    seen = set()
    for i, row in enumerate(_array(network.get(table), table)):
        key = row.get("id") if isinstance(row, dict) else None
        if not isinstance(key, str) or not key.strip():
            raise ValueError(f"{table}[{i}].id must be a nonblank string")
        if key in seen:
            raise ValueError(f"{table}[{i}] has duplicate ID {key!r}")
        seen.add(key)
        yield key, row


def _graph(network):
    if not isinstance(network, dict):
        raise ValueError("expected a Network object")
    graph = {key: {} for key, _ in _records(network, "stations")}
    for line_id, line in _records(network, "lines"):
        where = f"line {line_id!r} paths"
        for i, path in enumerate(_array(line.get("paths"), where)):
            for j, stop in enumerate(_array(path, f"{where}[{i}]")):
                if not isinstance(stop, str) or stop not in graph:
                    raise ValueError(f"{where}[{i}][{j}] references unknown station {stop!r}")
            for a, b in pairwise(path):
                if a != b:
                    # Both directions refer to the same set, including on return trips.
                    lines = graph[a].setdefault(b, set())
                    graph[b][a] = lines
                    lines.add(line_id)
    return graph


def _paths(graph):
    shared = {
        s: sorted(n for n, lines in neighbors.items() if len(lines) >= 2)
        for s, neighbors in graph.items()
    }
    through = {
        s for s, ns in shared.items()
        if len(ns) == 2 and graph[s][ns[0]] == graph[s][ns[1]]
    }
    # Start at endpoints and forks first. Only pure cycles survive this pass,
    # so the first unused edge then picks the smallest ID and smaller neighbor.
    used = set()
    for start in sorted(shared, key=lambda s: (s in through, s)):
        for neighbor in shared[start]:
            if (start, neighbor) in used:
                continue
            path = [start, neighbor]
            while path[-1] in through and path[-1] != start:
                a, b = shared[path[-1]]
                path.append(b if a == path[-2] else a)
            for a, b in pairwise(path):
                used.add((a, b))
                used.add((b, a))
            yield path


def _changes(graph, path, lines, *, start):
    station, inside = (path[0], path[1]) if start else (path[-1], path[-2])
    neighbors = graph[station]
    if path[0] == path[-1]:
        # Both edges of a returning loop belong to the run at this station.
        outside = sorted(neighbors.keys() - {path[1], path[-2]})
    else:
        outside = sorted(neighbors.keys() - {inside}) or [None]

    changes = []
    for neighbor in outside:
        other = neighbors.get(neighbor, set())
        before, after = (other, lines) if start else (lines, other)
        changes.append({
            "neighbor": neighbor,
            "added": sorted(after - before),
            "removed": sorted(before - after),
        })
    return changes


def analyze(network):
    """Return runs longest first, breaking ties by station sequence and line IDs."""
    graph = _graph(network)
    runs = []
    for path in _paths(graph):
        lines = graph[path[0]][path[1]]
        runs.append({
            "stations": path,
            "lines": sorted(lines),
            "segments": len(path) - 1,
            "start": _changes(graph, path, lines, start=True),
            "end": _changes(graph, path, lines, start=False),
        })
    runs.sort(key=lambda r: (-r["segments"], r["stations"], r["lines"]))
    return {"note": NOTE, "runs": runs}


def format_text(report):
    rows = [report["note"]]
    if not report["runs"]:
        rows.append("No shared runs.")
    for run in report["runs"]:
        stops = run["stations"]
        count = run["segments"]
        unit = "segment" if count == 1 else "segments"
        rows.append(f"{count} {unit} | lines {', '.join(run['lines'])} | {' -> '.join(stops)}")
        if not run["start"] and not run["end"]:
            rows.append("  Closed loop with no endpoint changes.")
        for end, station, direction in (("start", stops[0], "from"), ("end", stops[-1], "to")):
            for change in run[end]:
                neighbor = change["neighbor"]
                branch = "terminus" if neighbor is None else f"{direction} {neighbor}"
                added = ", ".join(change["added"]) or "-"
                removed = ", ".join(change["removed"]) or "-"
                rows.append(f"  {end} {station} ({branch}) | added {added} | removed {removed}")
    return "\n".join(rows)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("network", type=Path, help="Network JSON file")
    parser.add_argument("--json", action="store_true", help="write a JSON report")
    args = parser.parse_args(argv)
    try:
        report = analyze(json.loads(args.network.read_text(encoding="utf-8")))
    except (OSError, ValueError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 2
    print(json.dumps(report, ensure_ascii=False, indent=2) if args.json else format_text(report))
    return 0


if __name__ == "__main__":
    sys.exit(main())
