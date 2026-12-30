"""Convert a TopoJSON Topology to network JSON on stdout.

  python3 tools/topojson_in.py city.topojson --name City > city.json

Example (the line follows arc 0 backwards, then arc 1 forwards):
{
  "type": "Topology",
  "objects": {
    "stations": {"type": "GeometryCollection", "geometries": [
      {"type":"Point","properties":{"id":"A","name":"West"},"coordinates":[10,48]},
      {"type":"Point","properties":{"id":"B","name":"East"},"coordinates":[12,48]}
    ]},
    "lines": {"type": "GeometryCollection", "geometries": [
      {"type":"LineString","properties":{"line_id":"R","name":"Red","color":"#d7263d"},
       "arcs":[-1,1]}
    ]}
  },
  "arcs": [[[11,48],[10,48]], [[11,48],[12,48]]]
}

Use unique nonblank string IDs in each collection. Put the ID in properties.id
(or properties.line_id for lines) or in the geometry's id. Each LineString
is one line. Only exact vertex matches serve stations. Repeat the first
vertex to close a loop.

Positions are [longitude, latitude] in degrees. With a transform such as
{"scale":[0.01,0.01],"translate":[10,48]}, use integer grid positions for
Points and the start of each arc, then offsets within that arc.
"""

import argparse
import json
import math
import re
import sys
from pathlib import Path


def text(value, at):
    if not isinstance(value, str) or not value.replace("\ufeff", "").strip():
        raise ValueError(f"{at}: expected a nonblank string")
    if re.search(r"[\x00-\x08\x0b\x0c\x0e-\x1f\ud800-\udfff\ufffe\uffff]", value):
        raise ValueError(f"{at}: invalid UTF-8 or XML character")
    return value


def geometries(objects, key, kind):
    collection = objects.get(key)
    at = f"objects.{key}"
    if not isinstance(collection, dict) or collection.get("type") != "GeometryCollection":
        raise ValueError(f"{at}: expected a GeometryCollection")
    items = collection.get("geometries")
    if not isinstance(items, list) or not items:
        raise ValueError(f"{at}.geometries: expected a nonempty array")
    seen = {}
    for i, geom in enumerate(items):
        where = f"{at}.geometries[{i}]"
        if not isinstance(geom, dict) or geom.get("type") != kind:
            raise ValueError(f"{where}: expected a {kind}")
        props = geom.get("properties")
        if not isinstance(props, dict):
            raise ValueError(f"{where}.properties: expected an object")
        field = "line_id" if key == "lines" and "line_id" in props else "id"
        if field in props:
            identifier = text(props[field], f"{where}.properties.{field}")
        else:
            identifier = text(geom.get("id"), where + ".id")
        if identifier in seen:
            raise ValueError(f"{where}: duplicate ID {identifier!r} from {seen[identifier]}")
        seen[identifier] = where
        where = f"{kind} {identifier!r} at {where}"
        name = text(props.get("name"), where + ".properties.name")
        yield where, geom, {"id": identifier, "name": name}


def pair(value, at, quantized=False):
    if (not isinstance(value, list) or len(value) != 2
            or any(type(v) not in (int, float) or not math.isfinite(v) for v in value)):
        raise ValueError(f"{at}: expected two finite numbers")
    if quantized and any(type(v) is not int for v in value):
        raise ValueError(f"{at}: expected two grid integers")
    return value


def position(x, y, transform, at):
    if transform:
        scale, translate = transform
        x = x * scale[0] + translate[0]
        y = y * scale[1] + translate[1]
    if not -180 <= x <= 180 or not -90 <= y <= 90:
        raise ValueError(f"{at}: expected longitude and latitude in degrees")
    return x, y


