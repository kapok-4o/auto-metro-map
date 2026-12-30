"""Append a local water-only GeoJSON FeatureCollection to a Network on stdout.

  python3 -B tools/water_in.py city.json water.geojson --attribution "Town survey" > wet.json

Use a new output file. Both inputs are read-only. Use - for stdin, or - -
for one Network and one FeatureCollection on consecutive lines.

Example water.geojson (coordinates are [longitude, latitude] in degrees):
  {"type":"FeatureCollection","attribution":"Town survey","features":[
    {"type":"Feature","properties":{"name":"溪","names":{"en":"Creek"},"width_m":12},
     "geometry":{"type":"LineString","coordinates":[[121,31],[121.01,31.02]]}},
    {"type":"Feature","properties":{"name":"Lake"},
     "geometry":{"type":"Polygon","coordinates":[[[121,31],[121.01,31],[121,31.01],[121,31]]]}}
  ]}

LineString and MultiLineString supply river centre lines. Omit width_m if
unknown. Polygon and MultiPolygon supply areas with explicitly closed rings.
Each part becomes one water entry, keeping all holes with their shoreline.
Give a nonblank credit via --attribution, or attribution/source on the
collection or in each feature's properties. Existing credits are retained.
"""

import argparse
import json
import re
import sys
from itertools import groupby
from pathlib import Path

if __package__:
    from . import geojson_in, geojson_out as geo
else:
    import geojson_in
    import geojson_out as geo


def nonempty(value, field):
    if not geo.array(value, field):
        raise ValueError(f"{field}: expected a nonempty array")
    return value


def check_width(width, field):
    if type(width) not in (int, float) or not 0 < width <= sys.float_info.max:
        raise ValueError(f"{field}: expected a finite positive width in metres")


def check_network(network):
    """Validate in place without converting transit paths to GeoJSON lines."""
    if not isinstance(network, dict):
        raise ValueError("network: expected a Network object")
    geo.titles(network)
    stations = {}
    for at, station in geo.rows(network, "stations"):
        geo.titles(station, at + ".")
        geo.coordinate(station.get("lon"), at + ".lon", 180)
        geo.coordinate(station.get("lat"), at + ".lat", 90)
        stations[station["id"]] = station

    has_track = False
    for at, line in geo.rows(network, "lines"):
        geo.titles(line, at + ".")
        if "short" in line:
            geo.text(line["short"], at + ".short")
        if line.get("mode", "metro") not in ("metro", "rail", "tram", "monorail"):
            raise ValueError(f"{at}.mode: unknown service mode")
        color = line.get("color")
        if not isinstance(color, str) or not re.fullmatch(r"#[0-9a-fA-F]{6}", color):
            raise ValueError(f"{at}.color: expected #RRGGBB")
        for i, path in enumerate(geo.array(line.get("paths"), at + ".paths")):
            geo.resolve(path, f"{at}.paths[{i}]", stations)
            if len(set(path)) >= 2:
                has_track = True
    if not has_track:
        raise ValueError("lines: no path connects two distinct stations")
    for i, link in enumerate(geo.array(network.get("links", []), "links")):
        if len(geo.resolve(link, f"links[{i}]", stations)) != 2:
            raise ValueError(f"links[{i}]: expected a pair of station IDs")

    water = network.get("water", [])
    geo.check_water(water)
    for i, body in enumerate(water):
        at = f"water[{i}]"
        geo.titles(body, at + ".")
        if body["kind"] == "river":
            if len(body["points"]) < 2:
                raise ValueError(f"{at}.points: expected at least two positions")
            if "width_m" in body:
                check_width(body["width_m"], at + ".width_m")
        else:
            for j, ring in enumerate(nonempty(body["rings"], at + ".rings")):
                if len(ring) < 3:
                    raise ValueError(f"{at}.rings[{j}]: expected at least three positions")


