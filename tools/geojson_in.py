"""Convert a local GeoJSON FeatureCollection to network JSON on stdout.

  python3 tools/geojson_in.py city.geojson --name City --tolerance-m 20 > city.json

Use [longitude, latitude] in degrees. Example features:
  {"type":"Feature", "properties":{"id":"A","name":"West"},
   "geometry":{"type":"Point","coordinates":[12,48]}}
  {"type":"Feature", "properties":{"id":"B","name":"East"},
   "geometry":{"type":"Point","coordinates":[12.01,48]}}
  {"type":"Feature", "properties":{"line_id":"1","name":"Red",
   "color":"#d7263d","path_id":"main"},
   "geometry":{"type":"LineString","coordinates":[[12,48],[12.01,48]]}}

IDs are nonblank strings. Use a different path_id for each path of a line,
keeping its name and color the same. Only Points become stations. Each path
serves all stations within tolerance, in LineString order. Repeat the first
coordinate to close a loop, even if there is no station at that coordinate.

Distances use a local flat map at the middle latitude. The whole collection
must span at most 2 degrees on each axis, stay between 85 S and 85 N and
never cross the antimeridian.
"""

import argparse
import json
import math
import re
import sys
from pathlib import Path


# Allow for rounding in metre coordinates and accumulated lengths at vertices.
EPS_M = 1e-7


def text(value, at):
    if (not isinstance(value, str) or not value.replace("\ufeff", "").strip()
            or re.search(r"[\x00-\x08\x0b\x0c\x0e-\x1f\ud800-\udfff\ufffe\uffff]", value)):
        raise ValueError(f"{at}: expected nonblank text valid in UTF-8 and XML")
    return value


def local_projection(positions):
    west = south = math.inf
    east = north = -math.inf
    for pair, at in positions:
        if (not isinstance(pair, list) or len(pair) != 2
                or any(type(v) not in (int, float) for v in pair)
                or not -180 <= pair[0] <= 180 or not -90 <= pair[1] <= 90):
            raise ValueError(f"{at}: expected [longitude, latitude] in degrees within geographic bounds")
        lon, lat = pair
        west, east = min(west, lon), max(east, lon)
        south, north = min(south, lat), max(north, lat)
        if east - west > 180:
            raise ValueError(f"{at}: collection crosses the antimeridian")
        if abs(lat) > 85 or east - west > 2 or north - south > 2:
            raise ValueError(f"{at}: outside local projection (latitude ±85°, maximum span 2° per axis)")

    # Use the engine's metres per degree, with a common origin for all paths.
    mid = (south + north) / 2
    scale = 111_320 * math.cos(math.radians(mid))

    def project(pair):
        return (pair[0] - west) * scale, (pair[1] - mid) * 110_574

    return project


def read_features(data):
    if not isinstance(data, dict) or data.get("type") != "FeatureCollection":
        raise ValueError("expected a GeoJSON FeatureCollection")
    features = data.get("features")
    if not isinstance(features, list) or not features:
        raise ValueError("features: expected a nonempty array")

    stations, lines, paths = {}, {}, {}
    positions = []
    for i, feature in enumerate(features):
        at = f"features[{i}]"
        if not isinstance(feature, dict) or feature.get("type") != "Feature":
            raise ValueError(f"{at}: expected a Feature")
        props, geom = feature.get("properties"), feature.get("geometry")
        if not isinstance(props, dict):
            raise ValueError(f"{at}.properties: expected an object")
        if not isinstance(geom, dict) or geom.get("type") not in ("Point", "LineString"):
            raise ValueError(f"{at}.geometry: expected a Point or LineString")
        name = text(props.get("name"), at + ".properties.name")
        coords = geom.get("coordinates")
        field = at + ".geometry.coordinates"
        if geom["type"] == "Point":
            sid = text(props.get("id"), at + ".properties.id")
            if sid in stations:
                raise ValueError(f"{at}.properties.id: duplicate station ID from {stations[sid][0]}")
            stations[sid] = (at, name, coords)
            positions.append((coords, field))
            continue

        lid = text(props.get("line_id"), at + ".properties.line_id")
        pid = text(props.get("path_id"), at + ".properties.path_id")
        color = props.get("color")
        if not isinstance(color, str) or not re.fullmatch(r"#[0-9a-fA-F]{6}", color):
            raise ValueError(f"{at}.properties.color: expected #RRGGBB")
        if (lid, pid) in paths:
            raise ValueError(f"{at}.properties.path_id: duplicate path on this line from {paths[lid, pid][0]}")
        if lid in lines and (lines[lid]["name"] != name or lines[lid]["color"] != color):
            raise ValueError(f"{at}.properties: conflicting name or color for the same line_id")
        if not isinstance(coords, list) or len(coords) < 2:
            raise ValueError(f"{field}: a LineString needs at least two positions")
        lines.setdefault(lid, {"id": lid, "name": name, "color": color, "paths": []})
        paths[lid, pid] = (at, coords)
        positions.extend((p, f"{field}[{j}]") for j, p in enumerate(coords))
    return stations, lines, paths, local_projection(positions)


