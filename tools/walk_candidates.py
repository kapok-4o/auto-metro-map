"""Find nearby stations on disjoint sets of lines for manual walking review.

    python3 -B tools/walk_candidates.py city.json --radius-m 300 --min-hops 4

Distances follow great-circle arcs on a sphere of radius 6,371,000 m.
Count one rail hop per pair of consecutive stops in either direction.
Changing lines at the same station costs no hops. Existing walks exclude
pairs and are ignored when counting hops. Walking routes are unverified.
This tool only prints a report and adds no links.

In this example X and C are disconnected by rail. A to B takes three hops
via X and Y.

    python3 -B tools/walk_candidates.py - --min-hops 3 <<'JSON'
{"name":"Sample","stations":[
  {"id":"A","name":"Park","lon":0,"lat":0},
  {"id":"B","name":"Park","lon":0.001,"lat":0},
  {"id":"X","name":"West","lon":0.02,"lat":0},
  {"id":"C","name":"Pier","lon":0.021,"lat":0},
  {"id":"Y","name":"East","lon":0.04,"lat":0},
  {"id":"Z","name":"Hill","lon":0.06,"lat":0}],
 "lines":[
  {"id":"R","name":"Red","color":"#cc0000","paths":[["A","X","Y"]]},
  {"id":"B","name":"Blue","color":"#0000cc","paths":[["B","Y"]]},
  {"id":"G","name":"Green","color":"#00cc00","paths":[["C","Z"]]}]}
JSON
"""

import argparse
import json
import math
import sys
from collections import defaultdict, deque
from itertools import product

if __package__:
    from . import geojson_out as geo
    from .odd_gaps import RADIUS_M, metres
    from .shrink_case import read_json
else:
    import geojson_out as geo
    from odd_gaps import RADIUS_M, metres
    from shrink_case import read_json


DEFAULT_RADIUS_M = 300
DEFAULT_MIN_HOPS = 4
NOTICE = ("Distances are straight-line estimates. Walking routes are unverified. "
          "Check entrances and barriers. No links are added.")


def _index(network):
    if not isinstance(network, dict):
        raise ValueError("expected a Network object")
    stations = {}
    for field, station in geo.rows(network, "stations"):
        geo.coordinate(station.get("lon"), field + ".lon", 180)
        geo.coordinate(station.get("lat"), field + ".lat", 90)
        geo.text(station.get("name", ""), field + ".name")
        stations[station["id"]] = station

    serving = defaultdict(set)
    rail = {key: set() for key in stations}
    for field, line in geo.rows(network, "lines"):
        paths = geo.array(line.get("paths"), field + ".paths")
        for i, path in enumerate(paths):
            geo.resolve(path, f"{field}.paths[{i}]", stations)
            for stop in path:
                serving[stop].add(line["id"])
            for a, b in zip(path, path[1:]):
                if a != b:
                    rail[a].add(b)
                    rail[b].add(a)
    if not any(rail.values()):
        raise ValueError("expected a path between distinct stations")

    walks = set()
    for i, link in enumerate(geo.array(network.get("links", []), "links")):
        if len(geo.resolve(link, f"links[{i}]", stations)) != 2:
            raise ValueError(f"links[{i}]: expected a pair of station IDs")
        walks.add(tuple(sorted(link)))
    return stations, serving, rail, walks


def _cell(station, width):
    """Use Cartesian coordinates so the grid has no seam or special polar cells."""
    lat, lon = math.radians(station["lat"]), math.radians(station["lon"])
    r = RADIUS_M * math.cos(lat)
    xyz = r * math.cos(lon), r * math.sin(lon), RADIUS_M * math.sin(lat)
    return tuple(math.floor(value / width) for value in xyz)


def _nearby(stations, serving, walks, radius_m):
    # A chord is no longer than its arc, so only the 27 adjacent or same
    # cells can contain matches. Pad the grid against coordinate roundoff.
    # Subtracting longitudes near 180 degrees can lose a few nanometres.
    limit = radius_m + 1e-8
    width = max(1, limit) + 1e-6
    cells = defaultdict(list)
    for a in sorted(serving, reverse=True):
        x, y, z = _cell(stations[a], width)
        nearby = {}
        for dx, dy, dz in product((-1, 0, 1), repeat=3):
            for b in cells.get((x + dx, y + dy, z + dz), ()):
                if (a, b) in walks or not serving[a].isdisjoint(serving[b]):
                    continue
                distance = metres(stations[a], stations[b])
                if distance <= limit:
                    nearby[b] = distance
        # Only larger IDs have been indexed, so each pair is tested once.
        cells[x, y, z].append(a)
        if nearby:
            yield a, nearby


