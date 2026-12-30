"""Export a Network JSON file to two new UTF-8 CSV files for csv_import.py.

    python3 -B tools/csv_out.py city.json stations.csv details.csv
    python3 -B tools/csv_import.py stations.csv details.csv --name "City Metro" > edited.json

Example stations.csv
    id,name,lon,lat
    01,"中央,东口",120.1,30
    02,西门,120,30

Example details.csv
    line,name,color,path,seq,station
    R,红线,#ab1234,1,1,01
    R,红线,#ab1234,1,2,02

Keep IDs as text when editing. Import sorts stations and lines by ID, so
their original array order is lost. Path numbers start at 1 and are padded
per line for text sorting. Stop numbers (seq) restart at 1 on each path.

CSV omits the network name (supply --name on import), translations (names),
attribution, walking transfers (links), water, line badges (short), transport
modes (mode) and extra metadata. Keep the original JSON to retain these fields.
"""

import argparse
import csv
import re
import sys
from contextlib import ExitStack
from pathlib import Path

if __package__:
    from .geojson_out import array, coordinate, rows, text
    from .shrink_case import read_json
else:
    from geojson_out import array, coordinate, rows, text
    from shrink_case import read_json


STATIONS = ("id", "name", "lon", "lat")
DETAILS = ("line", "name", "color", "path", "seq", "station")


def validate(network):
    """Check the fields csv_import.py needs and report which others will be lost."""
    if not isinstance(network, dict):
        raise ValueError("expected a Network object")
    text(network.get("name"), "name")
    omitted = network.keys() - {"name", "stations", "lines"}

    def records(table, fields):
        for where, row in rows(network, table):
            text(row.get("name"), where + ".name")
            for key in ("id", "name"):
                if len(row[key]) > csv.field_size_limit():
                    raise ValueError(f"{where}.{key}: exceeds the CSV reader field size limit")
            omitted.update(f"{table}.{key}" for key in row.keys() - fields)
            yield where, row

    station_ids = set()
    for where, station in records("stations", STATIONS):
        coordinate(station.get("lon"), where + ".lon", 180)
        coordinate(station.get("lat"), where + ".lat", 90)
        station_ids.add(station["id"])

    has_track = False
    for where, line in records("lines", ("id", "name", "color", "paths")):
        color = line.get("color")
        if not isinstance(color, str) or not re.fullmatch(r"#[0-9a-fA-F]{6}", color):
            raise ValueError(f"{where}.color: expected #RRGGBB")
        paths = array(line.get("paths"), where + ".paths")
        if not paths:
            raise ValueError(f"{where}.paths: cannot export a line without paths")
        for i, path in enumerate(paths):
            at = f"{where}.paths[{i}]"
            if not array(path, at):
                raise ValueError(f"{at}: cannot export an empty path")
            for j, stop in enumerate(path):
                if not isinstance(stop, str) or stop not in station_ids:
                    raise ValueError(f"{at}[{j}]: unknown station {stop!r}")
                if stop != path[0]:
                    has_track = True
    if not has_track:
        raise ValueError("lines: expected a path connecting two distinct stations")
    return omitted


def detail_rows(lines):
    for line in lines:
        width = len(str(len(line["paths"])))
        for index, path in enumerate(line["paths"], 1):
            path_id = str(index).zfill(width)
            for seq, stop in enumerate(path, 1):
                yield line["id"], line["name"], line["color"], path_id, seq, stop


def export(network, stations, details):
    if stations == details:
        raise ValueError("choose different files for stations and details")
    omitted = validate(network)
    station_rows = ([station[key] for key in STATIONS] for station in network["stations"])
    # If either table fails, roll back only files created by this invocation.
    with ExitStack() as rollback:
        for path, header, data in (
            (stations, STATIONS, station_rows),
            (details, DETAILS, detail_rows(network["lines"])),
        ):
            with path.open("x", encoding="utf-8", newline="") as output:
                rollback.callback(path.unlink)
                writer = csv.writer(output)
                writer.writerow(header)
                writer.writerows(data)
        rollback.pop_all()
    return omitted


def main(argv=None):
    cli = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    cli.add_argument("network", type=Path, help="input Network JSON")
    cli.add_argument("stations", type=Path, help="new station CSV")
    cli.add_argument("details", type=Path, help="new stop detail CSV")
    args = cli.parse_args(argv)
    try:
        network = read_json(args.network.read_text(encoding="utf-8-sig"))
        omitted = export(network, args.stations, args.details)
    except FileExistsError as error:
        cli.error(f"output already exists: {error.filename}")
    except (OSError, ValueError, RecursionError, csv.Error) as error:
        cli.error(str(error))
    print("Import sorts stations and lines by ID. Supply the network name with --name.", file=sys.stderr)
    if omitted:
        print("CSV omits " + ", ".join(repr(key) for key in sorted(omitted)), file=sys.stderr)


if __name__ == "__main__":
    main()
