"""Merge two Network files using explicit [left station ID, right station ID] pairs.

    python3 -B tools/merge_nets.py west.json east.json pairs.json --tolerance-m 50

Use [] for no matches. Each ID can occur only once on its side. Matching
never uses station names. The left station supplies the ID, main name and
coordinates. Translations on shared stations and map titles must agree for
any common language. Both source credits appear in attribution.

Each "-" reads one line of JSON from stdin. This example joins two lines
at Hub and keeps the two Park stations separate.

    python3 -B tools/merge_nets.py - - - <<'JSON'
{"name":"West","stations":[{"id":"1","name":"Park","lon":1,"lat":2},{"id":"2","name":"Hub","lon":1.01,"lat":2}],"lines":[{"id":"2","name":"Red","color":"#ee0000","paths":[["1","2"]]}]}
{"name":"East","stations":[{"id":"3","name":"Hub","lon":1.01,"lat":2},{"id":"1","name":"Park","lon":1.02,"lat":2}],"lines":[{"id":"2","name":"Blue","color":"#0000ee","paths":[["3","1"]]}]}
[["2","3"]]
JSON

Stdout is a drawable Network with an extra id_map. For example,
id_map.left.stations["2"] and id_map.right.stations["3"] both give
"left:s:2", while id_map.right.lines["2"] gives "right:l:2".
Paths retain all calls in order. Walks from a station to itself are omitted.
"""

import argparse
import json
import math
import re
import sys
from pathlib import Path

if __package__:
    from . import geojson_out as geo
    from .odd_gaps import metres
else:
    import geojson_out as geo
    from odd_gaps import metres


DEFAULT_TOLERANCE_M = 50


def _records(network, side, table):
    seen = {}
    field = f"{side}.{table}"
    for i, row in enumerate(geo.array(network.get(table), field)):
        at = f"{field}[{i}]"
        if not isinstance(row, dict):
            raise ValueError(f"{at}: expected an object")
        key = geo.text(row.get("id"), at + ".id")
        if all(c == "\ufeff" or (c.isspace() and c != "\x85") for c in key):
            raise ValueError(f"{at}.id: expected a nonblank ID")
        if key in seen:
            raise ValueError(f"{at}.id and {seen[key]}.id: duplicate ID {key!r}")
        seen[key] = at
        yield at, row


def _stations(network, side):
    stations = {}
    for at, row in _records(network, side, "stations"):
        geo.titles(row, at + ".")
        geo.coordinate(row.get("lon"), at + ".lon", 180)
        geo.coordinate(row.get("lat"), at + ".lat", 90)
        stations[row["id"]] = (at, row)
    return stations


def _matches(pairs, left, right):
    used = ({}, {})
    for i, pair in enumerate(geo.array(pairs, "pairs")):
        if not isinstance(pair, list) or len(pair) != 2:
            raise ValueError(f"pairs[{i}]: expected [left station ID, right station ID]")
        for j, (side, stations) in enumerate((("left", left), ("right", right))):
            at = f"pairs[{i}][{j}]"
            key = pair[j]
            if not isinstance(key, str) or key not in stations:
                raise ValueError(f"{at}: unknown {side} station {key!r}")
            if key in used[j]:
                prev = used[j][key]
                raise ValueError(f"{at} and pairs[{prev}][{j}]: {stations[key][0]}.id {key!r} "
                                 f"matched twice in {pair!r} and {pairs[prev]!r}")
            used[j][key] = i
        yield pair


def _translations(a, b, where_a, where_b):
    names = dict(a.get("names", {}))
    for lang, name in b.get("names", {}).items():
        if lang in names and names[lang] != name:
            raise ValueError(f"conflicting translations: {where_a}.names.{lang} = {names[lang]!r}, "
                             f"{where_b}.names.{lang} = {name!r}")
        names[lang] = name
    return names


def _join_stations(left, right, pairs, tolerance_m, ids):
    a = _stations(left, "left")
    b = _stations(right, "right")
    matches = dict(_matches(pairs, a, b))
    stations = []
    for key, (at, row) in a.items():
        new_id = ids["left"]["stations"][key] = "left:s:" + key
        station = {**row, "id": new_id}
        if key in matches:
            other_id = matches[key]
            other_at, other = b[other_id]
            distance = metres(row, other)
            if distance > tolerance_m:
                raise ValueError(f"{at} {key!r} ({row['lon']}, {row['lat']}) and "
                                 f"{other_at} {other_id!r} ({other['lon']}, {other['lat']}) "
                                 f"are {distance} m apart, exceeding tolerance {tolerance_m} m")
            if "names" in row or "names" in other:
                station["names"] = _translations(row, other, at, other_at)
            ids["right"]["stations"][other_id] = new_id
        stations.append(station)
    for key, (_, row) in b.items():
        if key not in ids["right"]["stations"]:
            new_id = ids["right"]["stations"][key] = "right:s:" + key
            stations.append({**row, "id": new_id})
    return stations


def _rewrite(path, at, stations):
    result = []
    for i, key in enumerate(geo.array(path, at)):
        if not isinstance(key, str) or key not in stations:
            raise ValueError(f"{at}[{i}]: unknown station {key!r}")
        result.append(stations[key])
    return result


