"""Convert two UTF-8 CSV tables to a Network JSON document on stdout.

Example: python3 tools/csv_import.py stations.csv details.csv --name "City Metro"

Station, line and path IDs sort as text. Only seq sorts as an integer.
Repeat a station at a later seq to close a loop.
"""

import argparse
import csv
import json
import re
from pathlib import Path


def check_text(value, field, where):
    # Match the characters parseNetwork permits in UTF-8 and XML.
    if re.search(r"[\x00-\x08\x0b\x0c\x0e-\x1f\ud800-\udfff\ufffe\uffff]", value):
        raise ValueError(f"{where}: invalid character in {field}")
    if field in ("id", "line", "path", "station") and not value.replace("\ufeff", "").strip():
        raise ValueError(f"{where}: empty {field}")


def records(table, header):
    fields = header.split(",")
    # Let check_text reject bad bytes on their own record, even if the decoder reads ahead.
    with table.open(encoding="utf-8-sig", errors="surrogateescape", newline="") as source:
        reader = csv.reader(source, strict=True)
        while True:
            # After reading, line_num points to the end of a quoted multiline record.
            start = reader.line_num + 1
            where = f"{table.name}:{start}"
            try:
                row = next(reader, None)
            except csv.Error as error:
                raise ValueError(f"{where}: invalid CSV: {error}") from error
            if start == 1:
                if row != fields:
                    raise ValueError(f"{where}: expected header {header}")
                continue
            if row is None:
                return
            if not row:
                continue
            if len(row) != len(fields):
                raise ValueError(f"{where}: expected {len(fields)} columns, got {len(row)}")
            for field, value in zip(fields, row):
                check_text(value, field, where)
            yield where, row


def parse_number(text, convert, field, where):
    try:
        if "_" in text:  # Python also accepts digit separators such as 1_2.
            raise ValueError
        return convert(text)
    except ValueError:
        raise ValueError(f"{where}: invalid {field} {text!r}") from None


def coordinate(text, field, limit, where):
    value = parse_number(text, float, field, where)
    if not -limit <= value <= limit:
        raise ValueError(f"{where}: {field} must be between {-limit} and {limit}, got {text!r}")
    return value


def read_stations(table):
    stations = {}
    for where, (key, name, lon, lat) in records(table, "id,name,lon,lat"):
        if key in stations:
            raise ValueError(f"{where}: duplicate station id {key!r}")
        stations[key] = {
            "id": key, "name": name,
            "lon": coordinate(lon, "lon", 180, where),
            "lat": coordinate(lat, "lat", 90, where),
        }
    return stations


def read_lines(table, stations):
    groups = {}
    for where, row in records(table, "line,name,color,path,seq,station"):
        line, name, color, path, seq, station = row
        if not re.fullmatch(r"#[0-9a-fA-F]{6}", color):
            raise ValueError(f"{where}: invalid color {color!r}")
        if station not in stations:
            raise ValueError(f"{where}: unknown station {station!r}")
        number = parse_number(seq, int, "integer seq", where)
        first_name, first_color, paths = groups.setdefault(line, (name, color, {}))
        if name != first_name:
            raise ValueError(f"{where}: conflicting name for line {line!r}")
        if color != first_color:
            raise ValueError(f"{where}: conflicting color for line {line!r}")
        stops = paths.setdefault(path, {})
        if number in stops:
            raise ValueError(f"{where}: duplicate seq {number} on line {line!r}, path {path!r}")
        stops[number] = station

    lines = []
    has_track = False
    for line, (name, color, paths) in sorted(groups.items()):
        routes = []
        for key in sorted(paths):
            stops = paths[key]
            route = [stops[number] for number in sorted(stops)]
            routes.append(route)
            if len(set(route)) > 1:
                has_track = True
        lines.append({"id": line, "name": name, "color": color, "paths": routes})
    if not has_track:
        raise ValueError(f"{table.name}: expected a path connecting two distinct stations")
    return lines


def main():
    cli = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    cli.add_argument("stations", type=Path, help="CSV with header id,name,lon,lat")
    cli.add_argument("details", type=Path, help="CSV with header line,name,color,path,seq,station")
    cli.add_argument("--name", required=True, help="network name")
    args = cli.parse_args()
    try:
        check_text(args.name, "name", "--name")
        stations = read_stations(args.stations)
        lines = read_lines(args.details, stations)
    except (OSError, ValueError) as error:
        raise SystemExit(str(error)) from None
    network = {"name": args.name, "stations": [stations[key] for key in sorted(stations)], "lines": lines}
    print(json.dumps(network, ensure_ascii=False, allow_nan=False, indent=2))


if __name__ == "__main__":
    main()
