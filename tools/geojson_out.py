"""Export a geographic Network as a GeoJSON FeatureCollection on stdout.

  python3 -B tools/geojson_out.py city.json > city.geojson

Points use the original [longitude, latitude] in degrees. LineStrings join
consecutive stops with straight segments. They do not trace physical tracks.
Stations come first, then services in input line and path order. Each line's
zero-based path_index is also written as a string path_id for geojson_in.py.
Point line_ids list the lines serving that station. LineString station_ids
include all calls, including the repeated stop closing a loop. The collection
keeps the network name and attribution. Walking links and water are omitted.
"""

import argparse
import json
import re
import sys
from pathlib import Path


def array(value, field):
    if not isinstance(value, list):
        raise ValueError(f"{field}: expected an array")
    return value


def text(value, field):
    if not isinstance(value, str) or re.search(r"[\x00-\x08\x0b\x0c\x0e-\x1f\ud800-\udfff\ufffe\uffff]", value):
        raise ValueError(f"{field}: expected text valid in UTF-8 and XML")
    return value


def titles(record, prefix=""):
    result = {"name": text(record.get("name"), prefix + "name")}
    if "names" in record:
        names = record["names"]
        if not isinstance(names, dict):
            raise ValueError(f"{prefix}names: expected an object")
        for language, name in names.items():
            text(language, prefix + "names")
            text(name, f"{prefix}names.{language}")
        result["names"] = names
    return result


def rows(network, table):
    seen = set()
    for i, row in enumerate(array(network.get(table), table)):
        field = f"{table}[{i}]"
        if not isinstance(row, dict):
            raise ValueError(f"{field}: expected an object")
        key = text(row.get("id"), field + ".id")
        if not key.replace("\ufeff", "").strip():
            raise ValueError(f"{field}.id: expected a nonblank ID")
        if key in seen:
            raise ValueError(f"{field}.id: duplicate ID {key!r}")
        seen.add(key)
        yield field, row


def coordinate(value, field, limit):
    if type(value) not in (int, float) or not -limit <= value <= limit:
        raise ValueError(f"{field}: expected degrees between {-limit} and {limit}")
    return value


def check_points(points, field):
    for i, pair in enumerate(array(points, field)):
        at = f"{field}[{i}]"
        if not isinstance(pair, list) or len(pair) != 2:
            raise ValueError(f"{at}: expected [longitude, latitude]")
        coordinate(pair[0], at + "[0]", 180)
        coordinate(pair[1], at + "[1]", 90)


def check_water(water):
    for i, body in enumerate(array(water, "water")):
        field = f"water[{i}]"
        if not isinstance(body, dict):
            raise ValueError(f"{field}: expected an object")
        if body.get("kind") == "river":
            check_points(body.get("points"), field + ".points")
        elif body.get("kind") == "area":
            for j, ring in enumerate(array(body.get("rings"), field + ".rings")):
                check_points(ring, f"{field}.rings[{j}]")
        else:
            raise ValueError(f"{field}.kind: expected river or area")


def resolve(ids, field, positions):
    points = []
    for i, sid in enumerate(array(ids, field)):
        if not isinstance(sid, str) or sid not in positions:
            raise ValueError(f"{field}[{i}]: unknown station {sid!r}")
        points.append(positions[sid])
    return points


def feature(kind, coordinates, properties):
    return {"type": "Feature", "properties": properties,
            "geometry": {"type": kind, "coordinates": coordinates}}


def to_geojson(network):
    if not isinstance(network, dict):
        raise ValueError("expected a Network object")
    if "tracks" in network and "labels" in network:
        raise ValueError("tracks and labels: expected a geographic Network, got a finished Map")
    collection = {"type": "FeatureCollection", **titles(network)}
    if "attribution" in network:
        collection["attribution"] = text(network["attribution"], "attribution")
    check_water(network.get("water", []))

    features = []
    positions = {}
    line_ids = {}
    for field, station in rows(network, "stations"):
        sid = station["id"]
        if "at" in station and ("lon" not in station or "lat" not in station):
            raise ValueError(f"{field}.at: Map grid coordinates cannot replace lon and lat")
        positions[sid] = [coordinate(station.get("lon"), field + ".lon", 180),
                          coordinate(station.get("lat"), field + ".lat", 90)]
        line_ids[sid] = []
        properties = {"id": sid, **titles(station, field + "."), "line_ids": line_ids[sid]}
        features.append(feature("Point", positions[sid], properties))

    for i, link in enumerate(array(network.get("links", []), "links")):
        field = f"links[{i}]"
        if len(resolve(link, field, positions)) != 2:
            raise ValueError(f"{field}: expected a pair of station IDs")

    for field, line in rows(network, "lines"):
        color = line.get("color")
        if not isinstance(color, str) or not re.fullmatch(r"#[0-9a-fA-F]{6}", color):
            raise ValueError(f"{field}.color: expected #RRGGBB")
        properties = {"line_id": line["id"], "name": text(line.get("name"), field + ".name"),
                      "color": color, "geometry_source": "straight segments between consecutive stops"}
        if "short" in line:
            properties["short"] = text(line["short"], field + ".short")
        if "mode" in line:
            if line["mode"] not in ("metro", "rail", "tram", "monorail"):
                raise ValueError(f"{field}.mode: expected metro, rail, tram or monorail")
            properties["mode"] = line["mode"]

        served = set()
        for index, path in enumerate(array(line.get("paths"), field + ".paths")):
            at = f"{field}.paths[{index}]"
            points = resolve(path, at, positions)
            if len(set(path)) < 2:
                raise ValueError(f"{at}: a LineString needs at least two distinct stations")
            features.append(feature("LineString", points, {
                **properties, "path_index": index, "path_id": str(index), "station_ids": path,
            }))
            served.update(path)
        for sid in served:
            line_ids[sid].append(line["id"])

    if len(features) == len(positions):
        raise ValueError("lines: expected at least one service path")
    collection["features"] = features
    return collection


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("file", help="UTF-8 Network JSON file, or - for stdin")
    args = parser.parse_args(argv)
    try:
        raw = sys.stdin.buffer.read() if args.file == "-" else Path(args.file).read_bytes()
        collection = to_geojson(json.loads(raw.decode("utf-8-sig")))
        output = json.dumps(collection, ensure_ascii=False, allow_nan=False, indent=2)
    except (OSError, ValueError) as error:
        parser.error(str(error))
    print(output)


if __name__ == "__main__":
    main()
