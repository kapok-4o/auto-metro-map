"""Build a Network JSON document on stdout from three UTF-8 CSV files.

    python3 -B tools/branch_plan.py stations.csv segments.csv services.csv --name Demo

stations.csv
    id,name,lon,lat
    A,West,0,0
    B,North,1,1
    C,South,1,-1
    D,East,2,0

segments.csv
    line,name,color,from,to
    L,Blue,#123abc,B,A
    L,Blue,#123abc,D,C
    L,Blue,#123abc,B,D
    L,Blue,#123abc,A,C

services.csv
    line,from,to,via
    L,A,D,B
    L,A,D,C

List each undirected segment once per line. Each service row gives one path
in file order. Leave via empty (keep the trailing comma) for a unique route.
Here A to D needs B or C to choose a side. The | character is reserved as
the separator between ordered station IDs in the via column.
Only the first stop may repeat, at the end of a loop. For example, replacing
both service rows with L,A,A,B|C selects A-B-D-C-A.
Every segment must be served. An error leaves stdout empty.
"""

import argparse
import json
import re
from collections import defaultdict
from pathlib import Path

if __package__:
    from .csv_import import check_text, read_stations, records
else:
    from csv_import import check_text, read_stations, records


def pair(a, b):
    return (a, b) if a < b else (b, a)


def read_segments(table, stations):
    lines = {}
    for where, (line, name, color, a, b) in records(table, "line,name,color,from,to"):
        where = f"{where}: line {line!r}, segment {(a, b)!r}"
        if not re.fullmatch(r"#[0-9a-fA-F]{6}", color):
            raise ValueError(f"{where}: invalid color {color!r}")
        for stop in (a, b):
            if stop not in stations:
                raise ValueError(f"{where}: unknown station {stop!r}")
        if a == b:
            raise ValueError(f"{where}: expected two distinct stations")
        first_name, first_color, edges = lines.setdefault(line, (name, color, set()))
        if (name, color) != (first_name, first_color):
            raise ValueError(f"{where}: conflicting name or color")
        edge = pair(a, b)
        if edge in edges:
            raise ValueError(f"{where}: duplicate segment")
        edges.add(edge)
    if not lines:
        raise ValueError(f"{table.name}: expected at least one segment")
    return lines


def read_services(table, stations, lines):
    services = defaultdict(list)
    for where, (line, start, end, text) in records(table, "line,from,to,via"):
        via = text.split("|") if text else []
        where = f"{where}: line {line!r}, service {(start, end)!r}"
        if via:
            where += f" via {via!r}"
        if line not in lines:
            raise ValueError(f"{where}: unknown line")
        for stop in (start, end, *via):
            if stop not in stations:
                raise ValueError(f"{where}: unknown station {stop!r}")
        if len(set(via)) != len(via) or start in via or end in via:
            raise ValueError(f"{where}: via stops must be distinct and exclude both endpoints")
        services[line].append((where, start, end, via))
    return services


def unique_path(graph, start, end, via, max_steps):
    """Search whole simple paths, stopping at the second ordered match."""
    if any(stop not in graph for stop in (start, end, *via)):
        raise ValueError("no path on this line")
    order = {stop: i for i, stop in enumerate(via)}
    path = [start]
    visited = {start}
    # Each frame keeps its own next via index so backtracking restores it.
    stack = [(iter(graph[start]), 0)]
    found = None
    steps = 0
    while stack:
        neighbors, index = stack[-1]
        stop = next(neighbors, None)
        if stop is None:
            stack.pop()
            visited.remove(path.pop())
            continue
        steps += 1
        if steps > max_steps:
            raise ValueError(f"search limit exceeded (--max-steps {max_steps})")
        if stop == end:
            # Returning along a single undirected edge is not a loop.
            if index == len(via) and (start != end or len(path) >= 3):
                candidate = path + [end]
                if found is not None:
                    # Show the first fork, even if the two paths share a long trunk.
                    fork = next(i for i, (a, b) in enumerate(zip(found, candidate)) if a != b)
                    junction = found[fork - 1]
                    raise ValueError(
                        f"ambiguous paths at {(junction, found[fork])!r} and {(junction, candidate[fork])!r}, "
                        "specify more via stops"
                    )
                found = candidate
            continue
        if stop in visited:
            continue
        if stop in order:
            if order[stop] != index:
                continue
            index += 1
        visited.add(stop)
        path.append(stop)
        stack.append((iter(graph[stop]), index))

    if found is None:
        raise ValueError("no path satisfying the service")
    return found


def plan(lines, services, max_steps):
    result = []
    errors = []
    for line, (name, color, edges) in sorted(lines.items()):
        graph = defaultdict(list)
        for a, b in sorted(edges):
            graph[a].append(b)
            graph[b].append(a)

        paths = []
        missing = edges.copy()
        for where, start, end, via in services[line]:
            try:
                path = unique_path(graph, start, end, via, max_steps)
            except ValueError as error:
                errors.append(f"{where}: {error}")
                continue
            paths.append(path)
            missing.difference_update(pair(a, b) for a, b in zip(path, path[1:]))

        # An unresolved service might cover any of the remaining segments.
        if len(paths) == len(services[line]) and missing:
            errors.append(f"line {line!r}: uncovered segments {sorted(missing)!r}")
        result.append({"id": line, "name": name, "color": color, "paths": paths})

    if errors:
        raise ValueError("\n".join(errors))
    return result


def main():
    cli = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    cli.add_argument("stations", type=Path, help="CSV with header id,name,lon,lat")
    cli.add_argument("segments", type=Path, help="CSV with header line,name,color,from,to")
    cli.add_argument("services", type=Path, help="CSV with header line,from,to,via")
    cli.add_argument("--name", required=True, help="network name")
    cli.add_argument("--max-steps", type=int, default=100000,
                     help="maximum neighbor checks per service (default: %(default)s)")
    args = cli.parse_args()
    if args.max_steps < 1:
        cli.error("--max-steps must be positive")
    try:
        check_text(args.name, "name", "--name")
        stations = read_stations(args.stations)
        lines = read_segments(args.segments, stations)
        services = read_services(args.services, stations, lines)
        routes = plan(lines, services, args.max_steps)
    except (OSError, ValueError) as error:
        raise SystemExit(str(error)) from None
    network = {"name": args.name, "stations": [stations[key] for key in sorted(stations)], "lines": routes}
    print(json.dumps(network, ensure_ascii=False, allow_nan=False, indent=2))


if __name__ == "__main__":
    main()
