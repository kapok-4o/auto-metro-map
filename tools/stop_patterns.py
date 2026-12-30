"""Convert three UTF-8 CSV files to a Network JSON document on stdout.

    python3 -B tools/stop_patterns.py stations.csv matrix.csv mapping.csv --name Demo

stations.csv
    id,name,lon,lat
    A,West,0,0
    B,Park,1,0
    C,East,2,0

matrix.csv
    station,local,express,return
    A,1,1,1
    B,1,0,1
    C,1,1,1

mapping.csv
    column,line,direction,color
    local,L,forward,#123abc
    express,L,forward,#123abc
    return,L,reverse,#123abc

Use 1 for a stop, 0 for a pass and an empty cell outside the service.
Keep every comma, including a trailing one for an empty last cell.
List each station ID once in stations.csv. Repeat matrix rows for revisits.
Forward paths follow matrix rows, reverse paths run in the opposite order.
Each column needs two distinct stops. Paths on a line follow column order.
The line ID doubles as its name. Stations retain station table order.
Unserved IDs are reported on stderr and omitted from the network.
"""

import argparse
import csv
import json
import re
import sys
from pathlib import Path
from typing import NamedTuple

if __package__:
    from .csv_import import check_text, read_stations, records
else:
    from csv_import import check_text, read_stations, records


class Service(NamedTuple):
    line: str
    direction: str
    where: str


def read_mapping(table):
    services = {}
    lines = {}
    for where, (column, line, direction, color) in records(table, "column,line,direction,color"):
        if not column.replace("\ufeff", "").strip() or column == "station":
            raise ValueError(f"{where}: column 1: invalid service column {column!r}")
        if column in services:
            raise ValueError(f"{where}: column 1: duplicate mapping for {column!r}")
        if direction not in ("forward", "reverse"):
            raise ValueError(f"{where}: column 3: invalid direction {direction!r} for {column!r}")
        if not re.fullmatch(r"#[0-9a-fA-F]{6}", color):
            raise ValueError(f"{where}: column 4: invalid color {color!r}")
        if line not in lines:
            lines[line] = {"id": line, "name": line, "color": color, "paths": []}
        elif lines[line]["color"] != color:
            raise ValueError(f"{where}: column 4: conflicting color for line {line!r}")
        services[column] = Service(line, direction, where)
    return services, lines


def read_row(reader, where):
    try:
        return next(reader, None)
    except csv.Error as error:
        raise ValueError(f"{where}: invalid CSV: {error}") from error


def check_header(header, where, services):
    if not header or header[0] != "station":
        raise ValueError(f"{where}: column 1: expected 'station'")
    seen = set()
    for number, column in enumerate(header[1:], 2):
        if column in seen:
            raise ValueError(f"{where}: column {number}: duplicate column {column!r}")
        if column not in services:
            raise ValueError(f"{where}: column {number}: missing mapping for {column!r}")
        seen.add(column)
    for column, service in services.items():
        if column not in seen:
            raise ValueError(f"{where}: missing column {column!r} mapped at {service.where}: column 1")
    if not seen:
        raise ValueError(f"{where}: column 2: expected a service column")


def read_paths(table, stations, services):
    with table.open(encoding="utf-8-sig", errors="surrogateescape", newline="") as source:
        reader = csv.reader(source, strict=True)
        header = read_row(reader, f"{table.name}:1")
        check_header(header, f"{table.name}:1", services)
        paths = {column: [] for column in header[1:]}
        while True:
            where = f"{table.name}:{reader.line_num + 1}"
            row = read_row(reader, where)
            if row is None:
                break
            if not row:
                continue
            if len(row) < len(header):
                raise ValueError(f"{where}: column {len(row) + 1}: missing cell for {header[len(row)]!r}")
            if len(row) > len(header):
                raise ValueError(f"{where}: column {len(header) + 1}: extra cell")
            station = row[0]
            if station not in stations:
                raise ValueError(f"{where}: column 1: unknown station {station!r}")
            for index in range(1, len(row)):
                column, mark = header[index], row[index]
                if mark == "1":
                    paths[column].append(station)
                elif mark not in ("0", ""):
                    raise ValueError(f"{where}: column {index + 1} ({column!r}): unknown mark {mark!r}")
    return paths


def main():
    cli = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    cli.add_argument("stations", type=Path, help="CSV with header id,name,lon,lat")
    cli.add_argument("matrix", type=Path, help="CSV with station followed by one column per service")
    cli.add_argument("mapping", type=Path, help="CSV with header column,line,direction,color")
    cli.add_argument("--name", required=True, help="network name")
    args = cli.parse_args()
    try:
        check_text(args.name, "name", "--name")
        stations = read_stations(args.stations)
        services, lines = read_mapping(args.mapping)
        paths = read_paths(args.matrix, stations, services)
        served = set()
        for number, (column, stops) in enumerate(paths.items(), 2):
            distinct = set(stops)
            if len(distinct) < 2:
                where = f"{args.matrix.name}:1: column {number} ({column!r})"
                raise ValueError(f"{where}: expected at least two distinct stations, got {len(distinct)}")
            service = services[column]
            if service.direction == "reverse":
                stops.reverse()
            lines[service.line]["paths"].append(stops)
            served.update(distinct)
    except (OSError, ValueError) as error:
        raise SystemExit(str(error)) from None

    unserved = [key for key in stations if key not in served]
    if unserved:
        print("Unserved stations:", json.dumps(unserved, ensure_ascii=False), file=sys.stderr)
    network = {
        "name": args.name,
        "stations": [station for key, station in stations.items() if key in served],
        "lines": [lines[key] for key in sorted(lines)],
    }
    print(json.dumps(network, ensure_ascii=False, allow_nan=False, indent=2))


if __name__ == "__main__":
    main()
