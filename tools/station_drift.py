"""Compare station positions in two finished Map JSON files, in grid cells.

    python3 tools/station_drift.py old.json new.json
    python3 tools/station_drift.py old.json new.json --anchors A B --json

Differences are new minus old, positive right and down. With anchors, dx, dy,
distance and statistics use the old grid after alignment. Raw distance always
uses the original coordinates. Statistics include all common stations.
"""

import argparse
import json
import math
from statistics import median


def positions(drawing, source):
    if not isinstance(drawing, dict) or not isinstance(drawing.get("stations"), list):
        raise ValueError(f"{source} map needs a stations array")

    points = {}
    for index, station in enumerate(drawing["stations"]):
        if not isinstance(station, dict) or not isinstance(station.get("id"), str):
            raise ValueError(f"{source} stations[{index}] needs a string id")
        name = station["id"]
        if name in points:
            raise ValueError(f"duplicate station id {name!r} in {source} map")
        at = station.get("at")
        if not (
            isinstance(at, list) and len(at) == 2
            and all(type(v) in (int, float) and math.isfinite(v) for v in at)
        ):
            raise ValueError(f"{source} station {name!r} needs two finite coordinates in 'at'")
        points[name] = complex(*at)
    return points


def anchor_transform(old, new, anchors):
    a, b = anchors
    if a == b:
        raise ValueError("anchor ids must be distinct")
    for source, points in (("old", old), ("new", new)):
        for name in anchors:
            if name not in points:
                raise ValueError(f"missing anchor {name!r} in {source} map")
        if points[a] == points[b]:
            raise ValueError(f"coincident anchors in {source} map")

    # Avoid rounding in complex division when the map only needs translation.
    before = old[b] - old[a]
    after = new[b] - new[a]
    # The complex ratio rotates and scales the new anchor vector without reflection.
    factor = 1 if before == after else before / after
    return old[a], new[a], factor


def compare(old_map, new_map, anchors=None):
    old = positions(old_map, "old")
    new = positions(new_map, "new")
    if anchors is not None:
        old_origin, new_origin, factor = anchor_transform(old, new, anchors)

    rows = []
    for name in old.keys() & new.keys():
        raw = new[name] - old[name]
        if anchors is None:
            delta = raw
        elif name in anchors:
            delta = 0j
        elif factor == 1:
            delta = raw - (new_origin - old_origin)
        else:
            # Subtract in anchor-relative coordinates to avoid rounding on translation back.
            delta = (new[name] - new_origin) * factor - (old[name] - old_origin)
        distance = abs(delta)
        raw_distance = abs(raw)
        if not math.isfinite(distance) or not math.isfinite(raw_distance):
            raise ValueError(f"distance out of range for station {name!r}")
        rows.append({
            "id": name, "dx": delta.real, "dy": delta.imag,
            "distance": distance, "raw_distance": raw_distance,
        })
    rows.sort(key=lambda row: (-row["distance"], row["id"]))
    return {
        "units": "grid cells",
        "anchors": anchors,
        "added": sorted(new.keys() - old.keys()),
        "removed": sorted(old.keys() - new.keys()),
        "stations": rows,
        "max_distance": rows[0]["distance"] if rows else None,
        "median_distance": median(row["distance"] for row in rows) if rows else None,
    }


def print_table(report):
    anchors = report["anchors"]
    mode = "Aligned to " + ", ".join(anchors) if anchors else "Raw displacement"
    print(f"{mode} (grid cells, +x right, +y down)")
    print("Added:", ", ".join(report["added"]) or "-")
    print("Removed:", ", ".join(report["removed"]) or "-")
    rows = report["stations"]
    if not rows:
        print("No data (no common stations).")
        return

    columns = ["dx", "dy", "distance"]
    if anchors:
        columns.append("raw_distance")
    width = max(2, max(len(row["id"]) for row in rows))
    print(f"{'id':<{width}}", *(f"{key:>13}" for key in columns))
    for row in rows:
        print(f"{row['id']:<{width}}", *(f"{row[key]:13.6g}" for key in columns))
    print(f"Max: {report['max_distance']:.6g}  Median: {report['median_distance']:.6g}")


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("old", help="old Map JSON")
    parser.add_argument("new", help="new Map JSON")
    parser.add_argument("--anchors", nargs=2, metavar=("A", "B"),
                        help="align the new map to the old using two common station ids")
    parser.add_argument("--json", action="store_true", help="print JSON instead of a table")
    args = parser.parse_args(argv)
    try:
        with open(args.old, encoding="utf-8") as before, open(args.new, encoding="utf-8") as after:
            report = compare(json.load(before), json.load(after), args.anchors)
        if args.json:
            print(json.dumps(report, ensure_ascii=False, allow_nan=False, indent=2))
        else:
            print_table(report)
    except (OSError, ValueError, OverflowError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()
