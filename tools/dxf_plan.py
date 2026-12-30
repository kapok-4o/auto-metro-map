"""Export a finished Map as ASCII DXF R12 for tracing in CAD.

    python3 tools/dxf_plan.py drawing.json plan.dxf --units-per-cell 10
    python3 tools/dxf_plan.py - < drawing.json > plan.dxf

Tracks keep their original vertices and origin, with Y pointing up in CAD.
Station markers have a radius of 0.1 cell. Each line layer and its JSON-quoted
line ID are printed to stderr, separated by a tab.
"""

import argparse
import json
import math
from pathlib import Path
import sys
import tempfile


def rows(drawing, key):
    if not isinstance(drawing, dict) or not isinstance(drawing.get(key), list):
        raise ValueError(f"expected a Map with a {key} array")
    for i, row in enumerate(drawing[key]):
        if not isinstance(row, dict):
            raise ValueError(f"{key}[{i}] must be an object")
        yield f"{key}[{i}]", row


def line_indices(indices, count, path):
    if not isinstance(indices, list):
        raise ValueError(f"{path}.lines must be an array")
    for i, index in enumerate(indices):
        if type(index) is not int or not 0 <= index < count:
            raise ValueError(f"{path}.lines[{i}] must be a valid line index")
    return indices


def point(coords, scale, path):
    if not isinstance(coords, list) or len(coords) != 2 or any(type(n) not in (int, float) for n in coords):
        raise ValueError(f"{path} must contain two numeric coordinates")
    x, y = coords[0] * scale, -coords[1] * scale
    if not math.isfinite(x) or not math.isfinite(y):
        raise ValueError(f"{path} must have finite coordinates after scaling")
    return x, y


def render(drawing, scale):
    if not math.isfinite(scale) or scale <= 0:
        raise ValueError("units per cell must be positive and finite")
    radius = scale / 10
    if radius == 0:
        raise ValueError("units per cell too small for a station marker")

    legend = {}
    for number, (path, line) in enumerate(rows(drawing, "lines"), 1):
        if not isinstance(line.get("id"), str):
            raise ValueError(f"{path}.id must be a string")
        legend[f"LINE_{number:03d}"] = line["id"]
    layers = list(legend)
    groups = []

    def record(kind, *fields):
        groups.append(f"  0\r\n{kind}\r\n")
        groups.extend(f"{code:3d}\r\n{value}\r\n" for code, value in fields)

    record("SECTION", (2, "HEADER"), (9, "$ACADVER"), (1, "AC1009"))
    record("ENDSEC")
    record("SECTION", (2, "TABLES"))
    record("TABLE", (2, "LTYPE"), (70, 1))
    record("LTYPE", (2, "CONTINUOUS"), (70, 0), (3, "Solid line"), (72, 65), (73, 0), (40, 0.0))
    record("ENDTAB")
    table = ["0", "STATIONS", *layers]
    record("TABLE", (2, "LAYER"), (70, len(table)))
    for layer in table:
        record("LAYER", (2, layer), (70, 0), (62, 7), (6, "CONTINUOUS"))
    record("ENDTAB")
    record("ENDSEC")
    record("SECTION", (2, "BLOCKS"))
    record("ENDSEC")
    record("SECTION", (2, "ENTITIES"))
    for path, track in rows(drawing, "tracks"):
        indices = line_indices(track.get("lines"), len(layers), path)
        if not isinstance(track.get("points"), list):
            raise ValueError(f"{path}.points must be an array")
        points = [point(p, scale, f"{path}.points[{i}]") for i, p in enumerate(track["points"])]
        for start, end in zip(points, points[1:]):
            if start == end:
                continue
            for index in indices:
                record("LINE", (8, layers[index]), (10, start[0]), (20, start[1]), (30, 0.0),
                       (11, end[0]), (21, end[1]), (31, 0.0))

    for path, station in rows(drawing, "stations"):
        line_indices(station.get("lines", []), len(layers), path)
        x, y = point(station.get("at"), scale, f"{path}.at")
        record("CIRCLE", (8, "STATIONS"), (10, x), (20, y), (30, 0.0), (40, radius))
    record("ENDSEC")
    record("EOF")
    return "".join(groups).encode("ascii"), legend


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("map", nargs="?", default="-", help="Map JSON file, or - for stdin")
    parser.add_argument("output", nargs="?", default="-", help="DXF file (default: stdout)")
    parser.add_argument("--units-per-cell", "--scale", type=float, default=1.0,
                        help="drawing units per grid cell (default: 1)")
    args = parser.parse_args(argv)
    try:
        source = sys.stdin.buffer.read() if args.map == "-" else Path(args.map).read_bytes()
        data, legend = render(json.loads(source), args.units_per_cell)
        if args.output == "-":
            sys.stdout.buffer.write(data)
        else:
            target = Path(args.output)
            if args.map != "-" and target.exists() and target.samefile(args.map):
                raise ValueError("choose a different output file from the input Map")
            # Stage on the same filesystem so a failed write preserves the old drawing.
            with tempfile.TemporaryDirectory(dir=target.parent) as folder:
                draft = Path(folder) / "plan.dxf"
                draft.write_bytes(data)
                draft.replace(target)
        for layer, line_id in legend.items():
            print(layer, json.dumps(line_id, ensure_ascii=False), sep="\t", file=sys.stderr)
    except (OSError, ValueError, OverflowError) as error:
        print(f"dxf_plan: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