def _services(network, side, ids, result):
    has_track = False
    for at, line in _records(network, side, "lines"):
        geo.text(line.get("name"), at + ".name")
        color = geo.text(line.get("color"), at + ".color")
        if not re.fullmatch(r"#[0-9a-fA-F]{6}", color):
            raise ValueError(f"{at}.color: expected #RRGGBB")
        if line.get("mode", "metro") not in ("metro", "rail", "tram", "monorail"):
            raise ValueError(f"{at}.mode: expected metro, rail, tram or monorail")
        if "short" in line:
            geo.text(line["short"], at + ".short")
        paths = []
        for i, path in enumerate(geo.array(line.get("paths"), at + ".paths")):
            stops = _rewrite(path, f"{at}.paths[{i}]", ids["stations"])
            paths.append(stops)
            has_track = has_track or any(stop != stops[0] for stop in stops)
        key = line["id"]
        new_id = ids["lines"][key] = side + ":l:" + key
        # Keep the original badge when it defaulted to the old line ID.
        result["lines"].append({**line, "id": new_id, "short": line.get("short") or key, "paths": paths})
    if not has_track:
        raise ValueError(f"{side}.lines: no path connects two distinct stations")
    for i, link in enumerate(geo.array(network.get("links", []), side + ".links")):
        at = f"{side}.links[{i}]"
        pair = _rewrite(link, at, ids["stations"])
        if len(pair) != 2:
            raise ValueError(f"{at}: expected two station IDs")
        if pair[0] != pair[1]:
            result["links"].append(pair)


def _water(network, side):
    bodies = network.get("water", [])
    try:
        geo.check_water(bodies)
    except ValueError as error:
        raise ValueError(f"{side}.{error}") from error
    for i, body in enumerate(bodies):
        at = f"{side}.water[{i}]"
        geo.titles(body, at + ".")
        if body["kind"] == "river":
            if len(body["points"]) < 2:
                raise ValueError(f"{at}.points: expected at least two points")
            width = body.get("width_m", 1)
            if type(width) not in (int, float) or not 0 < width < math.inf:
                raise ValueError(f"{at}.width_m: expected a finite positive width")
        else:
            if not body["rings"]:
                raise ValueError(f"{at}.rings: expected at least one ring")
            for j, ring in enumerate(body["rings"]):
                if len(ring) < 3:
                    raise ValueError(f"{at}.rings[{j}]: expected at least three points")
    return bodies


def _verify_paths(sources, result):
    # Each source has its own inverse: one shared ID can have two old IDs.
    paths = {line["id"]: line["paths"] for line in result["lines"]}
    served = set()
    for side, network in sources.items():
        ids = result["id_map"][side]
        old = {new_id: key for key, new_id in ids["stations"].items()}
        for i, line in enumerate(network["lines"]):
            at = f"{side}.lines[{i}].paths"
            trips = paths[ids["lines"][line["id"]]]
            if len(trips) != len(line["paths"]):
                raise ValueError(f"{at}: path count changed")
            for j, trip in enumerate(trips):
                if [old.get(stop) for stop in trip] != line["paths"][j]:
                    raise ValueError(f"{at}[{j}]: cannot recover original stops from id_map")
                served.update(trip)
    for side, network in sources.items():
        station_ids = result["id_map"][side]["stations"]
        for i, station in enumerate(network["stations"]):
            if station_ids[station["id"]] not in served:
                raise ValueError(f"{side}.stations[{i}].id: no service at {station['id']!r}")


def _join_text(values, separator):
    return separator.join(dict.fromkeys(value for value in values if value.strip()))


def merge(left, right, pairs, *, tolerance_m=DEFAULT_TOLERANCE_M):
    """Return one Network including source-to-result station and line ID tables."""
    if type(tolerance_m) not in (int, float) or not 0 <= tolerance_m < math.inf:
        raise ValueError("--tolerance-m must be finite and nonnegative")
    sources = {"left": left, "right": right}
    credits = []
    for side, network in sources.items():
        if not isinstance(network, dict):
            raise ValueError(f"{side}: expected a Network object")
        geo.titles(network, side + ".")
        if "attribution" in network:
            credits.append(geo.text(network["attribution"], side + ".attribution"))

    ids = {side: {"stations": {}, "lines": {}} for side in sources}
    result = {
        "name": _join_text([left["name"], right["name"]], " + "),
        "stations": _join_stations(left, right, pairs, tolerance_m, ids),
        "lines": [], "links": [], "water": [], "id_map": ids,
    }
    if "names" in left or "names" in right:
        result["names"] = _translations(left, right, "left", "right")
    if credits:
        result["attribution"] = _join_text(credits, " | ")
    for side, network in sources.items():
        _services(network, side, ids[side], result)
        result["water"].extend(_water(network, side))

    _verify_paths(sources, result)
    return result


def _read(path):
    try:
        raw = sys.stdin.readline() if path == Path("-") else path.read_text(encoding="utf-8-sig")
        return json.loads(raw)
    except (OSError, ValueError) as error:
        raise ValueError(f"{path}: {error}") from error


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("left", type=Path, help="left Network JSON")
    parser.add_argument("right", type=Path, help="right Network JSON")
    parser.add_argument("pairs", type=Path, help="JSON array of one-to-one station ID pairs")
    parser.add_argument("--tolerance-m", type=float, default=DEFAULT_TOLERANCE_M,
                        help="maximum great-circle separation in metres, inclusive (default: %(default)s)")
    args = parser.parse_args(argv)
    try:
        result = merge(_read(args.left), _read(args.right), _read(args.pairs),
                       tolerance_m=args.tolerance_m)
        output = json.dumps(result, ensure_ascii=False, allow_nan=False, indent=2)
        print(output)
    except (ValueError, RecursionError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
