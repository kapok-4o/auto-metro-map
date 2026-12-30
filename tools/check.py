"""Looks for mistakes in example networks.

    python3 tools/check.py vienna

Prints one line per finding. Counts are compared with ``expected`` in
``tools/fixes/<city>.json``.
"""

import argparse
import json
import math
import sys
from collections import Counter, defaultdict
from pathlib import Path

ROOT = Path(__file__).parent


def metres(a, b):
    k = math.cos(math.radians(a["lat"])) * 111_320
    return math.hypot((a["lon"] - b["lon"]) * k, (a["lat"] - b["lat"]) * 110_574)


def _new_report(city):
    return {"city": city, "errors": [], "warnings": [], "summaries": []}


def _add(report, category, code, message, line=None, path=None, **details):
    item = {"code": code, "message": message}
    if line is not None:
        item["line"] = line
    if path is not None:
        item["path"] = path
    item.update(details)
    report[category].append(item)


def _safe_metres(a, b):
    try:
        distance = metres(a, b)
    except (KeyError, TypeError, ValueError, OverflowError):
        return None
    return distance if math.isfinite(distance) else None


def _station_key(station):
    if not isinstance(station, dict):
        return None
    station_id = station.get("id")
    try:
        hash(station_id)
    except TypeError:
        return None
    return station_id


def _station_label(stations, station_id):
    try:
        station = stations.get(station_id)
    except TypeError:
        station = None
    if isinstance(station, dict) and "name" in station:
        return str(station["name"])
    return str(station_id)


def _valid_station(stations, station_id):
    try:
        return stations.get(station_id)
    except TypeError:
        return None


def _components(adjacency):
    remaining = set(adjacency)
    count = 0
    while remaining:
        count += 1
        todo = [remaining.pop()]
        while todo:
            station = todo.pop()
            for neighbour in adjacency[station]:
                if neighbour in remaining:
                    remaining.remove(neighbour)
                    todo.append(neighbour)
    return count


def _line_summary(report, line_id, adjacency, degrees, edge_count, stations):
    if not adjacency:
        _add(
            report,
            "summaries",
            "no_valid_intervals",
            f"{line_id}: no valid intervals",
            line=line_id,
            stations=0,
        )
        return

    component_count = _components(adjacency)
    station_count = len(adjacency)
    all_degree_two = all(degree == 2 for degree in degrees.values())
    ends = [station for station, degree in degrees.items() if degree == 1]
    cycle_rank = edge_count - station_count + component_count

    if all_degree_two and component_count == 1:
        message = f"{line_id}: {station_count} stations, single ring"
        kind = "single_ring"
    elif all_degree_two and component_count > 1:
        message = f"{line_id}: {station_count} stations, multi-ring"
        kind = "multi_ring"
    elif not ends and cycle_rank > 1:
        message = f"{line_id}: {station_count} stations, multi-ring"
        kind = "multi_ring"
    else:
        names = sorted((_station_label(stations, station) for station in ends), key=str)
        message = f"{line_id}: {station_count} stations, ends {', '.join(names) or 'none'}"
        kind = "endpoints"

    _add(
        report,
        "summaries",
        "line_topology",
        message,
        line=line_id,
        stations=station_count,
        components=component_count,
        kind=kind,
        ends=len(ends),
    )