def positions(points, field, *, ring=False):
    geo.check_points(points, f"GeoJSON [longitude, latitude] at {field}")
    last = f"{field}[{len(points) - 1}]" if points else field
    if ring:
        if len(points) < 4:
            raise ValueError(f"{last}: a closed ring needs at least four positions")
        if points[-1] != points[0]:
            raise ValueError(f"{last}: ring must close at {field}[0]")
        # The Network closes rings implicitly. Collapse repeated seam vertices
        # only after checking every original position at its GeoJSON index.
        points = [point for point, _ in groupby(points)][:-1]
    minimum = 3 if ring else 2
    if len(set(map(tuple, points))) < minimum:
        raise ValueError(f"{last}: expected at least {minimum} distinct vertices")
    return points


def water_parts(geometry, properties, field):
    kind = geometry.get("type") if isinstance(geometry, dict) else None
    if kind not in ("LineString", "MultiLineString", "Polygon", "MultiPolygon"):
        raise ValueError(f"{field}.geometry: expected a (Multi)LineString or (Multi)Polygon")

    prefix = field + ".properties."
    titles = geo.titles(properties, prefix)
    geojson_in.text(titles["name"], prefix + "name")
    river = kind.endswith("LineString")
    if river and "width_m" in properties:
        check_width(properties["width_m"], prefix + "width_m")
        titles["width_m"] = properties["width_m"]

    path = field + ".geometry.coordinates"
    coords = nonempty(geometry.get("coordinates"), path)
    multi = kind.startswith("Multi")
    for i, part in enumerate(coords if multi else [coords]):
        at = f"{path}[{i}]" if multi else path
        if river:
            yield {"kind": "river", **titles, "points": positions(part, at)}
        else:
            rings = [positions(ring, f"{at}[{j}]", ring=True)
                     for j, ring in enumerate(nonempty(part, at))]
            yield {"kind": "area", **titles, "rings": rings}


def credits(record, prefix):
    return [geojson_in.text(record[key], prefix + key)
            for key in ("attribution", "source") if key in record]


def add_water(network, collection, attribution=None):
    """Build a new Network without editing either input."""
    check_network(network)
    old = geo.text(network.get("attribution", ""), "network.attribution")
    water = network.get("water", []).copy()
    if not isinstance(collection, dict) or collection.get("type") != "FeatureCollection":
        raise ValueError("water: expected a GeoJSON FeatureCollection")
    sources = credits(collection, "")
    if attribution is not None:
        sources.append(geojson_in.text(attribution, "--attribution"))
    shared = bool(sources)
    for i, feature in enumerate(nonempty(collection.get("features"), "features")):
        field = f"features[{i}]"
        if not isinstance(feature, dict) or feature.get("type") != "Feature":
            raise ValueError(f"{field}: expected a Feature")
        props = feature.get("properties")
        if not isinstance(props, dict):
            raise ValueError(f"{field}.properties: expected an object")
        water.extend(water_parts(feature.get("geometry"), props, field))
        local = credits(props, field + ".properties.")
        if not shared and not local:
            raise ValueError(f"{field}: missing water source, supply --attribution")
        sources.extend(local)

    existing = {old, *old.split(" | ")}
    combined = [old] if old.strip() else []
    combined.extend(s for s in dict.fromkeys(sources) if s not in existing)
    return {**network, "water": water, "attribution": " | ".join(combined)}


def read_json(path, two_lines):
    try:
        if path == "-":
            raw = sys.stdin.buffer.readline() if two_lines else sys.stdin.buffer.read()
        else:
            raw = Path(path).read_bytes()
        return json.loads(raw.decode("utf-8-sig"))
    except (ValueError, OSError) as error:
        raise ValueError(f"{path}: {error}") from error


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("network", help="UTF-8 Network JSON file")
    parser.add_argument("water", help="UTF-8 water GeoJSON file")
    parser.add_argument("--attribution", "--source", help="source credit for the water layer")
    args = parser.parse_args(argv)
    try:
        two_lines = args.network == args.water == "-"
        base = read_json(args.network, two_lines)
        layer = read_json(args.water, two_lines)
        result = add_water(base, layer, args.attribution)
        print(json.dumps(result, ensure_ascii=False, allow_nan=False, indent=2))
    except (ValueError, RecursionError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
