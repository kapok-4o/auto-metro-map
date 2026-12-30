"""Compare stops, segments and through services in two Network JSON files.

    python3 tools/service_diff.py before.json after.json [--directed] [--json]

IDs identify stations and lines. Only their primary names and line paths
affect the report. Walking links are checked but never count as service.
"""

import argparse
import json
import sys
from dataclasses import dataclass, field
from itertools import groupby
from pathlib import Path


@dataclass
class _Service:
    stops: set = field(default_factory=set)
    segments: set = field(default_factory=set)
    paths: set = field(default_factory=set)


def _rotate(ring):
    # The smallest ID may occur more than once on the same trip.
    first = min(ring)
    return min(ring[i:] + ring[:i] for i, stop in enumerate(ring) if stop == first)


def _canonical_path(path, directed):
    if path[0] != path[-1]:
        return path if directed else min(path, path[::-1])
    # Strip only the closing marker, then put it back at the new start.
    ring = _rotate(path[:-1])
    if not directed:
        ring = min(ring, _rotate(ring[::-1]))
    return ring + ring[:1]


def _array(value, where):
    if not isinstance(value, list):
        raise ValueError(f"{where}: expected an array")
    return value


def _names(network, table, side):
    names = {}
    for i, row in enumerate(_array(network.get(table), f"{side}.{table}")):
        where = f"{side}.{table}[{i}]"
        if not isinstance(row, dict):
            raise ValueError(f"{where}: expected an object")
        key = row.get("id")
        if not isinstance(key, str) or not key.strip():
            raise ValueError(f"{where}.id: expected a nonblank string")
        if key in names:
            raise ValueError(f"{where}.id: duplicate ID {key!r}")
        if not isinstance(row.get("name"), str):
            raise ValueError(f"{where}.name: expected a string")
        names[key] = row["name"]
    return names


def _check_stations(path, stations, where):
    for i, key in enumerate(_array(path, where)):
        if not isinstance(key, str) or key not in stations:
            raise ValueError(f"{where}[{i}]: unknown station {key!r}")


def _index(network, side, directed):
    if not isinstance(network, dict):
        raise ValueError(f"{side}: expected a Network object")
    stations = _names(network, "stations", side)
    lines = _names(network, "lines", side)
    services = {}
    for i, line in enumerate(network["lines"]):
        service = _Service()
        where = f"{side}.lines[{i}].paths"
        for j, path in enumerate(_array(line.get("paths"), where)):
            _check_stations(path, stations, f"{where}[{j}]")
            # Collapse consecutive duplicates only. A later return is a stop.
            stops = tuple(key for key, _ in groupby(path))
            service.stops.update(stops)
            if len(stops) < 2:
                continue
            service.paths.add(_canonical_path(stops, directed))
            for a, b in zip(stops, stops[1:]):
                service.segments.add((a, b) if directed or a < b else (b, a))
        services[line["id"]] = service
    for i, link in enumerate(_array(network.get("links", []), f"{side}.links")):
        where = f"{side}.links[{i}]"
        _check_stations(link, stations, where)
        if len(link) != 2:
            raise ValueError(f"{where}: expected a pair of stations")
    return stations, lines, services


def _name_changes(old, new):
    return {
        "added": [{"id": k, "name": new[k]} for k in sorted(new.keys() - old.keys())],
        "removed": [{"id": k, "name": old[k]} for k in sorted(old.keys() - new.keys())],
        "renamed": [
            {"id": k, "before": old[k], "after": new[k]}
            for k in sorted(old.keys() & new.keys()) if old[k] != new[k]
        ],
    }


def _changes(old, new, encode):
    return {
        "added": [encode(item) for item in sorted(new - old)],
        "removed": [encode(item) for item in sorted(old - new)],
    }


def compare(before, after, *, directed=False):
    """Return a JSON-ready report. Each line is compared independently.

    Path changes list only the changed trips on lines with unchanged segments,
    e.g. a through train replaced by two short services requiring a transfer.
    """
    old_stations, old_lines, old = _index(before, "before", directed)
    new_stations, new_lines, new = _index(after, "after", directed)
    service_changes = []
    path_changes = []
    empty = _Service()
    for key in sorted(old.keys() | new.keys()):
        a, b = old.get(key, empty), new.get(key, empty)
        if a.stops != b.stops or a.segments != b.segments:
            service_changes.append({
                "id": key,
                "stops": _changes(a.stops, b.stops, str),
                "segments": _changes(a.segments, b.segments, list),
            })
        if a.segments == b.segments and a.paths != b.paths:
            path_changes.append({"id": key, **_changes(a.paths, b.paths, list)})
    return {
        "directed": directed,
        "stations": _name_changes(old_stations, new_stations),
        "lines": _name_changes(old_lines, new_lines),
        "service_changes": service_changes,
        "path_changes": path_changes,
    }


def format_text(report):
    mode = "directed" if report["directed"] else "undirected"
    separator = " -> " if report["directed"] else " -- "
    rows = []
    for table, label in (("stations", "Station"), ("lines", "Line")):
        for action in ("added", "removed"):
            for row in report[table][action]:
                rows.append(f"{label} {row['id']} {action}: {row['name']!r}")
        for row in report[table]["renamed"]:
            rows.append(f"{label} {row['id']} renamed: {row['before']!r} -> {row['after']!r}")
    for line in report["service_changes"]:
        rows.append(f"Line {line['id']}")
        for action in ("added", "removed"):
            for stop in line["stops"][action]:
                rows.append(f"  Stop {action}: {stop}")
            for pair in line["segments"][action]:
                rows.append(f"  Segment {action}: {separator.join(pair)}")
    for line in report["path_changes"]:
        rows.append(f"Line {line['id']} (unchanged segments)")
        for action in ("added", "removed"):
            for path in line[action]:
                rows.append(f"  Path {action}: {separator.join(path)}")
    if not rows:
        return f"No service changes ({mode})."
    return "\n".join([f"Service changes ({mode})", *rows])


def _load(path):
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as error:
        raise ValueError(f"{path}: {error}") from error


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("before", type=Path)
    parser.add_argument("after", type=Path)
    parser.add_argument("--directed", action="store_true", help="distinguish opposite directions")
    parser.add_argument("--json", action="store_true", help="write a stable JSON report")
    args = parser.parse_args(argv)
    try:
        report = compare(_load(args.before), _load(args.after), directed=args.directed)
    except ValueError as error:
        print(f"error: {error}", file=sys.stderr)
        return 2
    print(json.dumps(report, ensure_ascii=False, indent=2) if args.json else format_text(report))
    return 0


if __name__ == "__main__":
    sys.exit(main())
