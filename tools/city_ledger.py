"""Audit a metro network against an offline, row-oriented source ledger.

The network follows ``docs/network.schema.json``.  The ledger is JSON and may
be either ``{"rows": [...]}``, a list of rows, or a collection of named
sources.  Each row can contain ``source``, ``date``, ``line``, ``direction``,
``endpoints``, ``must_pass``, and ``stops``.  ``stops`` is an inclusive range
such as ``[18, 20]`` or ``{"min": 18, "max": 20}``.

Example::

    python3 tools/city_ledger.py examples/vienna.json data/vienna-ledger.json
    python3 tools/city_ledger.py network.json ledger.json --json --fail-on-issues

The command only reads its two input files.  A source row is consistent when
one contiguous route in one stored path satisfies the ordered stations and
the stop range.  Multiple matching routes, a wrong order, a split route, and
an absent source line remain separate report states.
"""

import argparse
import copy
import json
import sys
from pathlib import Path


_SOURCE_KEYS = ("source", "source_name", "name")
_DATE_KEYS = ("date", "as_of", "checked_on")
_LINE_KEYS = ("line", "line_id", "line_number", "line_no", "number")
_DIRECTION_KEYS = ("direction", "headsign", "bound", "towards")
_ENDPOINT_KEYS = ("endpoints", "ends", "terminals", "terminal_stations")
_MUST_PASS_KEYS = ("must_pass", "must_pass_stations", "required_stations", "via")
_STOP_KEYS = (
    "stops",
    "stop_count",
    "expected_stops",
    "expected_stop_count",
    "expected_stop_count_range",
)


def _first(mapping, keys, default=None):
    for key in keys:
        if key in mapping:
            return mapping[key]
    return default


def _text(value):
    if value is None:
        return None
    if isinstance(value, str):
        return value
    if isinstance(value, (int, float)) and not isinstance(value, bool):
        return str(value)
    return None


def _row_parts(table):
    """Return source rows with collection-level source metadata inherited."""
    if isinstance(table, list):
        return [(copy.deepcopy(row), {}) for row in table]
    if not isinstance(table, dict):
        return []

    inherited = {}
    source = _first(table, _SOURCE_KEYS)
    date = _first(table, _DATE_KEYS)
    if source is not None:
        inherited["source"] = source
    if date is not None:
        inherited["date"] = date

    rows = table.get("rows", table.get("records"))
    if isinstance(rows, list):
        return [(copy.deepcopy(row), inherited) for row in rows]

    sources = table.get("sources")
    if isinstance(sources, list):
        result = []
        for source_record in sources:
            if not isinstance(source_record, dict):
                result.append((copy.deepcopy(source_record), inherited))
                continue
            source_meta = dict(inherited)
            source_name = _first(source_record, _SOURCE_KEYS)
            source_date = _first(source_record, _DATE_KEYS)
            if source_name is not None:
                source_meta["source"] = source_name
            if source_date is not None:
                source_meta["date"] = source_date
            nested = source_record.get(
                "rows", source_record.get("records", source_record.get("lines"))
            )
            if isinstance(nested, list):
                result.extend((copy.deepcopy(row), source_meta) for row in nested)
            elif _first(source_record, _LINE_KEYS) is not None:
                result.append((copy.deepcopy(source_record), source_meta))
        return result

    if _first(table, _LINE_KEYS) is not None:
        return [(copy.deepcopy(table), inherited)]
    return []


def _endpoint_values(value):
    if isinstance(value, dict):
        start = _first(value, ("start", "from", "origin"))
        end = _first(value, ("end", "to", "destination"))
        return [start, end] if start is not None and end is not None else None
    if isinstance(value, (list, tuple)) and len(value) == 2:
        return list(value)
    return None


def _station_values(value):
    if value is None:
        return []
    if isinstance(value, (list, tuple)):
        return list(value)
    return [value]


def _number(value):
    if isinstance(value, bool):
        return None
    if isinstance(value, int):
        return value
    if isinstance(value, float) and value.is_integer():
        return int(value)
    return None


def _stop_range(value):
    if value is None:
        return None
    if isinstance(value, dict):
        lower = _first(value, ("min", "minimum", "lower"))
        upper = _first(value, ("max", "maximum", "upper"))
        lower = _number(lower)
        upper = _number(upper)
        if lower is None or upper is None or lower < 0 or lower > upper:
            return None
        return [lower, upper]
    if isinstance(value, (list, tuple)) and len(value) == 2:
        lower, upper = (_number(part) for part in value)
        if lower is None or upper is None or lower < 0 or lower > upper:
            return None
        return [lower, upper]
    count = _number(value)
    return [count, count] if count is not None and count >= 0 else None


