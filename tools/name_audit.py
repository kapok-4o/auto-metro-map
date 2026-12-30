"""Find station name fallbacks and collisions for one Network language.

    python3 tools/name_audit.py network.json zh-CN --csv pending.csv

Language keys and displayed names are compared exactly. Coverage counts
nonblank translations, including those identical to the original. Only
missing and blank translations go into the CSV, once per station ID.
Interchanges include both multi-line stops and walking link endpoints.
"""

import argparse
import csv
import json
import sys
from collections import Counter, defaultdict


FALLBACK = ("missing", "blank")


def _array(value, field):
    if not isinstance(value, list):
        raise ValueError(f"{field} must be an array")
    return value


def _index(network, field):
    rows = {}
    for i, row in enumerate(_array(network.get(field), field)):
        key = row.get("id") if isinstance(row, dict) else None
        if not isinstance(key, str) or not key.strip():
            raise ValueError(f"{field}[{i}] needs a nonblank string ID")
        if key in rows:
            raise ValueError(f"duplicate ID {key!r} in {field}")
        rows[key] = row
    return rows


def _station_ids(values, stations, field):
    for key in _array(values, field):
        if not isinstance(key, str) or key not in stations:
            raise ValueError(f"unknown station {key!r} in {field}")
    return values


def _name(station, language):
    original = station.get("name")
    names = station.get("names", {})
    if not isinstance(original, str) or not isinstance(names, dict):
        raise ValueError(f"station {station['id']!r} needs a string name and optional names object")
    if language not in names:
        return "missing", original
    text = names[language]
    if not isinstance(text, str):
        raise ValueError(f"station {station['id']!r} needs a string for {language!r}")
    # label.rs uses trim only to decide whether to fall back.
    if not text.strip():
        return "blank", original
    return ("same" if text == original else "different"), text


def _coverage(ids, translated):
    count = len(translated.intersection(ids))
    total = len(ids)
    return {"translated": count, "total": total, "ratio": count / total if total else None}


def audit(network, language):
    """Return a deterministic report keyed by station and line IDs."""
    if not isinstance(network, dict):
        raise ValueError("expected a Network object")
    if not isinstance(language, str) or not language.strip():
        raise ValueError("expected a nonblank language code")

    stations = {}
    translated = set()
    by_name = defaultdict(list)
    for key, station in sorted(_index(network, "stations").items()):
        status, display = _name(station, language)
        stations[key] = {"name": station["name"], "status": status, "display": display, "lines": []}
        if status not in FALLBACK:
            translated.add(key)
        by_name[display].append(key)

    lines = {}
    for line_id, line in sorted(_index(network, "lines").items()):
        field = f"line {line_id!r} paths"
        stops = set()
        for path in _array(line.get("paths"), field):
            stops.update(_station_ids(path, stations, field))
        lines[line_id] = _coverage(stops, translated)
        for key in stops:
            stations[key]["lines"].append(line_id)

    walking = set()
    for i, pair in enumerate(_array(network.get("links", []), "links")):
        _station_ids(pair, stations, f"links[{i}]")
        if len(pair) != 2:
            raise ValueError(f"links[{i}] must be a pair of station IDs")
        if pair[0] != pair[1]:
            walking.update(pair)

    return {
        "language": language,
        "coverage": _coverage(stations, translated),
        "lines": lines,
        "stations": stations,
        "missing_interchanges": [
            key for key, row in stations.items()
            if key not in translated and (len(row["lines"]) > 1 or key in walking)
        ],
        "duplicates": {name: ids for name, ids in by_name.items() if len(ids) > 1},
    }


def write_csv(report, stream):
    writer = csv.writer(stream)
    writer.writerow(["id", "name", "lines", "reason"])
    for key, row in report["stations"].items():
        if row["status"] in FALLBACK:
            writer.writerow([key, row["name"], ", ".join(row["lines"]), row["status"]])


def _fraction(coverage):
    ratio = coverage["ratio"]
    percent = "No data" if ratio is None else f"{ratio:.1%}"
    return f"{coverage['translated']}/{coverage['total']} ({percent})"


def print_report(report):
    stations = report["stations"]
    counts = Counter(row["status"] for row in stations.values())
    print(f"Nonblank translations for {report['language']!r} (including same text)")
    print(f"Network  {_fraction(report['coverage'])}")
    for key, coverage in report["lines"].items():
        print(f"Line {key!r}  {_fraction(coverage)}")
    print("  ".join(f"{status} {counts[status]}" for status in (*FALLBACK, "same", "different")))

    def show(ids, indent="  "):
        for key in ids:
            row = stations[key]
            print(f"{indent}{key!r}  {row['name']!r}  lines {row['lines']}  {row['status']}")

    hubs = set(report["missing_interchanges"])
    others = [key for key, row in stations.items() if row["status"] in FALLBACK and key not in hubs]
    if hubs:
        print(f"Missing at interchanges ({len(hubs)})")
        show(report["missing_interchanges"])
    if others:
        print(f"Other fallbacks ({len(others)})")
        show(others)
    if not hubs and not others:
        print("No fallbacks.")

    if report["duplicates"]:
        print("Duplicate display names")
        for name, ids in report["duplicates"].items():
            print(f"  {name!r}")
            show(ids, indent="    ")
    else:
        print("No duplicate display names.")


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("network", help="Network JSON file or - for standard input")
    parser.add_argument("language", help="exact station language key")
    parser.add_argument("--csv", metavar="FILE", help="create a new UTF-8 CSV of missing and blank names")
    parser.add_argument("--json", action="store_true", help="print the full report as JSON")
    args = parser.parse_args(argv)
    try:
        if args.network == "-":
            network = json.load(sys.stdin)
        else:
            with open(args.network, encoding="utf-8-sig") as source:
                network = json.load(source)
        report = audit(network, args.language)
        if args.csv:
            with open(args.csv, "x", encoding="utf-8", newline="") as stream:
                write_csv(report, stream)
        if args.json:
            print(json.dumps(report, ensure_ascii=False, indent=2))
        else:
            print_report(report)
    except (OSError, ValueError, csv.Error) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()
