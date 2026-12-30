"""Compare station-to-station tracks in two finished Map JSON files.

    python3 tools/track_diff.py before.json after.json [--json]

Match endpoints at exact station coordinates in each map, then match unordered
station IDs across maps. Never join tracks through an unmarked crossing.
Track indices in the report are zero-based indices in the original maps.
"""

import argparse
import json
import math
import sys
from collections import Counter, defaultdict
from pathlib import Path


DETOUR_BASIS = (
    "Detour = track length in grid cells / Euclidean endpoint distance. "
    "The engine uses the octilinear shortest path instead. "
    "Detour is undefined for coincident endpoints."
)


def _direction(a, b):
    dx, dy = b[0] - a[0], b[1] - a[1]
    length = math.hypot(dx, dy)
    return dx / length, dy / length


def _measure(points):
    corners = []
    for point in points:
        if corners and point == corners[-1]:
            continue
        if len(corners) >= 2:
            # Compare unit vectors so that scale cancels and a U-turn remains.
            incoming = _direction(corners[-2], corners[-1])
            outgoing = _direction(corners[-1], point)
            if math.dist(incoming, outgoing) <= 1e-12:
                corners.pop()
        corners.append(point)
    length = math.fsum(math.dist(a, b) for a, b in zip(corners, corners[1:]))
    direct = math.dist(corners[0], corners[-1])
    detour = length / direct if direct else None
    if not math.isfinite(length) or (detour is not None and not math.isfinite(detour)):
        raise ValueError("track length or detour exceeds the numeric range")
    return {
        "bends": max(0, len(corners) - 2),
        "length": length,
        "detour": detour,
    }


def _records(drawing, name, side):
    rows = drawing.get(name) if isinstance(drawing, dict) else None
    if not isinstance(rows, list):
        raise ValueError(f"{side}.{name}: expected an array in a finished Map")
    for i, row in enumerate(rows):
        if not isinstance(row, dict):
            raise ValueError(f"{side}.{name}[{i}]: expected an object")
        yield i, row


def _point(value, where):
    if not (isinstance(value, list) and len(value) == 2
            and all(type(x) in (int, float) and math.isfinite(x) for x in value)):
        raise ValueError(f"{where}: expected two finite coordinates")
    return tuple(value)


def _index(drawing, side, skipped):
    stations = defaultdict(list)
    ids = Counter()
    for i, station in _records(drawing, "stations", side):
        key = station.get("id")
        if not isinstance(key, str):
            raise ValueError(f"{side}.stations[{i}].id: expected a string")
        at = _point(station.get("at"), f"{side}.stations[{i}].at")
        stations[at].append(key)
        ids[key] += 1

    groups = defaultdict(list)
    for i, track in _records(drawing, "tracks", side):
        points = track.get("points")
        where = f"{side}.tracks[{i}].points"
        if not isinstance(points, list) or len(points) < 2:
            raise ValueError(f"{where}: expected at least two points")
        for j, point in enumerate(points):
            _point(point, f"{where}[{j}]")
        ends = []
        for point in (points[0], points[-1]):
            matches = stations.get(tuple(point))
            if not matches or len(matches) != 1 or ids[matches[0]] != 1:
                reason = "ambiguous_station" if matches else "no_station"
                skipped.append({"side": side, "track": i, "reason": reason, "at": point})
                break
            ends.append(matches[0])
        else:
            groups[tuple(sorted(ends))].append(i)
    return groups


def compare(before, after):
    """Return all comparable pairs ranked by signed detour change (after - before)."""
    endpoints, parallel = [], []
    old = _index(before, "before", endpoints)
    new = _index(after, "after", endpoints)
    compared, added, removed = [], [], []
    for key in sorted(old.keys() | new.keys()):
        pair = list(key)
        left, right = old[key], new[key]
        # A duplicate on either side also disqualifies the other side's match.
        if len(left) > 1 or len(right) > 1:
            parallel.append({"pair": pair, "before": left, "after": right})
            continue
        a = _measure(before["tracks"][left[0]]["points"]) if left else None
        b = _measure(after["tracks"][right[0]]["points"]) if right else None
        if a is None:
            added.append({"pair": pair, "after": b})
        elif b is None:
            removed.append({"pair": pair, "before": a})
        else:
            delta = {
                k: b[k] - a[k] if a[k] is not None and b[k] is not None else None
                for k in a
            }
            compared.append({"pair": pair, "before": a, "after": b, "delta": delta})

    # Stable sort keeps station ID order for ties. Undefined ratios come last.
    def rank(row):
        change = row["delta"]["detour"]
        return (change is None, -(change or 0))

    compared.sort(key=rank)
    return {
        "detour_basis": DETOUR_BASIS,
        "compared": compared,
        "added": added,
        "removed": removed,
        "uncompared": {"parallel": parallel, "endpoints": endpoints},
    }


def _number(value, signed=False):
    if value is None:
        return "n/a"
    return format(value, "+.6g" if signed else ".6g")


def _table(rows, side=None):
    table = [["Station pair", "Bends", "Length (cells)", "Detour"]]
    for row in rows:
        cells = [" -- ".join(row["pair"])]
        for field in ("bends", "length", "detour"):
            if side:
                cells.append(_number(row[side][field]))
            else:
                a, b = _number(row["before"][field]), _number(row["after"][field])
                cells.append(f"{a} -> {b} ({_number(row['delta'][field], signed=True)})")
        table.append(cells)
    widths = [max(map(len, column)) for column in zip(*table)]
    return ["  ".join(cell.ljust(w) for cell, w in zip(row, widths)).rstrip() for row in table]


def format_text(report):
    lines = [report["detour_basis"], "", "Compared (before -> after, delta)"]
    lines.extend(_table(report["compared"]))
    for action, side in (("added", "after"), ("removed", "before")):
        if report[action]:
            lines.extend(["", action.title(), *_table(report[action], side)])
    skipped = report["uncompared"]
    if skipped["parallel"] or skipped["endpoints"]:
        lines.extend(["", "Uncompared (zero-based track indices)"])
        for row in skipped["parallel"]:
            pair = " -- ".join(row["pair"])
            lines.append(f"{pair}: parallel tracks, before {row['before']}, after {row['after']}")
        for row in skipped["endpoints"]:
            reason = row["reason"].replace("_", " ")
            lines.append(f"{row['side']} track {row['track']}: {reason} at {row['at']}")
    return "\n".join(lines)


def _load(path):
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as error:
        raise ValueError(f"{path}: {error}") from error


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0], epilog=DETOUR_BASIS)
    parser.add_argument("before", type=Path)
    parser.add_argument("after", type=Path)
    parser.add_argument("--json", action="store_true", help="write JSON instead of a table")
    args = parser.parse_args(argv)
    try:
        report = compare(_load(args.before), _load(args.after))
        if args.json:
            print(json.dumps(report, ensure_ascii=False, indent=2, allow_nan=False))
        else:
            print(format_text(report))
    except (ValueError, OverflowError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
