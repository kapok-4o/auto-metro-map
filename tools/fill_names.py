"""Fill missing or blank station translations in a new Network JSON file.

    python3 -B tools/fill_names.py network.json names.csv --dry-run
    python3 -B tools/fill_names.py network.json names.csv --output filled.json

Example UTF-8 names.csv
    station_id,source,language,translation
    01,东门,en-GB,East Gate
    01,东门,zh-Hant-TW,東門

Copy source exactly from the station's name. Use a case-sensitive language
key without whitespace and a nonblank translation. Matching translations and
identical repeat rows count as skipped. Any conflict rejects the whole table.
The output path must be new. With no changes the copy is byte-for-byte identical.
"""

import argparse
import json
from pathlib import Path

if __package__:
    from .csv_import import check_text, records
    from .shrink_case import read_json
else:
    from csv_import import check_text, records
    from shrink_case import read_json


HEADER = "station_id,source,language,translation"


def station_index(network):
    if not isinstance(network, dict) or not isinstance(network.get("stations"), list):
        raise ValueError("expected a Network object with a stations array")
    stations = {}
    for i, station in enumerate(network["stations"]):
        where = f"stations[{i}]"
        if not isinstance(station, dict):
            raise ValueError(f"{where}: expected a station object")
        key = station.get("id")
        if not isinstance(key, str) or not isinstance(station.get("name"), str):
            raise ValueError(f"{where}: expected a string id and name")
        check_text(key, "id", where)
        check_text(station["name"], "name", where)
        if key in stations:
            raise ValueError(f"{where}: duplicate station id {key!r}")
        names = station.get("names", {})
        if not isinstance(names, dict):
            raise ValueError(f"{where}: expected a names object")
        for language, text in names.items():
            if not isinstance(text, str):
                raise ValueError(f"{where}: expected a string in names[{language!r}]")
            check_text(language, "language", where)
            check_text(text, "translation", where)
        stations[key] = station
    return stations


def plan(stations, table):
    """Check every source against the original, including rows we would skip."""
    pending = {}
    seen = {}
    skipped = 0
    errors = []
    try:
        for where, (key, source, language, translation) in records(table, HEADER):
            station = stations.get(key)
            if station is None:
                errors.append(f"{where}: unknown station {key!r}")
                continue
            if station["name"] != source:
                errors.append(f"{where}: source mismatch for {key!r}, expected {station['name']!r}, got {source!r}")
                continue
            if not language or any(c.isspace() for c in language):
                errors.append(f"{where}: invalid language {language!r}")
                continue
            if not translation.strip():
                errors.append(f"{where}: blank translation for {key!r} ({language})")
                continue

            pair = (key, language)
            first, proposed = seen.setdefault(pair, (where, translation))
            current = station.get("names", {}).get(language, "")
            if translation != proposed:
                errors.append(f"{where}: conflicting translation for {key!r} ({language}), see {first}")
            elif current.strip() and current != translation:
                errors.append(f"{where}: existing translation for {key!r} ({language}) is {current!r}")
            elif current == translation or pair in pending:
                skipped += 1
            else:
                pending[pair] = translation
    except ValueError as error:
        # Keep earlier row diagnostics if the CSV itself is malformed.
        errors.append(str(error))
    if errors:
        raise ValueError("\n".join(errors))
    return pending, skipped


def main(argv=None):
    cli = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    cli.add_argument("network", type=Path, help="input Network JSON")
    cli.add_argument("table", type=Path, help="UTF-8 CSV with header " + HEADER)
    mode = cli.add_mutually_exclusive_group(required=True)
    mode.add_argument("--dry-run", action="store_true", help="list proposed changes without writing")
    mode.add_argument("-o", "--output", type=Path, help="create a new Network JSON copy")
    args = cli.parse_args(argv)
    try:
        data = args.network.read_bytes()
        network = read_json(data.decode("utf-8-sig"))
        stations = station_index(network)
        pending, skipped = plan(stations, args.table)
        if args.dry_run:
            for (key, language), text in pending.items():
                print(f"{key!r} ({language}) {stations[key]['name']!r} -> {text!r}")
            print(f"would fill {len(pending)}, skipped {skipped}")
            return

        if pending:
            for (key, language), text in pending.items():
                stations[key].setdefault("names", {})[language] = text
            data = (json.dumps(network, ensure_ascii=False, allow_nan=False, indent=2) + "\n").encode("utf-8")
        with args.output.open("xb") as output:
            output.write(data)
        print(f"filled {len(pending)}, skipped {skipped}")
    except (OSError, ValueError, RecursionError) as error:
        cli.error(str(error))


if __name__ == "__main__":
    main()