def _station_id(value):
    if isinstance(value, dict):
        value = _first(value, ("id", "station_id", "name"))
    return _text(value)


def _line_id(line, index):
    value = line.get("id") if isinstance(line, dict) else None
    return _text(value) or f"line[{index}]"


def _line_aliases(line, index):
    values = [_line_id(line, index)]
    if isinstance(line, dict):
        for key in ("name", "short"):
            value = _text(line.get(key))
            if value is not None and value not in values:
                values.append(value)
    return values


def _line_records(network):
    records = network.get("lines") if isinstance(network, dict) else None
    if not isinstance(records, list):
        return []
    return [line for line in records if isinstance(line, dict)]


def _station_lookup(network):
    by_id = {}
    by_name = {}
    stations = network.get("stations") if isinstance(network, dict) else None
    if not isinstance(stations, list):
        return by_id, by_name
    for station in stations:
        if not isinstance(station, dict):
            continue
        station_id = _station_id(station.get("id"))
        if station_id is None:
            continue
        by_id[station_id] = station_id
        name = station.get("name")
        if isinstance(name, str):
            by_name.setdefault(name, []).append(station_id)
    return by_id, by_name


def _resolve_station(value, by_id, by_name):
    station_id = _station_id(value)
    if station_id in by_id:
        return station_id, None
    matches = by_name.get(station_id, [])
    if len(matches) == 1:
        return matches[0], None
    if len(matches) > 1:
        return None, "ambiguous_station"
    return None, "unknown_station"


def _normalise_row(raw, inherited, by_id, by_name, index):
    if not isinstance(raw, dict):
        return {
            "row": index,
            "row_index": index,
            "table_row": copy.deepcopy(raw),
            "status": "contradictory",
            "reason": "invalid_row",
        }

    source = _first(raw, _SOURCE_KEYS, inherited.get("source"))
    date = _first(raw, _DATE_KEYS, inherited.get("date"))
    line = _text(_first(raw, _LINE_KEYS))
    direction = _text(_first(raw, _DIRECTION_KEYS))
    raw_endpoints = _first(raw, _ENDPOINT_KEYS)
    if raw_endpoints is None:
        raw_endpoints = {
            "start": _first(raw, ("start", "from", "origin")),
            "end": _first(raw, ("end", "to", "destination")),
        }
    endpoint_values = _endpoint_values(raw_endpoints)
    must_values = _station_values(_first(raw, _MUST_PASS_KEYS, []))
    raw_stop_value = _first(raw, _STOP_KEYS)
    if raw_stop_value is None:
        lower = _first(raw, ("min_stops", "minimum_stops", "expected_min_stops"))
        upper = _first(raw, ("max_stops", "maximum_stops", "expected_max_stops"))
        if lower is not None or upper is not None:
            raw_stop_value = {"min": lower, "max": upper}
    stop_range = _stop_range(raw_stop_value) if raw_stop_value is not None else None

    result = {
        "row": index,
        "row_index": index,
        "table_row": copy.deepcopy(raw),
        "source": source,
        "date": date,
        "line": line,
        "direction": direction,
        "endpoints": copy.deepcopy(endpoint_values),
        "must_pass": copy.deepcopy(must_values),
    }
    if raw_stop_value is not None:
        result["expected_stops"] = copy.deepcopy(raw_stop_value)
        if stop_range is not None:
            result["expected_stop_range"] = stop_range

    if line is None:
        result.update(status="contradictory", reason="missing_line")
        return result
    if endpoint_values is None:
        result.update(status="contradictory", reason="invalid_endpoints")
        return result
    if raw_stop_value is not None and stop_range is None:
        result.update(status="contradictory", reason="invalid_stop_range")
        return result

    resolved = []
    unresolved = []
    for value in list(endpoint_values) + must_values:
        station, problem = _resolve_station(value, by_id, by_name)
        resolved.append(station)
        if problem is not None:
            unresolved.append({"station": value, "reason": problem})
    result["resolved_endpoints"] = resolved[:2]
    result["resolved_must_pass"] = resolved[2:]
    if unresolved:
        result.update(status="contradictory", reason="unknown_station", unknown_stations=unresolved)
        return result

    constraints = [resolved[0]] + resolved[2:] + [resolved[1]]
    compact = []
    for station in constraints:
        if not compact or compact[-1] != station:
            compact.append(station)
    result["constraints"] = compact
    return result


