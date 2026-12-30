"""Select the services running on a given date from a Network and service rules.

    python3 -B tools/era_map.py city.json rules.json 2024-02-29

Rules are a JSON array. Each row gives one period of service for a line ID
and an unordered pair of adjacent station IDs. Dates use YYYY-MM-DD.
Service includes "start" and excludes "end". Either bound can be omitted.
When both are given, "start" must precede "end". Repeat a pair on the same
line for multiple periods. Unlisted segments always run.

Each "-" reads one line of JSON from stdin. Here a-b closes on February 28
and reopens on March 1, so only b-c runs on leap day.

    python3 -B tools/era_map.py - - 2024-02-29 <<'JSON'
{"name":"Demo","stations":[{"id":"a","name":"A","lon":0,"lat":0},{"id":"b","name":"B","lon":1,"lat":0},{"id":"c","name":"C","lon":2,"lat":0}],"lines":[{"id":"R","name":"Red","color":"#cc0000","paths":[["a","b","c"]]}]}
[{"line":"R","stations":["a","b"],"end":"2024-02-28"},{"line":"R","stations":["a","b"],"start":"2024-03-01"}]
JSON

Only the Network goes to stdout. Unmatched rules go to stderr. If no trains
run, the stations and lines arrays are empty and there is no map to draw.
"""

import argparse
import json
import sys
from datetime import date
from pathlib import Path

if __package__:
    from .shrink_case import check_network, read_json
else:
    from shrink_case import check_network, read_json


def _date(value, where):
    try:
        parsed = date.fromisoformat(value)
    except (TypeError, ValueError):
        parsed = None
    if parsed is None or parsed.isoformat() != value:
        raise ValueError(f"{where}: expected a valid YYYY-MM-DD date, got {value!r}")
    return parsed


def _edge(line, a, b):
    return (line, a, b) if a < b else (line, b, a)


def _schedule(rules, day):
    if not isinstance(rules, list):
        raise ValueError("rules: expected an array")
    keys = []
    active = set()
    for i, rule in enumerate(rules):
        field = f"rules[{i}]"
        if not isinstance(rule, dict):
            raise ValueError(f"{field}: expected an object")
        for key in rule:
            if key not in ("line", "stations", "start", "end"):
                raise ValueError(f"{field}.{key}: unknown field")
        line = rule.get("line")
        pair = rule.get("stations")
        if not isinstance(pair, list) or len(pair) != 2:
            raise ValueError(f"{field}.stations: expected a pair of station IDs")
        a, b = pair
        if not all(isinstance(s, str) and s.strip() for s in (line, a, b)) or a == b:
            raise ValueError(f"{field}: expected a line ID and two distinct station IDs")
        start = _date(rule["start"], field + ".start") if "start" in rule else None
        end = _date(rule["end"], field + ".end") if "end" in rule else None
        if start is not None and end is not None and start >= end:
            raise ValueError(f"{field}: start must be before end")
        edge = _edge(line, a, b)
        keys.append(edge)
        if (start is None or start <= day) and (end is None or day < end):
            active.add(edge)
    return keys, set(keys) - active


def _split(path, line, closed, unmatched):
    if not path:
        return []
    parts = [[path[0]]]
    for a, b in zip(path, path[1:]):
        if a == b:
            continue
        edge = _edge(line, a, b)
        unmatched.discard(edge)
        if edge in closed:
            parts.append([])
        parts[-1].append(b)
    if len(parts) > 1 and path[0] == path[-1]:
        # Service continues through the repeated station at the start of a loop.
        first = parts.pop(0)
        parts[-1].extend(first[1:])
    return [part for part in parts if len(part) >= 2]


def snapshot(network, rules, day):
    """Return the Network on YYYY-MM-DD and unmatched rules in input order."""
    check_network(network)
    keys, closed = _schedule(rules, _date(day, "date"))
    unmatched = set(keys)
    lines = []
    served = set()
    for line in network["lines"]:
        paths = []
        for path in line["paths"]:
            paths.extend(_split(path, line["id"], closed, unmatched))
        if paths:
            lines.append(dict(line, paths=paths))
            for path in paths:
                served.update(path)

    stations = [s for s in network["stations"] if s["id"] in served]
    result = dict(network, stations=stations, lines=lines)
    if "links" in network:
        result["links"] = [link for link in network["links"] if all(s in served for s in link)]
    return result, [rule for key, rule in zip(keys, rules) if key in unmatched]


def _read(path):
    try:
        raw = sys.stdin.readline() if path == Path("-") else path.read_text(encoding="utf-8-sig")
        return read_json(raw)
    except (OSError, ValueError, RecursionError) as error:
        raise ValueError(f"{path}: {error}") from error


def main(argv=None):
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument("network", type=Path, help="Network JSON file")
    parser.add_argument("rules", type=Path, help="service rules JSON file")
    parser.add_argument("date", help="service date (YYYY-MM-DD)")
    args = parser.parse_args(argv)
    try:
        result, unmatched = snapshot(_read(args.network), _read(args.rules), args.date)
        output = json.dumps(result, ensure_ascii=False, allow_nan=False, indent=2)
        for rule in unmatched:
            print("unmatched rule:", json.dumps(rule, ensure_ascii=False), file=sys.stderr)
        print(output)
    except (ValueError, RecursionError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
