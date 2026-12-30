"""Compare left-to-right line orders in two finished Map JSON files.

    python3 tools/lane_diff.py old.json new.json [--json]

Read each segment from the lexicographically smaller station ID. Swaps are
listed in the old order. Unmatched tracks use zero-based indices in their
own map and retain the input direction if either endpoint is unresolved.
"""

import argparse
import json
from collections import defaultdict
from itertools import combinations
from pathlib import Path


def _line_ids(indices, lines, location):
    order = []
    for i, index in enumerate(indices):
        if type(index) is not int or not 0 <= index < len(lines):
            raise ValueError(f"{location}.lines[{i}]: invalid line index {index!r}")
        order.append(lines[index]["id"])
    return order


def _endpoints(points, stations_at):
    if len(points) < 2:
        return [None, None], "too few track points"
    stations = []
    issues = []
    for point in (points[0], points[-1]):
        ids = stations_at.get(tuple(point), [])
        stations.append(ids[0] if len(ids) == 1 else None)
        if not ids:
            issues.append(f"no station at {point}")
        elif len(ids) > 1:
            issues.append(f"multiple stations at {point}")
    if not issues and stations[0] == stations[1]:
        issues.append("same station at both ends")
    return stations, ", ".join(issues)


def _index_tracks(data, side, unmatched):
    lines = data["lines"]
    stations_at = defaultdict(list)
    for i, station in enumerate(data["stations"]):
        _line_ids(station.get("lines", []), lines, f"{side}.stations[{i}]")
        stations_at[tuple(station["at"])].append(station["id"])

    by_pair = defaultdict(list)
    for i, track in enumerate(data["tracks"]):
        # Validate even tracks that cannot be matched.
        order = _line_ids(track["lines"], lines, f"{side}.tracks[{i}]")
        if len(set(order)) != len(order):
            raise ValueError(f"{side}.tracks[{i}]: duplicate line ID")
        stations, reason = _endpoints(track["points"], stations_at)
        if not reason and stations[0] > stations[1]:
            stations.reverse()
            order.reverse()
        entry = {"side": side, "track": i, "stations": stations, "order": order}
        if reason:
            unmatched.append({**entry, "reason": reason})
        else:
            by_pair[tuple(stations)].append(entry)
    return by_pair


def _compare_orders(pair, old, new):
    old_ids = set(old)
    new_pos = {line: i for i, line in enumerate(new)}
    added = [line for line in new if line not in old_ids]
    removed = [line for line in old if line not in new_pos]
    common = [line for line in old if line in new_pos]
    swaps = [[a, b] for a, b in combinations(common, 2) if new_pos[a] > new_pos[b]]
    return {
        "stations": list(pair),
        "old_order": old,
        "new_order": new,
        "added": added,
        "removed": removed,
        "swaps": swaps,
        "swap_count": len(swaps),
    }


def compare_maps(old, new):
    """Compare only station pairs with exactly one track in each map."""
    segments = []
    unmatched = []
    before = _index_tracks(old, "old", unmatched)
    after = _index_tracks(new, "new", unmatched)
    for pair in sorted(before.keys() | after.keys()):
        left, right = before[pair], after[pair]
        if len(left) > 1 or len(right) > 1:
            reason = "multiple tracks for station pair"
        elif not left or not right:
            reason = "missing in old map" if not left else "missing in new map"
        else:
            segments.append(_compare_orders(pair, left[0]["order"], right[0]["order"]))
            continue
        for entry in left + right:
            unmatched.append({**entry, "reason": reason})
    return {"segments": segments, "unmatched": unmatched}


def print_table(report):
    print("from", "to", "old_order", "new_order", "added", "removed", "swap_count", "swaps", sep="\t")
    for row in report["segments"]:
        orders = [",".join(row[key]) or "-" for key in ("old_order", "new_order", "added", "removed")]
        swaps = ", ".join(f"{a}/{b}" for a, b in row["swaps"])
        print(*row["stations"], *orders, row["swap_count"], swaps or "-", sep="\t")
    if report["unmatched"]:
        print("\nUnmatched tracks")
        print("side", "track", "from", "to", "order", "reason", sep="\t")
        for row in report["unmatched"]:
            start, end = row["stations"]
            print(row["side"], row["track"], start or "?", end or "?",
                  ",".join(row["order"]) or "-", row["reason"], sep="\t")


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("old", type=Path)
    parser.add_argument("new", type=Path)
    parser.add_argument("--json", action="store_true", help="write JSON instead of tab-separated tables")
    args = parser.parse_args(argv)
    try:
        old = json.loads(args.old.read_text(encoding="utf-8"))
        new = json.loads(args.new.read_text(encoding="utf-8"))
        report = compare_maps(old, new)
    except (OSError, ValueError, KeyError, TypeError) as error:
        parser.error(str(error))
    if args.json:
        print(json.dumps(report, ensure_ascii=False, indent=2))
    else:
        print_table(report)


if __name__ == "__main__":
    main()
