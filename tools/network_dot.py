"""Export a Network JSON object as a deterministic undirected Graphviz graph."""

import argparse
import json
import sys
from pathlib import Path


class NetworkError(ValueError):
    """The input is not usable for a topology export."""


def _list(value, field):
    if not isinstance(value, list):
        raise NetworkError(f"{field}: expected an array")
    return value


def _object(value, field):
    if not isinstance(value, dict):
        raise NetworkError(f"{field}: expected an object")
    return value


def _text(value, field):
    if not isinstance(value, str):
        raise NetworkError(f"{field}: expected a string")
    return value


def _id(value, field):
    value = _text(value, field)
    if not value.strip():
        raise NetworkError(f"{field}: expected a nonblank ID")
    return value


def _dot_quote(value):
    """Quote a DOT string, including characters special inside quoted strings."""
    escaped = (
        value.replace("\\", "\\\\")
        .replace('"', '\\"')
        .replace("\r", "\\r")
        .replace("\n", "\\n")
        .replace("\t", "\\t")
    )
    return f'"{escaped}"'


def _prepare(network):
    data = _object(network, "network")
    title = _text(data.get("name"), "network.name")

    stations = {}
    for index, raw_station in enumerate(_list(data.get("stations"), "stations")):
        field = f"stations[{index}]"
        station = _object(raw_station, field)
        station_id = _id(station.get("id"), f"{field}.id")
        if station_id in stations:
            raise NetworkError(f"{field}.id: duplicate station ID {station_id!r}")
        stations[station_id] = _text(station.get("name"), f"{field}.name")

    lines = []
    line_ids = set()
    for line_index, raw_line in enumerate(_list(data.get("lines"), "lines")):
        field = f"lines[{line_index}]"
        line = _object(raw_line, field)
        line_id = _id(line.get("id"), f"{field}.id")
        if line_id in line_ids:
            raise NetworkError(f"{field}.id: duplicate line ID {line_id!r}")
        line_ids.add(line_id)
        color = _text(line.get("color"), f"{field}.color")
        label = line.get("short", line_id)
        label = _text(label, f"{field}.short")
        paths = []
        for path_index, raw_path in enumerate(_list(line.get("paths"), f"{field}.paths")):
            path_field = f"{field}.paths[{path_index}]"
            path = []
            for stop_index, raw_station_id in enumerate(_list(raw_path, path_field)):
                stop_field = f"{path_field}[{stop_index}]"
                station_id = _id(raw_station_id, stop_field)
                if station_id not in stations:
                    raise NetworkError(f"{stop_field}: unknown station ID {station_id!r}")
                path.append(station_id)
            paths.append(path)
        lines.append({"id": line_id, "label": label, "color": color, "paths": paths})

    links = []
    for link_index, raw_link in enumerate(_list(data.get("links", []), "links")):
        field = f"links[{link_index}]"
        link = _list(raw_link, field)
        if len(link) != 2:
            raise NetworkError(f"{field}: expected a pair of station IDs")
        endpoints = []
        for endpoint_index, raw_station_id in enumerate(link):
            endpoint_field = f"{field}[{endpoint_index}]"
            station_id = _id(raw_station_id, endpoint_field)
            if station_id not in stations:
                raise NetworkError(f"{endpoint_field}: unknown station ID {station_id!r}")
            endpoints.append(station_id)
        links.append(tuple(endpoints))

    return title, stations, lines, links


def _unordered_pair(first, second):
    return (first, second) if first <= second else (second, first)


def _service_edges(lines):
    """Group one undirected segment's labels and colours by its endpoint IDs."""
    edges = {}
    for line in lines:
        for path in line["paths"]:
            for first, second in zip(path, path[1:]):
                if first == second:
                    continue
                edge = _unordered_pair(first, second)
                record = edges.setdefault(edge, {})
                record[line["id"]] = (line["label"], line["color"])
    return edges


def _walking_edges(links):
    return sorted({_unordered_pair(first, second) for first, second in links})


def to_dot(network):
    """Return a stable undirected DOT representation of a Network object.

    Station nodes are numbered by sorted station ID. Service edges combine all
    lines using an undirected segment. Walking links remain separate dashed
    edges, even when a service edge has the same endpoints.
    """
    title, stations, lines, links = _prepare(network)
    station_ids = sorted(stations)
    node_ids = {station_id: f"s{index}" for index, station_id in enumerate(station_ids)}

    output = [f"graph {_dot_quote(title)} {{"]
    output.extend(
        f"  {node_ids[station_id]} [label={_dot_quote(stations[station_id])}];"
        for station_id in station_ids
    )

    service_edges = _service_edges(lines)
    for first, second in sorted(service_edges):
        services = service_edges[(first, second)]
        rows = sorted(services.values(), key=lambda row: row)
        labels = ", ".join(label for label, _ in rows)
        colors = ":".join(color for _, color in rows)
        output.append(
            f"  {node_ids[first]} -- {node_ids[second]} "
            f"[color={_dot_quote(colors)}, label={_dot_quote(labels)}];"
        )

    for first, second in _walking_edges(links):
        output.append(
            f"  {node_ids[first]} -- {node_ids[second]} "
            '[color="#777777", style=dashed, label="walk"];'
        )

    output.append("}")
    return "\n".join(output) + "\n"


def _load(path):
    try:
        if path == "-":
            source = sys.stdin.read()
        else:
            source = Path(path).read_text(encoding="utf-8-sig")
        return json.loads(source)
    except (OSError, UnicodeError, json.JSONDecodeError) as error:
        raise NetworkError(f"{path}: {error}") from error


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("network", nargs="?", default="-", help="Network JSON file, or - for standard input")
    args = parser.parse_args(argv)
    try:
        sys.stdout.write(to_dot(_load(args.network)))
    except NetworkError as error:
        print(f"network_dot: {error}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