def segments_of(coords, project, at):
    segments = []
    distance = 0.0
    x, y = project(coords[0])
    for pair in coords[1:]:
        end_x, end_y = project(pair)
        dx, dy = end_x - x, end_y - y
        length = math.hypot(dx, dy)
        if length:
            segments.append((x, y, dx / length, dy / length, length, distance))
            distance += length
        x, y = end_x, end_y
    if not segments:
        raise ValueError(f"{at}.geometry.coordinates: zero-length LineString")
    return segments, distance


def nearest_stop(point, segments, loop_length, tolerance, at):
    """Return the unique nearest distance along this path, or None if too far."""
    candidates = []
    for x, y, ux, uy, length, start in segments:
        dx, dy = point[0] - x, point[1] - y
        along = min(length, max(0, dx * ux + dy * uy))
        offset = math.hypot(dx - along * ux, dy - along * uy)
        if offset <= tolerance + EPS_M:
            distance = start + along
            if loop_length and abs(distance - loop_length) <= EPS_M:
                distance = 0.0
            candidates.append((offset, distance))
    if not candidates:
        return None
    best, stop = min(candidates)
    # Adjacent segments can share a vertex. At a crossing the same map
    # position can instead represent two different visits along the path.
    if any(d <= best + EPS_M and abs(s - stop) > EPS_M for d, s in candidates):
        raise ValueError(f"{at}: ambiguous nearest position along path")
    return stop


def from_geojson(data, name, tolerance_m):
    name = text(name, "name")
    if not math.isfinite(tolerance_m) or tolerance_m < 0:
        raise ValueError("--tolerance-m must be finite and nonnegative")
    stations, lines, paths, project = read_features(data)
    points = {sid: project(pair) for sid, (_, _, pair) in stations.items()}
    served = set()
    problems = []
    for (lid, _), (at, coords) in paths.items():
        segments, length = segments_of(coords, project, at)
        closed = coords[0] == coords[-1]
        stops = []
        for sid, point in points.items():
            where = f"{stations[sid][0]} on {at}"
            distance = nearest_stop(point, segments, length if closed else None, tolerance_m, where)
            if distance is not None:
                served.add(sid)
                stops.append((distance, sid))
        stops.sort()
        for (a, first), (b, second) in zip(stops, stops[1:]):
            if b - a <= EPS_M:
                raise ValueError(f"{stations[first][0]} and {stations[second][0]}: "
                                 f"same position along {at}, ambiguous station order")
        if len(stops) < 2:
            problems.append(f"{at}: path needs at least two distinct stations")
            continue
        ids = [sid for _, sid in stops]
        if closed:
            ids.append(ids[0])
        lines[lid]["paths"].append(ids)

    for sid, (at, _, _) in stations.items():
        if sid not in served:
            problems.append(f"{at}: unmatched station")
    if problems:
        raise ValueError("\n".join(problems))
    return {"name": name, "stations": [
        {"id": sid, "name": title, "lon": pair[0], "lat": pair[1]}
        for sid, (_, title, pair) in stations.items()
    ], "lines": list(lines.values())}


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("file", help="UTF-8 GeoJSON file, or - for stdin")
    parser.add_argument("--name", required=True, help="network name")
    parser.add_argument("--tolerance-m", type=float, required=True,
                        help="maximum station distance from a path in metres (inclusive)")
    args = parser.parse_args(argv)
    try:
        raw = sys.stdin.buffer.read() if args.file == "-" else Path(args.file).read_bytes()
        data = json.loads(raw.decode("utf-8-sig"))
        network = from_geojson(data, args.name, args.tolerance_m)
    except (OSError, ValueError) as error:
        parser.error(str(error))
    print(json.dumps(network, ensure_ascii=False, indent=1))


if __name__ == "__main__":
    main()
