"""Check layout constraints against a Network before drawing a map."""

import argparse
import json
import sys
from pathlib import Path


HELP = """\
Version 1 rules (JSON):
{
  "version": 1,
  "pins": [{"station": "a", "x": 2, "y": 3}],
  "axes": [{"line": "R", "axis": "horizontal"}],
  "paper": {"min_aspect": 0.75, "max_aspect": 1.5}
}

Only version is required. Use exact station and line IDs from the Network.
Pins use finite grid coordinates (x right, y down). A horizontal line
shares y across all stops and branches, a vertical line shares x.
The only axis values are "horizontal" and "vertical".
Paper bounds are inclusive, positive, finite width/height ratios.

Print deduplicated rules sorted by ID, or report the first error using
zero-based input paths and exit nonzero. This check does not lay out a map.
"""


def _array(value, path):
    if not isinstance(value, list):
        raise ValueError(f"{path}: expected an array")
    return value


def _fields(obj, path, required, optional=()):
    if not isinstance(obj, dict):
        raise ValueError(f"{path}: expected an object")
    for name in obj:
        if name not in required and name not in optional:
            raise ValueError(f"{path}.{name}: unknown field")
    for name in required:
        if name not in obj:
            raise ValueError(f"{path}.{name}: missing field")


def _number(value, path):
    limit = sys.float_info.max
    if type(value) not in (int, float) or not -limit <= value <= limit:
        raise ValueError(f"{path}: expected a finite number")


def _reference(value, index, path):
    if not isinstance(value, str) or value not in index:
        raise ValueError(f"{path}: unknown ID {value!r}")


def _index(network, key):
    records = {}
    for i, record in enumerate(_array(network.get(key), key)):
        path = f"{key}[{i}].id"
        name = record.get("id") if isinstance(record, dict) else None
        if not isinstance(name, str) or not name.replace("\ufeff", "").strip():
            raise ValueError(f"{path}: expected a nonblank ID")
        if name in records:
            raise ValueError(f"{path}: duplicate ID {name!r}")
        records[name] = record
    return records


def _network(network):
    """Read just the IDs and service paths. Network metadata is allowed."""
    if not isinstance(network, dict):
        raise ValueError("network: expected an object")
    stations = _index(network, "stations")
    lines = _index(network, "lines")
    stops = {}
    for i, (line, record) in enumerate(lines.items()):
        path = f"lines[{i}].paths"
        stops[line] = []
        for j, branch in enumerate(_array(record.get("paths"), path)):
            for k, station in enumerate(_array(branch, f"{path}[{j}]")):
                _reference(station, stations, f"{path}[{j}][{k}]")
                stops[line].append(station)
    return stations, stops


def _axes(items, stops):
    axes = {}
    for i, rule in enumerate(_array(items, "axes")):
        path = f"axes[{i}]"
        _fields(rule, path, ("line", "axis"))
        line, axis = rule["line"], rule["axis"]
        _reference(line, stops, f"{path}.line")
        if axis not in ("horizontal", "vertical"):
            raise ValueError(f"{path}.axis: expected horizontal or vertical")
        first, previous = axes.setdefault(line, (i, axis))
        if previous != axis:
            raise ValueError(
                f"axes[{first}].axis ({previous}) conflicts with "
                f"{path}.axis ({axis}) for line {line!r}"
            )
    return {line: axis for line, (_, axis) in axes.items()}


def _groups(stops, axes, direction):
    """Union every stop on each matching line, including separate branches."""
    parent = {}

    def root(station):
        parent.setdefault(station, station)
        while parent[station] != station:
            parent[station] = parent[parent[station]]
            station = parent[station]
        return station

    for line, axis in axes.items():
        if axis == direction and stops[line]:
            anchor = root(stops[line][0])
            for station in stops[line]:
                parent[root(station)] = anchor
    return {station: root(station) for station in parent}


def _pins(items, stations, groups):
    pins = {}
    fixed = {}
    for i, rule in enumerate(_array(items, "pins")):
        path = f"pins[{i}]"
        _fields(rule, path, ("station", "x", "y"))
        station = rule["station"]
        _reference(station, stations, f"{path}.station")
        for coord in ("x", "y"):
            value = rule[coord]
            _number(value, f"{path}.{coord}")
            # A station off the constrained lines forms its own group.
            key = (coord, groups[coord].get(station, station))
            first, previous = fixed.setdefault(key, (i, value))
            if previous != value:
                raise ValueError(
                    f"pins[{first}].{coord} ({items[first]['station']!r} = {previous}) "
                    f"conflicts with {path}.{coord} ({station!r} = {value})"
                )
        pins.setdefault(station, rule)
    return [pins[station] for station in sorted(pins)]


def validate(network, rules):
    """Return normalized version 1 rules or raise ValueError with input paths."""
    _fields(rules, "rules", ("version",), ("pins", "axes", "paper"))
    if type(rules["version"]) is not int or rules["version"] != 1:
        raise ValueError("version: expected integer 1")
    stations, stops = _network(network)
    axes = _axes(rules.get("axes", []), stops)
    groups = {
        "x": _groups(stops, axes, "vertical"),
        "y": _groups(stops, axes, "horizontal"),
    }
    result = {
        "version": 1,
        "pins": _pins(rules.get("pins", []), stations, groups),
        "axes": [{"line": line, "axis": axes[line]} for line in sorted(axes)],
    }
    if "paper" in rules:
        paper = rules["paper"]
        _fields(paper, "paper", ("min_aspect", "max_aspect"))
        for name, value in paper.items():
            _number(value, f"paper.{name}")
            if value <= 0:
                raise ValueError(f"paper.{name}: expected a positive ratio")
        if paper["min_aspect"] > paper["max_aspect"]:
            raise ValueError("paper.min_aspect exceeds paper.max_aspect")
        result["paper"] = paper
    return result


def _unique_fields(pairs):
    obj = {}
    for key, value in pairs:
        if key in obj:
            raise ValueError(f"duplicate JSON field {key!r}")
        obj[key] = value
    return obj


def _read(path):
    try:
        return json.loads(path.read_text(encoding="utf-8-sig"), object_pairs_hook=_unique_fields)
    except OSError as error:
        raise ValueError(f"{path.name}: {error.strerror}") from error
    except (ValueError, RecursionError) as error:
        raise ValueError(f"{path.name}: {error}") from error


def main(argv=None):
    parser = argparse.ArgumentParser(
        description=__doc__, epilog=HELP, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument("network", type=Path, help="Network JSON file")
    parser.add_argument("rules", type=Path, help="separate layout rules JSON file")
    args = parser.parse_args(argv)
    try:
        result = validate(_read(args.network), _read(args.rules))
    except ValueError as error:
        print(f"error: {error}", file=sys.stderr)
        return 1
    print(json.dumps(result, sort_keys=True, allow_nan=False, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