def check_network(network, expected=None, city=None):
    """Return a deterministic report for an already loaded network."""
    expected = expected or {}
    report = _new_report(city)
    if not isinstance(network, dict):
        _add(report, "errors", "invalid_network", "network is not an object")
        return report

    station_records = network.get("stations", [])
    line_records = network.get("lines", [])
    if not isinstance(station_records, list):
        _add(report, "errors", "invalid_stations", "stations is not an array")
        station_records = []
    if not isinstance(line_records, list):
        _add(report, "errors", "invalid_lines", "lines is not an array")
        line_records = []

    for kind, records in (("lines", line_records), ("stations", station_records)):
        wanted = expected.get(kind)
        if wanted is None:
            _add(report, "errors", "missing_expected_count", f"no expected number of {kind}")
        elif len(records) != wanted:
            _add(
                report,
                "errors",
                "count_mismatch",
                f"{len(records)} {kind}, expected {wanted}",
                kind=kind,
            )

    stations = {}
    valid_station_records = []
    for index, station in enumerate(station_records):
        station_id = _station_key(station)
        if station_id is None:
            _add(
                report,
                "errors",
                "invalid_station",
                f"station {index} has no usable id",
                station=index,
            )
            continue
        if station_id in stations:
            _add(
                report,
                "errors",
                "duplicate_station_id",
                f"duplicate station id {station_id} at stations {stations[station_id][1]} and {index}",
                station=index,
            )
            continue
        stations[station_id] = (station, index)
        valid_station_records.append(station)

    station_lookup = {station_id: station for station_id, (station, _) in stations.items()}

    names = defaultdict(list)
    for station in valid_station_records:
        if isinstance(station.get("name"), str):
            names[station["name"]].append(station)
    for name, points in names.items():
        if len(points) > 1:
            distance = _safe_metres(points[0], points[1])
            suffix = f", {distance:.0f} m apart" if distance is not None else ""
            _add(
                report,
                "errors",
                "duplicate_station_name",
                f"{name} occurs {len(points)} times{suffix}",
            )

    listed = []
    for station in valid_station_records:
        try:
            if math.isfinite(float(station["lat"])) and math.isfinite(float(station["lon"])):
                listed.append(station)
        except (KeyError, TypeError, ValueError, OverflowError):
            _add(
                report,
                "errors",
                "invalid_coordinates",
                f"{station.get('id')}: invalid coordinates",
            )
    listed.sort(key=lambda station: float(station["lat"]))
    for index, first in enumerate(listed):
        for second in listed[index + 1:]:
            try:
                if float(second["lat"]) - float(first["lat"]) > 0.002:
                    break
            except (KeyError, TypeError, ValueError, OverflowError):
                continue
            if first.get("name") != second.get("name"):
                distance = _safe_metres(first, second)
                if distance is not None and distance < 120:
                    _add(
                        report,
                        "warnings",
                        "nearby_stations",
                        f"{first.get('name')} and {second.get('name')} are only {distance:.0f} m apart",
                    )

    line_ids = {}
    for line_index, line in enumerate(line_records):
        if isinstance(line, dict):
            line_id = str(line.get("id", f"line[{line_index}]"))
            if line_id in line_ids:
                _add(
                    report,
                    "errors",
                    "duplicate_line_id",
                    f"duplicate line id {line_id} at lines {line_ids[line_id]} and {line_index}",
                    line=line_id,
                )
            else:
                line_ids[line_id] = line_index
        if not isinstance(line, dict):
            _add(
                report,
                "errors",
                "invalid_line",
                f"line {line_index} is not an object",
                line=f"line[{line_index}]",
            )
            continue
        line_id = str(line.get("id", f"line[{line_index}]"))
        color = line.get("color")
        valid_color = (
            isinstance(color, str)
            and len(color) == 7
            and color.startswith("#")
            and all(char in "0123456789abcdefABCDEF" for char in color[1:])
        )
        if not valid_color:
            _add(
                report,
                "errors",
                "invalid_color",
                f"{line_id}: colour {color}",
                line=line_id,
            )

        paths = line.get("paths")
        if not isinstance(paths, list):
            _add(
                report,
                "errors",
                "invalid_paths",
                f"{line_id}: paths is not an array",
                line=line_id,
            )
            _line_summary(report, line_id, {}, {}, 0, station_lookup)
            continue
        if not paths:
            _add(
                report,
                "errors",
                "empty_paths",
                f"{line_id}: has no paths",
                line=line_id,
            )

        lengths = []
        edges = set()
        adjacency = defaultdict(set)
        degrees = Counter()
        for path_index, path in enumerate(paths):
            if not isinstance(path, list):
                _add(
                    report,
                    "errors",
                    "invalid_path",
                    f"{line_id} path {path_index}: path is not an array",
                    line=line_id,
                    path=path_index,
                )
                continue
            if not path:
                _add(
                    report,
                    "errors",
                    "empty_path",
                    f"{line_id} path {path_index}: empty path",
                    line=line_id,
                    path=path_index,
                )
                continue

            for position, station_id in enumerate(path):
                if _valid_station(station_lookup, station_id) is None:
                    _add(
                        report,
                        "errors",
                        "unknown_station",
                        f"{line_id} path {path_index}: unknown station {station_id}",
                        line=line_id,
                        path=path_index,
                        position=position,
                        station=station_id,
                    )

            try:
                calls = Counter(path)
            except TypeError:
                calls = {}
                _add(
                    report,
                    "errors",
                    "invalid_station_reference",
                    f"{line_id} path {path_index}: station reference is not hashable",
                    line=line_id,
                    path=path_index,
                )
            for station_id, count in calls.items():
                is_closed_once = path[0] == path[-1] == station_id and count == 2
                if count > 1 and not is_closed_once:
                    _add(
                        report,
                        "errors",
                        "repeated_station",
                        f"{line_id} path {path_index}: calls {count} times at {_station_label(station_lookup, station_id)} in one path",
                        line=line_id,
                        path=path_index,
                        station=station_id,
                    )

            for first_id, second_id in zip(path, path[1:]):
                first = _valid_station(station_lookup, first_id)
                second = _valid_station(station_lookup, second_id)
                if first is None or second is None:
                    continue
                distance = _safe_metres(first, second)
                if distance is None:
                    _add(
                        report,
                        "errors",
                        "invalid_interval",
                        f"{line_id} path {path_index}: cannot measure {_station_label(station_lookup, first_id)} to {_station_label(station_lookup, second_id)}",
                        line=line_id,
                        path=path_index,
                    )
                    continue
                lengths.append((distance, first_id, second_id, path_index))
                edge = frozenset((first_id, second_id))
                if edge in edges:
                    continue
                edges.add(edge)
                adjacency[first_id].add(second_id)
                adjacency[second_id].add(first_id)
                if first_id == second_id:
                    degrees[first_id] += 2
                else:
                    degrees[first_id] += 1
                    degrees[second_id] += 1

        if lengths:
            middle = sorted(lengths, key=lambda item: item[0])[len(lengths) // 2][0]
            for distance, first_id, second_id, path_index in lengths:
                if distance > max(6 * middle, 9000) or distance < 200:
                    _add(
                        report,
                        "warnings",
                        "distance",
                        f"{line_id} path {path_index}: {_station_label(station_lookup, first_id)} to {_station_label(station_lookup, second_id)} is {distance:.0f} m",
                        line=line_id,
                        path=path_index,
                        metres=round(distance),
                    )

        _line_summary(report, line_id, adjacency, degrees, len(edges), station_lookup)

    for code in ("en", "zh-Hans"):
        missing = [
            station["name"]
            for station in valid_station_records
            if isinstance(station.get("name"), str)
            and not station["name"].isascii()
            and code not in (
                station.get("names") if isinstance(station.get("names"), dict) else {}
            )
        ]
        if missing:
            _add(
                report,
                "errors",
                "missing_translation",
                f"{len(missing)} names without {code}: {', '.join(missing[:8])}",
                language=code,
            )

    return report


def _read_json(path):
    return json.loads(Path(path).read_text(encoding="utf-8"))


def check_file(path, expected=None, city=None, emit=False):
    """Check a JSON file without fetching or writing anything."""
    report = _new_report(city)
    try:
        network = _read_json(path)
    except (OSError, json.JSONDecodeError) as error:
        _add(report, "errors", "cannot_read_network", f"cannot read {Path(path).name}: {error}")
    else:
        report = check_network(network, expected, city)
    if emit:
        print_text(report)
    return report


def check(city, emit=True):
    network_path = ROOT.parent / "examples" / f"{city}.json"
    fixes_path = ROOT / "fixes" / f"{city}.json"
    expected = {}
    if fixes_path.exists():
        try:
            expected = _read_json(fixes_path).get("expected", {})
        except (OSError, json.JSONDecodeError) as error:
            report = _new_report(city)
            _add(report, "errors", "cannot_read_fixes", f"cannot read {fixes_path.name}: {error}")
            if emit:
                print_text(report)
            return report
    report = check_file(network_path, expected, city, emit=False)
    if emit:
        print_text(report)
    return report


def print_text(report):
    print(report["city"])
    for item in report["errors"]:
        print("  " + item["message"])
    for item in report["warnings"]:
        print("  warning: " + item["message"])
    for item in report["summaries"]:
        print("  summary: " + item["message"])


def _parse_args(argv):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--json", action="store_true", help="write a stable JSON report")
    parser.add_argument(
        "--fail-on-errors",
        "--fail-on-error",
        "--strict",
        dest="fail_on_errors",
        action="store_true",
        help="exit with status 1 when any error is found",
    )
    parser.add_argument("cities", nargs="*", help="example city names")
    return parser.parse_args(argv)


def main(argv=None):
    args = _parse_args(argv)
    cities = args.cities or sorted(path.stem for path in (ROOT.parent / "examples").glob("*.json"))
    reports = [check(city, emit=False) for city in cities if city != "tiny"]
    if args.json:
        value = reports[0] if len(reports) == 1 else reports
        print(json.dumps(value, ensure_ascii=False, indent=2, sort_keys=True))
    else:
        for report in reports:
            print_text(report)
    if args.fail_on_errors and any(report["errors"] for report in reports):
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
