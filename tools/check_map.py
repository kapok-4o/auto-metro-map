"""Check references and coordinates in a finished Map before rendering.

    python3 tools/check_map.py drawing.json
    python3 tools/check_map.py --json - < drawing.json

Paths use zero-based indices, with $ for the whole input. The JSON report
contains an errors array in table and row order, independent of key order.
This checks drawing data, without validating presentation or route topology.
"""

import argparse
import json
import math
import sys
from pathlib import Path


def _finite(value):
    if type(value) not in (int, float):
        return False
    try:
        return math.isfinite(value)
    except OverflowError:  # A JSON integer may be too large for the map's f64.
        return False


def _failure(code, message):
    return {"errors": [{"path": "$", "code": code, "message": message}]}


def check_map(drawing):
    """Return all findings without modifying the decoded map."""
    if not isinstance(drawing, dict):
        return _failure("invalid_map", "expected a Map object")
    if "tracks" not in drawing and "labels" not in drawing:
        return _failure("invalid_map", "expected a finished Map with tracks and labels, not a Network")

    errors = []

    def error(path, code, message):
        errors.append({"path": path, "code": code, "message": message})

    def array(path, value):
        if isinstance(value, list):
            return value
        error(path, "invalid_array", "expected an array")
        return []

    def records(key, rows):
        for i, item in enumerate(rows):
            path = f"{key}[{i}]"
            if isinstance(item, dict):
                yield path, item
            else:
                error(path, "invalid_record", "expected an object")

    def register(path, value, kind, seen):
        if not isinstance(value, str):
            error(path, f"invalid_{kind}_id", f"expected a {kind} ID string")
        elif value in seen:
            error(path, f"duplicate_{kind}_id", f"same {kind} ID as {seen[value]}")
        else:
            seen[value] = path

    def index(path, value, kind, size):
        # bool is a subclass of int in Python, but true is never an index.
        if type(value) is not int or not 0 <= value < size:
            error(path, f"invalid_{kind}_index", f"expected an integer in [0, {size})")

    def line_indices(path, values):
        for i, value in enumerate(array(path, values)):
            index(f"{path}[{i}]", value, "line", len(lines))

    def station_id(path, value):
        if not isinstance(value, str) or value not in station_ids:
            error(path, "unknown_station", "expected an ID from stations")

    def point(path, value):
        if not isinstance(value, list) or len(value) != 2:
            error(path, "invalid_point", "expected a pair of coordinates")
            return
        for axis, number in enumerate(value):
            if not _finite(number):
                error(f"{path}[{axis}]", "invalid_coordinate", "expected a finite number")

    def points(path, values):
        before = len(errors)
        for i, value in enumerate(array(path, values)):
            point(f"{path}[{i}]", value)
        return len(errors) == before

    # Indices address the original arrays, even if an ID is repeated or missing.
    lines = array("lines", drawing.get("lines"))
    line_ids = {}
    for path, line in records("lines", lines):
        register(path + ".id", line.get("id"), "line", line_ids)

    stations = array("stations", drawing.get("stations"))
    station_ids = {}
    for path, station in records("stations", stations):
        register(path + ".id", station.get("id"), "station", station_ids)
        point(path + ".at", station.get("at"))
        line_indices(path + ".lines", station.get("lines"))

    tracks = array("tracks", drawing.get("tracks"))
    if drawing.get("tracks") == []:
        error("tracks", "empty_tracks", "expected at least one track")
    for path, track in records("tracks", tracks):
        if track.get("lines") == []:
            error(path + ".lines", "empty_track", "track carries no lines")
        line_indices(path + ".lines", track.get("lines"))
        # Endpoints can be crossings. Only the polyline itself needs extent.
        coords = track.get("points")
        if points(path + ".points", coords):
            if len(coords) < 2:
                error(path + ".points", "short_track", "expected at least two points")
            elif all(p == coords[0] for p in coords):
                error(path + ".points", "degenerate_track", "all track points coincide")

    labels = array("labels", drawing.get("labels"))
    for path, label in records("labels", labels):
        station_id(path + ".station", label.get("station"))
        point(path + ".at", label.get("at"))
        if "angle" in label and not _finite(label["angle"]):
            error(path + ".angle", "invalid_angle", "expected a finite angle")

    for key in ("links", "protected_walks"):
        for i, pair in enumerate(array(key, drawing.get(key, []))):
            path = f"{key}[{i}]"
            if not isinstance(pair, list) or len(pair) != 2:
                error(path, "invalid_walk", "expected two station indices")
                continue
            for j, value in enumerate(pair):
                index(f"{path}[{j}]", value, "station", len(stations))

    arrows = array("continuations", drawing.get("continuations", []))
    for path, arrow in records("continuations", arrows):
        # Only the retained station must exist. The cut may have removed toward.
        station_id(path + ".station", arrow.get("station"))
        index(path + ".line", arrow.get("line"), "line", len(lines))
        shaft = arrow.get("shaft")
        if not isinstance(shaft, list) or len(shaft) != 2:
            error(path + ".shaft", "invalid_shaft", "expected a start and tip")
        else:
            points(path + ".shaft", shaft)
        point(path + ".at", arrow.get("at"))

    waters = array("water", drawing.get("water", []))
    for path, water in records("water", waters):
        if water.get("kind") == "river":
            points(path + ".points", water.get("points"))
        elif water.get("kind") == "area":
            for i, ring in enumerate(array(path + ".rings", water.get("rings"))):
                points(f"{path}.rings[{i}]", ring)

    return {"errors": errors}


def check_file(path):
    """Read a UTF-8 Map file, or standard input for '-'."""
    try:
        raw = sys.stdin.read() if path == "-" else Path(path).read_text(encoding="utf-8")
        drawing = json.loads(raw)
    except OSError as exc:
        return _failure("cannot_read_map", exc.strerror or "cannot read map")
    except json.JSONDecodeError as exc:
        return _failure("invalid_json", f"{exc.msg} at line {exc.lineno}, column {exc.colno}")
    except (ValueError, RecursionError):
        return _failure("invalid_json", "expected a UTF-8 JSON document")
    return check_map(drawing)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("map", help="finished Map JSON file, or - for standard input")
    parser.add_argument("--json", action="store_true", help="write a JSON report")
    args = parser.parse_args(argv)
    report = check_file(args.map)
    if args.json:
        print(json.dumps(report, indent=2, sort_keys=True))
    elif report["errors"]:
        for item in report["errors"]:
            print(f"{item['path']} [{item['code']}] {item['message']}")
    else:
        print("OK")
    return 1 if report["errors"] else 0


if __name__ == "__main__":
    sys.exit(main())