def _path_routes(path, start, end):
    """Generate every contiguous route from start to end in this stored path."""
    if not isinstance(path, list) or not path:
        return []
    values = [_station_id(station) for station in path]
    if any(value is None for value in values):
        return []
    closed = len(values) > 1 and values[0] == values[-1]
    base = values[:-1] if closed else values
    if not base:
        return []

    routes = []
    if closed:
        count = len(base)
        for start_index, value in enumerate(base):
            if value != start:
                continue
            for step in (1, -1):
                for distance in range(count + 1):
                    route = [base[(start_index + step * offset) % count] for offset in range(distance + 1)]
                    if route[-1] == end:
                        routes.append((route, "forward" if step == 1 else "reverse"))
    else:
        for start_index, value in enumerate(base):
            if value != start:
                continue
            for end_index, end_value in enumerate(base):
                if end_value != end:
                    continue
                if end_index >= start_index:
                    routes.append((base[start_index:end_index + 1], "forward"))
                if end_index <= start_index:
                    routes.append((base[end_index:start_index + 1][::-1], "reverse"))

    unique = []
    seen = set()
    for route, direction in routes:
        key = (tuple(route), direction)
        if key not in seen:
            seen.add(key)
            unique.append((route, direction))
    return unique


def _is_subsequence(expected, route):
    position = 0
    for station in route:
        if position < len(expected) and station == expected[position]:
            position += 1
    return position == len(expected)


def _candidate(line, line_index, path_index, route, direction, stop_range):
    stop_count = len(route)
    within = stop_range is None or stop_range[0] <= stop_count <= stop_range[1]
    return {
        "line": _line_id(line, line_index),
        "line_index": line_index,
        "path": path_index,
        "path_index": path_index,
        "direction": direction,
        "stations": route,
        "stop_count": stop_count,
        "within_stop_range": within,
    }


def _finish_row(result, candidates, line_records, line_indices):
    result["candidates"] = candidates
    result["line_indices"] = sorted(set(line_indices))
    result["line_index"] = line_indices[0] if len(line_indices) == 1 else None
    if len(candidates) > 1:
        result["path_indices"] = sorted({candidate["path"] for candidate in candidates})
        result["path"] = None
        result["path_index"] = None
        result.update(status="multiple_candidates", reason="multiple_candidates")
        return result
    if len(candidates) == 1:
        candidate = candidates[0]
        result["path"] = candidate["path"]
        result["path_index"] = candidate["path_index"]
        result["path_indices"] = [candidate["path"]]
        result["actual_stop_count"] = candidate["stop_count"]
        if candidate["within_stop_range"]:
            result.update(status="consistent", reason="matched")
        else:
            result.update(status="contradictory", reason="stop_count")
        return result

    expected = result.get("constraints", [])
    supporting_paths = []
    complete_paths = []
    order_routes = []
    for line_index in line_indices:
        line = line_records[line_index]
        paths = line.get("paths", [])
        if not isinstance(paths, list):
            continue
        for path_index, path in enumerate(paths):
            values = [_station_id(station) for station in path] if isinstance(path, list) else []
            found = {station for station in values if station is not None}
            if any(station in found for station in expected):
                supporting_paths.append(path_index)
            if all(station in found for station in expected):
                complete_paths.append(path_index)
                order_routes.extend(_path_routes(path, expected[0], expected[-1]))
    result["candidate_paths"] = sorted(set(supporting_paths))
    result["path_indices"] = result["candidate_paths"]
    result["path"] = result["candidate_paths"][0] if len(result["candidate_paths"]) == 1 else None
    result["path_index"] = result["path"]
    if len(set(supporting_paths)) > 1 and not complete_paths:
        result.update(status="contradictory", reason="no_single_path")
    elif complete_paths:
        if order_routes:
            result["actual_stop_count"] = min(len(route) for route, _ in order_routes)
        result.update(status="contradictory", reason="station_order")
    else:
        result.update(status="contradictory", reason="no_path")
    return result


def _match_row(result, line_records, line_indices):
    if result.get("status") is not None:
        return result
    candidates = []
    for line_index in line_indices:
        line = line_records[line_index]
        paths = line.get("paths", [])
        if not isinstance(paths, list):
            continue
        constraints = result["constraints"]
        for path_index, path in enumerate(paths):
            routes = _path_routes(path, constraints[0], constraints[-1])
            for route, direction in routes:
                if _is_subsequence(constraints, route):
                    candidates.append(
                        _candidate(
                            line,
                            line_index,
                            path_index,
                            route,
                            direction,
                            result.get("expected_stop_range"),
                        )
                    )
    return _finish_row(result, candidates, line_records, line_indices)


