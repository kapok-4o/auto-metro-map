"""Find bridges and articulation points in a Network JSON file.

    python3 tools/weak_links.py network.json [--include-walks] [--json]

Only undirected connectivity is tested. All services between the same two
consecutive stops share one rail edge. Walking links are checked in both
modes and count as a separate edge per station pair with --include-walks.
Removing a station removes all its edges. Part sizes count remaining
stations in the affected component only, in ascending order.
"""

import argparse
import json
import sys
from collections import defaultdict


def _array(value, where):
    if not isinstance(value, list):
        raise ValueError(f"{where}: expected an array")
    return value


def _records(network, table):
    seen = set()
    for i, row in enumerate(_array(network.get(table), table)):
        key = row.get("id") if isinstance(row, dict) else None
        if not isinstance(key, str) or not key.strip():
            raise ValueError(f"{table}[{i}].id: expected a nonblank string")
        if key in seen:
            raise ValueError(f"{table}[{i}].id: duplicate ID {key!r}")
        seen.add(key)
        yield key, row


def _check_stops(path, stations, where):
    for i, stop in enumerate(_array(path, where)):
        if not isinstance(stop, str) or stop not in stations:
            raise ValueError(f"{where}[{i}]: unknown station {stop!r}")


def _graph(network, include_walks):
    if not isinstance(network, dict):
        raise ValueError("expected a Network object")
    station_lines = {key: set() for key, _ in _records(network, "stations")}
    edge_lines = defaultdict(set)
    for line_id, line in _records(network, "lines"):
        where = f"line {line_id!r}.paths"
        for i, path in enumerate(_array(line.get("paths"), where)):
            _check_stops(path, station_lines, f"{where}[{i}]")
            for stop in path:
                station_lines[stop].add(line_id)
            for a, b in zip(path, path[1:]):
                if a != b:
                    edge_lines[min(a, b), max(a, b), "rail"].add(line_id)

    for i, link in enumerate(_array(network.get("links", []), "links")):
        _check_stops(link, station_lines, f"links[{i}]")
        if len(link) != 2:
            raise ValueError(f"links[{i}]: expected a pair of stations")
        a, b = link
        if include_walks and a != b:
            edge_lines.setdefault((min(a, b), max(a, b), "walk"), set())

    adjacency = {station: [] for station in station_lines}
    for edge in edge_lines:
        a, b, _ = edge
        adjacency[a].append((b, edge))
        adjacency[b].append((a, edge))
    return adjacency, station_lines, edge_lines


def _component(root, adjacency, order):
    """Run iterative depth-first search and collect cuts in one component."""
    order[root] = len(order)
    # Earliest discovery reachable from each subtree via a non-tree edge.
    low = {root: order[root]}
    stack = [(root, None, iter(adjacency[root]))]
    bridges = []
    separated = defaultdict(list)
    while stack:
        station, incoming, neighbors = stack[-1]
        step = next(neighbors, None)
        if step is not None:
            other, edge = step
            # A parallel walk back to the parent still provides a detour.
            if edge == incoming:
                continue
            if other in order:
                low[station] = min(low[station], order[other])
            else:
                order[other] = low[other] = len(order)
                stack.append((other, edge, iter(adjacency[other])))
            continue

        stack.pop()
        if not stack:
            break
        parent = stack[-1][0]
        low[parent] = min(low[parent], low[station])
        # Until this frame finishes, all later discoveries are descendants.
        size = len(order) - order[station]
        # A route back to the parent saves the edge. Only a route to an
        # earlier ancestor keeps this subtree connected if the parent goes.
        if low[station] > order[parent]:
            bridges.append((incoming, size))
        if low[station] >= order[parent]:
            separated[parent].append(size)
    return len(order) - order[root], bridges, separated


def analyze(network, *, include_walks=False):
    """Return a deterministic, JSON-ready connectivity report by station ID."""
    adjacency, station_lines, edge_lines = _graph(network, include_walks)
    order = {}
    components = []
    bridges = []
    points = []
    for root in adjacency:
        if root in order:
            continue
        total, cuts, separated = _component(root, adjacency, order)
        components.append(total)
        for edge, size in cuts:
            a, b, kind = edge
            bridges.append({
                "stations": [a, b],
                "kind": kind,
                "lines": sorted(edge_lines[edge]),
                "part_sizes": sorted([size, total - size]),
            })
        for station, parts in separated.items():
            # The root has no parent side. All other remaining stations
            # belong to a single part connected through the parent.
            remaining = total - 1 - sum(parts)
            if remaining:
                parts.append(remaining)
            if len(parts) > 1:
                points.append({
                    "station": station,
                    "lines": sorted(station_lines[station]),
                    "part_sizes": sorted(parts),
                })
    return {
        "include_walks": include_walks,
        "component_sizes": sorted(components),
        "bridges": sorted(bridges, key=lambda row: row["stations"]),
        "articulation_points": sorted(points, key=lambda row: row["station"]),
    }


def format_text(report):
    mode = "rail and walking" if report["include_walks"] else "rail only"
    rows = [
        f"Connectivity ({mode})",
        f"Original component sizes  {report['component_sizes']}",
        "Part sizes count remaining stations in the affected component only.",
        f"Bridges ({len(report['bridges'])})",
    ]
    for row in report["bridges"]:
        a, b = row["stations"]
        rows.append(
            f"  {row['kind']} {a!r} -- {b!r}  lines {row['lines']}  parts {row['part_sizes']}"
        )
    rows.append(f"Articulation points ({len(report['articulation_points'])})")
    for row in report["articulation_points"]:
        rows.append(f"  {row['station']!r}  lines {row['lines']}  parts {row['part_sizes']}")
    return "\n".join(rows)


def main(argv=None):
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument("network", help="Network JSON file, or - for standard input")
    parser.add_argument("--include-walks", action="store_true", help="include walking links")
    parser.add_argument("--json", action="store_true", help="write a stable JSON report")
    args = parser.parse_args(argv)
    try:
        if args.network == "-":
            network = json.load(sys.stdin)
        else:
            with open(args.network, encoding="utf-8") as source:
                network = json.load(source)
        report = analyze(network, include_walks=args.include_walks)
    except (OSError, ValueError) as error:
        parser.error(str(error))
    print(json.dumps(report, ensure_ascii=False, indent=2) if args.json else format_text(report))


if __name__ == "__main__":
    main()
