"""Split a Network by explicit line ID assignments.

    python3 -B tools/operator_cut.py examples/tiny.json operators.csv by-operator

In this UTF-8 operators.csv, East and West run line 2 jointly.

    line_id,operator
    1,East
    2,East
    2,West
    3,West

Use exact IDs and operator names. Duplicate rows count once. Every line
must be assigned. Operators are numbered in sorted name order, starting
at 1. See manifest.json for the operator behind each numbered JSON file.

Each Network keeps walks with both stops served by its operator. The
manifest lists each undirected walk once in cross_operator_links if a
rider can change operators between the two stops. The two lists in
operators give the operator IDs at each end, in station order. An empty
retained_by means no single Network keeps the walk. Walks to unserved
stations are omitted.
"""

import argparse
import json
import re
import tempfile
from pathlib import Path

if __package__:
    from . import geojson_out as geo
    from . import merge_nets
    from .csv_import import records
    from .shrink_case import has_segment, read_json
else:
    import geojson_out as geo
    import merge_nets
    from csv_import import records
    from shrink_case import has_segment, read_json


def validate_network(network):
    """Check references before pruning, including walks that will disappear."""
    if not isinstance(network, dict):
        raise ValueError("expected a Network object")
    geo.titles(network)
    if "attribution" in network:
        geo.text(network["attribution"], "attribution")
    merge_nets._water(network, "network")

    stations = {}
    for at, station in geo.rows(network, "stations"):
        geo.titles(station, at + ".")
        geo.coordinate(station.get("lon"), at + ".lon", 180)
        geo.coordinate(station.get("lat"), at + ".lat", 90)
        stations[station["id"]] = station

    for at, line in geo.rows(network, "lines"):
        geo.text(line.get("name"), at + ".name")
        if "short" in line:
            geo.text(line["short"], at + ".short")
        if not re.fullmatch(r"#[0-9a-fA-F]{6}", geo.text(line.get("color"), at + ".color")):
            raise ValueError(f"{at}.color: expected #RRGGBB")
        if line.get("mode", "metro") not in ("metro", "rail", "tram", "monorail"):
            raise ValueError(f"{at}.mode: unknown transport mode")
        for i, path in enumerate(geo.array(line.get("paths"), at + ".paths")):
            geo.resolve(path, f"{at}.paths[{i}]", stations)
    if not network["lines"]:
        raise ValueError("lines: expected at least one line")
    for i, link in enumerate(geo.array(network.get("links", []), "links")):
        if len(geo.resolve(link, f"links[{i}]", stations)) != 2:
            raise ValueError(f"links[{i}]: expected two station IDs")


def assignments(lines, table):
    owners = {line["id"]: set() for line in lines}
    for where, (key, operator) in records(table, "line_id,operator"):
        if key not in owners:
            raise ValueError(f"{where}: unknown line ID {key!r}")
        if not operator.replace("\ufeff", "").strip():
            raise ValueError(f"{where}: blank operator for line {key!r}")
        owners[key].add(operator)
    missing = [key for key, names in owners.items() if not names]
    if missing:
        raise ValueError("unassigned line IDs: " + ", ".join(map(repr, missing)))
    return owners


def distribute_links(links, serving, parts):
    """Keep original links within each Network and return cross-operator walks."""
    crossings = []
    seen = set()
    for link in links:
        a, b = link
        left, right = serving[a], serving[b]
        shared = left & right
        for i in shared:
            parts[i]["links"].append(link)
        # A shared stop can offer both an internal and a cross-operator walk.
        pair = frozenset(link)
        if a != b and left and right and len(left | right) > 1 and pair not in seen:
            seen.add(pair)
            crossings.append({
                "stations": link,
                "operators": [sorted(left), sorted(right)],
                "retained_by": sorted(shared),
            })
    return crossings


def split_network(network, table):
    """Return the manifest and numbered Networks, preserving source table order."""
    validate_network(network)
    owners = assignments(network["lines"], table)
    names = sorted({name for group in owners.values() for name in group})
    numbers = {name: i for i, name in enumerate(names, 1)}
    parts = {i: dict(network, lines=[], stations=[], links=[]) for i in numbers.values()}
    serving = {station["id"]: set() for station in network["stations"]}
    for line in network["lines"]:
        ids = {numbers[name] for name in owners[line["id"]]}
        for i in ids:
            parts[i]["lines"].append(line)
        for path in line["paths"]:
            for stop in path:
                serving[stop].update(ids)
    for station in network["stations"]:
        for i in serving[station["id"]]:
            parts[i]["stations"].append(station)
    crossings = distribute_links(network.get("links", []), serving, parts)

    operators = []
    for name, i in numbers.items():
        part = parts[i]
        if not has_segment(part["lines"]):
            raise ValueError(f"operator {name!r}: no path connects two distinct stations")
        operators.append({
            "id": i, "operator": name, "file": f"{i:03d}.json",
            "line_ids": [line["id"] for line in part["lines"]],
            "station_count": len(part["stations"]), "link_count": len(part["links"]),
        })
    manifest = {key: network[key] for key in ("name", "names", "attribution") if key in network}
    manifest["operators"] = operators
    manifest["cross_operator_links"] = crossings
    return manifest, parts


def write_cut(output, manifest, parts):
    if output.exists() or output.is_symlink():
        raise ValueError(f"{output.name}: output must be a new directory")
    files = {row["file"]: parts[row["id"]] for row in manifest["operators"]}
    files["manifest.json"] = manifest
    # Publish the directory only after every Network and the manifest serialize.
    with tempfile.TemporaryDirectory(dir=output.parent) as temp:
        staging = Path(temp)
        for name, document in files.items():
            with (staging / name).open("x", encoding="utf-8") as stream:
                json.dump(document, stream, ensure_ascii=False, allow_nan=False, indent=2)
                stream.write("\n")
        staging.rename(output)


def main(argv=None):
    cli = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    cli.add_argument("network", type=Path, help="source Network JSON")
    cli.add_argument("table", type=Path, help="UTF-8 CSV with header line_id,operator")
    cli.add_argument("output", type=Path, help="new directory for the Networks and manifest.json")
    args = cli.parse_args(argv)
    try:
        network = read_json(args.network.read_text(encoding="utf-8-sig"))
        manifest, parts = split_network(network, args.table)
        write_cut(args.output, manifest, parts)
    except (OSError, ValueError, RecursionError) as error:
        cli.error(str(error))


if __name__ == "__main__":
    main()