def decode_arc(raw, transform, at):
    if not isinstance(raw, list) or len(raw) < 2:
        raise ValueError(f"{at}: an arc needs at least two positions")
    points = []
    x = y = 0
    for i, value in enumerate(raw):
        where = f"{at}[{i}]"
        a, b = pair(value, where, quantized=bool(transform))
        if transform:
            x += a
            y += b
        else:
            x, y = a, b
        points.append(position(x, y, transform, where))
    return points


def station_path(refs, arcs, decoded, transform, station_at, at):
    if not isinstance(refs, list) or not refs:
        raise ValueError(f"{at}.arcs: expected a nonempty array of arc indices")
    path = []
    first = previous = None
    for i, ref in enumerate(refs):
        where = f"{at}.arcs[{i}]"
        if type(ref) is not int or not -len(arcs) <= ref < len(arcs):
            raise ValueError(f"{where}: invalid arc index {ref!r}")
        index = -ref - 1 if ref < 0 else ref
        if index not in decoded:
            decoded[index] = decode_arc(arcs[index], transform, f"{where} -> arcs[{index}]")
        # Reverse absolute vertices, keeping the shared arc in its original order.
        points = decoded[index]
        start = points[-1] if ref < 0 else points[0]
        if i == 0:
            first = start
        elif previous != start:
            raise ValueError(f"{where}: disconnected arc {ref} after {refs[i - 1]}")
        for point in (reversed(points) if ref < 0 else points):
            if point == previous:
                continue
            previous = point
            station = station_at.get(point)
            if station is not None:
                path.append(station[0])
    if len(set(path)) < 2:
        raise ValueError(f"{at}: path needs at least two distinct stations")
    if first == previous and path[-1] != path[0]:
        path.append(path[0])
    return path


def from_topojson(data, name):
    name = text(name, "name")
    if not isinstance(data, dict) or data.get("type") != "Topology":
        raise ValueError("expected a TopoJSON Topology")
    objects, arcs = data.get("objects"), data.get("arcs")
    if not isinstance(objects, dict):
        raise ValueError("objects: expected stations and lines collections")
    if not isinstance(arcs, list):
        raise ValueError("arcs: expected an array")
    transform = None
    if "transform" in data:
        raw = data["transform"]
        if not isinstance(raw, dict):
            raise ValueError("transform: expected scale and translate")
        scale = pair(raw.get("scale"), "transform.scale")
        translate = pair(raw.get("translate"), "transform.translate")
        transform = scale, translate

    stations, station_at = [], {}
    for at, geom, station in geometries(objects, "stations", "Point"):
        field = at + ".coordinates"
        x, y = pair(geom.get("coordinates"), field, quantized=bool(transform))
        point = position(x, y, transform, field)
        if point in station_at:
            _, other = station_at[point]
            raise ValueError(f"{field}: same position as {other} (ambiguous station)")
        station_at[point] = station["id"], at
        stations.append({**station, "lon": point[0], "lat": point[1]})

    lines, decoded = [], {}
    for at, geom, line in geometries(objects, "lines", "LineString"):
        color = geom["properties"].get("color")
        if not isinstance(color, str) or not re.fullmatch(r"#[a-fA-F0-9]{6}", color):
            raise ValueError(f"{at}.properties.color: expected #RRGGBB")
        path = station_path(geom.get("arcs"), arcs, decoded, transform, station_at, at)
        lines.append({**line, "color": color, "paths": [path]})
    return {"name": name, "stations": stations, "lines": lines}


def main():
    cli = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    cli.add_argument("file", help="UTF-8 TopoJSON file, or - for stdin")
    cli.add_argument("--name", required=True, help="network name")
    args = cli.parse_args()
    try:
        raw = sys.stdin.buffer.read() if args.file == "-" else Path(args.file).read_bytes()
        network = from_topojson(json.loads(raw.decode("utf-8-sig")), args.name)
    except (OSError, ValueError, OverflowError) as error:
        cli.error(str(error))
    print(json.dumps(network, ensure_ascii=False, allow_nan=False, indent=2))


if __name__ == "__main__":
    main()
