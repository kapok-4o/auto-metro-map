"""Rename station and line IDs simultaneously in a new Network JSON file.

    python3 -B tools/remap_ids.py network.json --stations stops.csv --lines routes.csv --dry-run
    python3 -B tools/remap_ids.py network.json --stations stops.csv --lines routes.csv -o new.json

Supply either or both UTF-8 CSV tables. This example swaps stations 1 and
2 and renames line 1 to Blue.

network.json
    {"name":"Demo","stations":[
      {"id":"1","name":"West","lon":1,"lat":2},
      {"id":"2","name":"East","lon":1.01,"lat":2}],
     "lines":[{"id":"1","name":"Local","color":"#003399","paths":[["1","2","1"]]}]}

stops.csv
    old,new
    1,2
    2,1

routes.csv
    old,new
    1,Blue

IDs are exact strings. Use each source and target once per table. A target
already in use must move in the same table. Unchanged IDs are omitted from
the preview. Each call in paths and each endpoint in links counts as one
station reference, including repeats. Line IDs have no such references.
The output path must be new.
"""

import argparse
import json
from collections import Counter
from pathlib import Path

if __package__:
    from .csv_import import records
    from .geojson_out import array, text
    from .shrink_case import read_json
else:
    from csv_import import records
    from geojson_out import array, text
    from shrink_case import read_json


def blank_id(value):
    # For XML-valid text, JS trim() also removes BOM but leaves U+0085.
    return "\x85" not in value and not value.replace("\ufeff", "").strip()


def index_by_id(network, field):
    index = {}
    for i, row in enumerate(array(network.get(field), field)):
        where = f"{field}[{i}].id"
        key = text(row.get("id") if isinstance(row, dict) else None, where)
        if blank_id(key):
            raise ValueError(f"{where}: blank ID")
        if key in index:
            raise ValueError(f"{where}: duplicate ID {key!r}")
        index[key] = row
    return index


def read_changes(table, kind, ids, errors):
    if table is None:
        return {}
    sources = {}
    targets = {}
    try:
        for where, (old, new) in records(table, "old,new"):
            if old not in ids:
                errors.append(f"{where}: unknown {kind} ID {old!r}")
            if blank_id(new):
                errors.append(f"{where}: blank target for {kind} {old!r}")
                continue
            if old in sources:
                errors.append(f"{where}: duplicate source {old!r}, see {sources[old][0]}")
                continue
            if new in targets:
                errors.append(f"{where}: duplicate target {new!r}, see {targets[new]}")
            sources[old] = (where, new)
            targets.setdefault(new, where)
    except ValueError as error:
        errors.append(str(error))

    # A later row may vacate an occupied ID, including the start of a cycle.
    changes = {}
    for old, (where, new) in sources.items():
        if new in ids and new not in sources:
            errors.append(f"{where}: existing {kind} ID {new!r} is not being moved")
        if old != new:
            changes[old] = new
    return changes


def remap(network, station_table=None, line_table=None):
    """Return a new Network and a preview, using only IDs from the original."""
    if not isinstance(network, dict):
        raise ValueError("expected a Network object")
    stations = index_by_id(network, "stations")
    lines = index_by_id(network, "lines")
    errors = []
    stops = read_changes(station_table, "station", stations, errors)
    routes = read_changes(line_table, "line", lines, errors)
    if errors:
        raise ValueError("\n".join(errors))

    calls = Counter()
    endpoints = Counter()

    def rewrite(groups, field, counts):
        result = []
        for i, group in enumerate(array(groups, field)):
            where = f"{field}[{i}]"
            group = array(group, where)
            if field == "links" and len(group) != 2:
                raise ValueError(f"{where}: expected two station IDs")
            updated = []
            for j, key in enumerate(group):
                if not isinstance(key, str) or key not in stations:
                    raise ValueError(f"{where}[{j}]: unknown station ID {key!r}")
                if key in stops:
                    counts[key] += 1
                updated.append(stops.get(key, key))
            result.append(updated)
        return result

    result = dict(network)
    result["stations"] = [dict(row, id=stops.get(key, key)) for key, row in stations.items()]
    result["lines"] = []
    for i, (key, line) in enumerate(lines.items()):
        paths = rewrite(line.get("paths"), f"lines[{i}].paths", calls)
        result["lines"].append(dict(line, id=routes.get(key, key), paths=paths))
    if "links" in network:
        result["links"] = rewrite(network["links"], "links", endpoints)

    preview = {
        "stations": [
            {"old": old, "new": new, "paths": calls[old], "links": endpoints[old],
             "references": calls[old] + endpoints[old]}
            for old, new in stops.items()
        ],
        "lines": [{"old": old, "new": new, "references": 0} for old, new in routes.items()],
        "changes": {
            "station_ids": len(stops), "line_ids": len(routes),
            "paths": sum(calls.values()), "links": sum(endpoints.values()),
        },
    }
    return result, preview


def main(argv=None):
    cli = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    cli.add_argument("network", type=Path, help="input Network JSON")
    cli.add_argument("--stations", type=Path, help="station ID CSV with header old,new")
    cli.add_argument("--lines", type=Path, help="line ID CSV with header old,new")
    mode = cli.add_mutually_exclusive_group(required=True)
    mode.add_argument("--dry-run", action="store_true", help="print JSON counts without writing")
    mode.add_argument("-o", "--output", type=Path, help="create a new Network JSON file")
    args = cli.parse_args(argv)
    if not (args.stations or args.lines):
        cli.error("provide --stations or --lines or both")
    try:
        network = read_json(args.network.read_text(encoding="utf-8-sig"))
        updated, preview = remap(network, args.stations, args.lines)
        if args.dry_run:
            print(json.dumps(preview, ensure_ascii=False, indent=2))
            return
        data = json.dumps(updated, ensure_ascii=False, allow_nan=False, indent=2)
        encoded = (data + "\n").encode("utf-8")
        with args.output.open("xb") as output:
            output.write(encoded)
    except (OSError, ValueError, RecursionError) as error:
        cli.error(str(error))


if __name__ == "__main__":
    main()