def _new_report():
    return {
        "rows": [],
        "consistent": [],
        "contradictory": [],
        "source_missing": [],
        "multiple_candidates": [],
        "coverage": {},
    }


def audit(network, table):
    """Return a deterministic offline audit report without changing inputs."""
    report = _new_report()
    if not isinstance(network, dict):
        report["input_error"] = "network is not an object"
        return report

    line_records = _line_records(network)
    by_id, by_name = _station_lookup(network)
    rows = _row_parts(table)
    normalised = [
        _normalise_row(raw, inherited, by_id, by_name, index)
        for index, (raw, inherited) in enumerate(rows)
    ]

    covered_indices = set()
    for result in normalised:
        line_ref = result.get("line")
        line_indices = [
            index
            for index, line in enumerate(line_records)
            if line_ref is not None and line_ref in _line_aliases(line, index)
        ]
        if line_indices:
            covered_indices.update(line_indices)
            _match_row(result, line_records, line_indices)
        elif result.get("status") is None:
            result.update(status="contradictory", reason="unknown_line", candidates=[])

    missing_ids = []
    for index, line in enumerate(line_records):
        if index in covered_indices:
            continue
        line_id = _line_id(line, index)
        missing_ids.append(line_id)
        normalised.append({
            "row": None,
            "row_index": None,
            "table_row": None,
            "source": None,
            "date": None,
            "line": line_id,
            "line_index": index,
            "direction": None,
            "status": "source_missing",
            "reason": "line_missing_from_ledger",
            "candidates": [],
            "path": None,
            "path_index": None,
        })

    report["rows"] = normalised
    for result in normalised:
        status = result.get("status", "contradictory")
        if status in report:
            report[status].append(result)
        else:
            report["contradictory"].append(result)
    report["coverage"] = {
        "covered": len(line_records) - len(missing_ids),
        "denominator": len(line_records),
        "lines": len(line_records),
        "missing": missing_ids,
    }
    return report


def _read_json(path):
    return json.loads(Path(path).read_text(encoding="utf-8"))


def _parser():
    parser = argparse.ArgumentParser(
        description="Compare an auto-metro-map network with an offline source ledger.",
        epilog=(
            "Small ledger row example: {\"source\": \"Operator\", "
            "\"date\": \"2026-01-15\", \"line\": \"1\", "
            "\"direction\": \"A-D\", \"endpoints\": [\"A\", \"D\"], "
            "\"must_pass\": [\"B\"], \"stops\": [3, 3]}. "
            "Rows are reported as consistent, contradictory, source_missing, "
            "or multiple_candidates."
        ),
        formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    parser.add_argument("network", help="network JSON in the documented schema")
    parser.add_argument("ledger", help="offline source ledger JSON")
    parser.add_argument("--json", action="store_true", help="write the full JSON report")
    parser.add_argument(
        "--fail-on-issues",
        "--strict",
        action="store_true",
        help="exit 1 for contradictions, multiple candidates, or missing sources",
    )
    return parser


def _print_text(report):
    coverage = report.get("coverage", {})
    print(f"coverage {coverage.get('covered', 0)}/{coverage.get('denominator', 0)} lines")
    for result in report.get("rows", []):
        row = result.get("row")
        line = result.get("line", "?")
        location = f"row {row}" if row is not None else "missing row"
        details = [result.get("reason", "")]
        for candidate in result.get("candidates", []):
            details.append(f"path {candidate['path']} ({candidate['stop_count']} stops)")
        print(f"{location} line {line}: {result.get('status', 'contradictory')} {' '.join(details)}")


def main(argv=None):
    parser = _parser()
    try:
        args = parser.parse_args(argv)
    except SystemExit as error:
        return error.code
    try:
        network = _read_json(args.network)
        table = _read_json(args.ledger)
    except (OSError, json.JSONDecodeError) as error:
        print(f"error reading input: {error}", file=sys.stderr)
        return 2

    report = audit(network, table)
    if args.json:
        print(json.dumps(report, ensure_ascii=False, indent=2, sort_keys=True))
    else:
        _print_text(report)
    if args.fail_on_issues and (
        report["contradictory"]
        or report["multiple_candidates"]
        or report["source_missing"]
        or report.get("input_error")
    ):
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
