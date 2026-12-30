"""Flag unusual distances between adjacent stops in a Network JSON file.

    python3 tools/odd_gaps.py network.json [--factor 3] [--json]

Distances are great-circle arcs in metres on a sphere of radius 6,371,000 m.
Coordinates are in degrees. Wrap longitude differences to [-180, 180] to
take the shorter way across the date line.

Each line counts each unordered station pair once. With at least three
nonzero pairs, flag distances above median * factor or below median / factor.
Always list zero distances separately. Positions are zero-based indices into
the original paths, in the order of the reported endpoints even on a return
trip. Findings are advisory and never change the input.
"""

import argparse
import json
import math
from statistics import median


RADIUS_M = 6_371_000
DEFAULT_FACTOR = 3


def metres(a, b):
    """Great-circle distance between two validated stations, using haversines."""
    lat1, lat2 = a["lat"], b["lat"]
    dlat = math.radians(lat2 - lat1)
    if abs(lat1) == 90 or abs(lat2) == 90:
        # Longitude is immaterial at a pole, even for coincident stations.
        return RADIUS_M * abs(dlat)
    dlon = math.radians(math.remainder(b["lon"] - a["lon"], 360))
    h = (math.sin(dlat / 2) ** 2
         + math.cos(math.radians(lat1)) * math.cos(math.radians(lat2))
         * math.sin(dlon / 2) ** 2)
    return 2 * RADIUS_M * math.asin(math.sqrt(min(1, h)))


def _by_id(records, field):
    if not isinstance(records, list):
        raise ValueError(f"expected a {field} array")
    result = {}
    for index, record in enumerate(records):
        key = record.get("id") if isinstance(record, dict) else None
        if not isinstance(key, str) or not key.strip():
            raise ValueError(f"{field}[{index}] needs a nonblank string id")
        if key in result:
            raise ValueError(f"duplicate id {key!r} in {field}")
        result[key] = record
    return result


def _pairs(line, stations):
    paths = line.get("paths")
    if not isinstance(paths, list):
        raise ValueError(f"line {line['id']!r} needs a paths array")
    pairs = {}
    for path_index, path in enumerate(paths):
        where = f"line {line['id']!r} paths[{path_index}]"
        if not isinstance(path, list):
            raise ValueError(f"{where} must be an array")
        for index, stop in enumerate(path):
            if not isinstance(stop, str) or stop not in stations:
                raise ValueError(f"{where}[{index}]: unknown station {stop!r}")
            if index == 0:
                continue
            previous = path[index - 1]
            key = frozenset((previous, stop))
            if key not in pairs:
                pairs[key] = {
                    "from": previous, "to": stop,
                    "distance_m": metres(stations[previous], stations[stop]),
                    "positions": [],
                }
            pair = pairs[key]
            start, end = index - 1, index
            if previous != pair["from"]:
                start, end = end, start
            pair["positions"].append({
                "path": path_index, "from_index": start, "to_index": end,
            })
    return pairs.values()


def _exceeds(value, limit):
    # Subtracting nearby coordinates can put an exact boundary just over it.
    return value > limit and not math.isclose(value, limit)


def _analyze_line(line, stations, factor):
    pairs = _pairs(line, stations)
    samples = [pair["distance_m"] for pair in pairs if pair["distance_m"] > 0]
    reference = median(samples) if samples else None
    comparable = len(samples) >= 3
    gaps = []
    for pair in pairs:
        distance = pair["distance_m"]
        if distance == 0:
            kind = "zero"
        elif not comparable:
            continue
        elif _exceeds(distance, reference * factor):
            kind = "long"
        elif _exceeds(reference / factor, distance):
            kind = "short"
        else:
            continue
        gaps.append({"kind": kind, **pair})
    return {
        "id": line["id"], "nonzero_pairs": len(samples), "median_m": reference,
        "comparable": comparable, "gaps": gaps,
    }


def analyze(network, factor=DEFAULT_FACTOR):
    if not math.isfinite(factor) or factor <= 1:
        raise ValueError("factor must be finite and greater than 1")
    if not isinstance(network, dict):
        raise ValueError("expected a Network object")
    stations = _by_id(network.get("stations"), "stations")
    for key, station in stations.items():
        for field, limit in (("lat", 90), ("lon", 180)):
            value = station.get(field)
            if type(value) not in (int, float) or not -limit <= value <= limit:
                raise ValueError(f"station {key!r} needs numeric {field} in [-{limit}, {limit}]")
    lines = _by_id(network.get("lines"), "lines")
    return {
        "factor": factor,
        "lines": [_analyze_line(line, stations, factor) for line in lines.values()],
    }


def print_report(report):
    for line in report["lines"]:
        reference = line["median_m"]
        label = "n/a" if reference is None else f"{reference:.6g} m"
        status = "" if line["comparable"] else " (insufficient data for comparison)"
        print(f"{line['id']}  median {label}  nonzero pairs {line['nonzero_pairs']}{status}")
        for gap in line["gaps"]:
            positions = ", ".join(
                f"paths[{p['path']}][{p['from_index']}] -> [{p['to_index']}]"
                for p in gap["positions"]
            )
            print(f"  {gap['kind']} {gap['from']} -> {gap['to']}  "
                  f"{gap['distance_m']:.6g} m  {positions}")


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("network", help="Network JSON file")
    parser.add_argument("--factor", type=float, default=DEFAULT_FACTOR,
                        help="comparison factor greater than 1 (default: %(default)s)")
    parser.add_argument("--json", action="store_true", help="print the report as JSON")
    args = parser.parse_args(argv)
    try:
        with open(args.network, encoding="utf-8") as source:
            report = analyze(json.load(source), args.factor)
    except (OSError, ValueError) as error:
        parser.error(str(error))
    if args.json:
        print(json.dumps(report, ensure_ascii=False, allow_nan=False, indent=2))
    else:
        print_report(report)


if __name__ == "__main__":
    main()