def _components(rail):
    """Label rail components once so unreachable targets never force a full search."""
    component = {}
    for root in rail:
        if root in component:
            continue
        component[root] = root
        stack = [root]
        while stack:
            for stop in rail[stack.pop()]:
                if stop not in component:
                    component[stop] = root
                    stack.append(stop)
    return component


def _rail_hops(rail, component, start, targets):
    """One breadth-first search for all nearby destinations of this station."""
    remaining = {stop for stop in targets if component[stop] == component[start]}
    if not remaining:
        return {}
    hops = {start: 0}
    queue = deque([start])
    while queue and remaining:
        stop = queue.popleft()
        for other in rail[stop]:
            if other not in hops:
                hops[other] = hops[stop] + 1
                remaining.discard(other)
                queue.append(other)
    return hops


def analyze(network, radius_m=DEFAULT_RADIUS_M, min_hops=DEFAULT_MIN_HOPS):
    """Return a stable, JSON-ready report without editing the network."""
    if type(radius_m) not in (int, float) or not math.isfinite(radius_m) or radius_m <= 0:
        raise ValueError("--radius-m must be finite and positive")
    if type(min_hops) is not int or min_hops < 1:
        raise ValueError("--min-hops must be a positive integer")
    stations, serving, rail, walks = _index(network)
    component = _components(rail)
    disconnected, detours = [], []
    for a, nearby in _nearby(stations, serving, walks, radius_m):
        hops = _rail_hops(rail, component, a, nearby)
        for b, distance in nearby.items():
            count = hops.get(b)
            if count is not None and count < min_hops:
                continue
            row = {
                "from": a, "to": b,
                "from_name": stations[a].get("name", ""), "to_name": stations[b].get("name", ""),
                "from_lines": sorted(serving[a]), "to_lines": sorted(serving[b]),
                "distance_m": distance, "rail_hops": count,
            }
            if count is None:
                row["reason"] = "No rail path"
                disconnected.append(row)
            else:
                row["reason"] = f"Shortest rail trip takes {count} hops"
                detours.append(row)

    disconnected.sort(key=lambda r: (r["distance_m"], r["from"], r["to"]))
    detours.sort(key=lambda r: (-r["rail_hops"], r["distance_m"], r["from"], r["to"]))
    return {
        "notice": NOTICE, "radius_m": radius_m, "min_hops": min_hops,
        "disconnected": disconnected, "detours": detours,
    }


def print_report(report):
    print(report["notice"])
    print(f"Straight-line radius {report['radius_m']:g} m, minimum {report['min_hops']} rail hops")
    for title, rows in (("Disconnected by rail", report["disconnected"]),
                        ("Rail detours", report["detours"])):
        print(f"{title} ({len(rows)})")
        for row in rows:
            print(f"  {row['from']!r} {row['from_name']!r} {row['from_lines']} -- "
                  f"{row['to']!r} {row['to_name']!r} {row['to_lines']}  "
                  f"{row['distance_m']:.2f} m  {row['reason']}")


def main(argv=None):
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument("network", help="Network JSON file, or - for stdin")
    parser.add_argument("--radius-m", type=float, default=DEFAULT_RADIUS_M,
                        help="maximum straight-line metres, inclusive (default: %(default)s)")
    parser.add_argument("--min-hops", type=int, default=DEFAULT_MIN_HOPS,
                        help="minimum rail intervals for a detour, inclusive (default: %(default)s)")
    parser.add_argument("--json", action="store_true", help="print the report as JSON")
    args = parser.parse_args(argv)
    try:
        if args.network == "-":
            network = read_json(sys.stdin.read())
        else:
            with open(args.network, encoding="utf-8-sig") as source:
                network = read_json(source.read())
        report = analyze(network, args.radius_m, args.min_hops)
    except (OSError, ValueError) as error:
        parser.error(str(error))
    if args.json:
        print(json.dumps(report, ensure_ascii=False, indent=2, allow_nan=False))
    else:
        print_report(report)


if __name__ == "__main__":
    main()
