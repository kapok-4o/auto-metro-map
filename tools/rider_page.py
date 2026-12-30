"""Write an offline rider's page for an auto-metro-map network."""

import argparse
import json
import math
import sys
from html import escape
from urllib.parse import quote


class NetworkError(ValueError):
    """The input is not a usable network."""


_FORBIDDEN = set(range(0x00, 0x09)) | {0x0B, 0x0C} | set(range(0x0E, 0x20))
_MODES = {"metro", "rail", "tram", "monorail"}


def _text(value, field):
    if not isinstance(value, str) or any(ord(character) in _FORBIDDEN or 0xD800 <= ord(character) <= 0xDFFF
                                       or ord(character) in (0xFFFE, 0xFFFF) for character in value):
        raise NetworkError(f"{field}: expected XML-safe text")
    return value


def _object(value, field):
    if not isinstance(value, dict):
        raise NetworkError(f"{field}: expected an object")
    return value


def _list(value, field):
    if not isinstance(value, list):
        raise NetworkError(f"{field}: expected a list")
    return value


def _names(value, field):
    if value is None:
        raise NetworkError(f"{field}: expected an object")
    if value is not None and not isinstance(value, dict):
        raise NetworkError(f"{field}: expected an object")
    if value is None:
        return {}
    return {_text(key, f"{field}.{key}"): _text(text, f"{field}.{key}") for key, text in value.items()}


def _required_text(record, key, field):
    if key not in record:
        raise NetworkError(f"{field}.{key}: missing value")
    return _text(record[key], f"{field}.{key}")


def _id(value, field):
    result = _text(value, field)
    if not result.strip():
        raise NetworkError(f"{field}: station and line IDs cannot be blank")
    return result


def _coordinate(value, field, limit):
    if isinstance(value, bool) or not isinstance(value, (int, float)) or not math.isfinite(value) or abs(value) > limit:
        raise NetworkError(f"{field}: expected a finite coordinate within range")


def _validate_network(raw):
    data = _object(raw, "network")
    name = _required_text(data, "name", "network")
    attribution = None if "attribution" not in data else _text(data["attribution"], "attribution")
    title_names = {} if "names" not in data else _names(data["names"], "names")

    stations = []
    station_ids = set()
    for index, raw_station in enumerate(_list(data.get("stations"), "stations")):
        field = f"stations[{index}]"
        station = _object(raw_station, field)
        station_id = _id(_required_text(station, "id", field), f"{field}.id")
        if station_id in station_ids:
            raise NetworkError(f"{field}.id: duplicate station ID {station_id!r}")
        station_ids.add(station_id)
        _coordinate(station.get("lon"), f"{field}.lon", 180)
        _coordinate(station.get("lat"), f"{field}.lat", 90)
        stations.append({
            "id": station_id,
            "name": _required_text(station, "name", field),
            "names": {} if "names" not in station else _names(station["names"], f"{field}.names"),
        })

    lines = []
    line_ids = set()
    has_track = False
    for line_index, raw_line in enumerate(_list(data.get("lines"), "lines")):
        field = f"lines[{line_index}]"
        line = _object(raw_line, field)
        line_id = _id(_required_text(line, "id", field), f"{field}.id")
        if line_id in line_ids:
            raise NetworkError(f"{field}.id: duplicate line ID {line_id!r}")
        line_ids.add(line_id)
        color = _required_text(line, "color", field)
        if len(color) != 7 or color[0] != "#" or any(character not in "0123456789abcdefABCDEF" for character in color[1:]):
            raise NetworkError(f"{field}.color: expected a # followed by six hexadecimal digits")
        mode = line.get("mode")
        if mode is not None and mode not in _MODES:
            raise NetworkError(f"{field}.mode: unknown mode {mode!r}")
        paths = []
        for path_index, raw_path in enumerate(_list(line.get("paths"), f"{field}.paths")):
            path_field = f"{field}.paths[{path_index}]"
            path = []
            for stop_index, raw_station_id in enumerate(_list(raw_path, path_field)):
                stop_field = f"{path_field}[{stop_index}]"
                station_id = _id(raw_station_id, stop_field)
                if station_id not in station_ids:
                    raise NetworkError(f"{stop_field}: unknown station ID {station_id!r}")
                path.append(station_id)
            if any(station_id != path[0] for station_id in path):
                has_track = True
            paths.append(path)
        lines.append({
            "id": line_id,
            "name": _required_text(line, "name", field),
            "short": None if "short" not in line else _text(line["short"], f"{field}.short"),
            "color": color,
            "mode": mode,
            "paths": paths,
        })

    if not has_track:
        raise NetworkError("network: no path connects two distinct stations")

    links = []
    for index, raw_pair in enumerate(_list(data.get("links", []), "links")):
        field = f"links[{index}]"
        pair = _list(raw_pair, field)
        if len(pair) != 2:
            raise NetworkError(f"{field}: expected two station IDs")
        endpoints = []
        for endpoint_index, raw_station_id in enumerate(pair):
            endpoint_field = f"{field}[{endpoint_index}]"
            station_id = _id(raw_station_id, endpoint_field)
            if station_id not in station_ids:
                raise NetworkError(f"{endpoint_field}: unknown station ID {station_id!r}")
            endpoints.append(station_id)
        links.append(tuple(endpoints))

    return {
        "name": name,
        "names": title_names,
        "attribution": attribution,
        "stations": stations,
        "lines": lines,
        "links": links,
    }


def _token(value):
    return quote(value, safe="-._~")


def _line_anchor(line_id):
    return f"line-{_token(line_id)}"


def _path_anchor(line_id, path_index):
    return f"path-{_token(line_id)}-{path_index}"


def _stop_anchor(line_id, path_index, stop_index):
    return f"stop-{_token(line_id)}-{path_index}-{stop_index}"


def _station_anchor(station_id):
    return f"station-{_token(station_id)}"


def _attribute(name, value):
    return f' {name}="{escape(str(value), quote=True)}"'


def render_page(raw_network):
    """Return a complete self-contained HTML page for a network object."""
    network = _validate_network(raw_network)
    stations_by_id = {station["id"]: station for station in network["stations"]}
    occurrences = {station["id"]: [] for station in network["stations"]}
    for line in network["lines"]:
        for path_index, path in enumerate(line["paths"]):
            for stop_index, station_id in enumerate(path):
                occurrences[station_id].append((line, path_index, stop_index))

    walking = {station_id: [] for station_id in stations_by_id}
    seen_links = set()
    for first, second in network["links"]:
        key = frozenset((first, second))
        if key in seen_links:
            continue
        seen_links.add(key)
        walking[first].append(second)
        if second != first:
            walking[second].append(first)

    page = [
        "<!doctype html>",
        '<html lang="en">',
        "<head>",
        '<meta charset="utf-8">',
        f"<title>{escape(network['name'])} - rider's guide</title>",
        "<style>",
        "body{font:16px system-ui,sans-serif;line-height:1.45;max-width:62rem;margin:2rem auto;padding:0 1rem;color:#192230}"
        "a{color:#0645ad}h1,h2,h3{line-height:1.2}table{border-collapse:collapse;margin:1rem 0 2rem;width:100%}"
        "th,td{border-bottom:1px solid #ccd3dc;padding:.45rem .6rem;text-align:left}th:first-child{width:5rem}"
        ".line-swatch{display:inline-block;width:.8em;height:.8em;border-radius:50%;margin-right:.35em}"
        ".station-id,.translation,.loop-note{color:#536171;font-size:.9em}.loop-return{font-style:italic;color:#536171}"
        ".station-card{border-top:2px solid #ccd3dc;padding-top:1rem;margin-top:2rem}.compact{margin-top:0}"
        "</style>",
        "</head>",
        "<body>",
        f"<header><h1>{escape(network['name'])}</h1>",
    ]
    if network["attribution"] is not None:
        page.append(f"<p class=attribution>{escape(network['attribution'])}</p>")
    page.extend([
        "</header>",
        '<nav id="line-directory" aria-label="Lines"><h2>Lines</h2><ol>',
    ])
    for line in network["lines"]:
        swatch = f'<span class="line-swatch" style="background:{escape(line["color"], quote=True)}"></span>'
        short = "" if line["short"] is None else f' <span class="line-short">{escape(line["short"])}</span>'
        page.append(
            f'<li>{swatch}<a href="#{_line_anchor(line["id"])}">{escape(line["name"])}{short}</a>'
            f' <span class="line-id">({escape(line["id"])})</span></li>'
        )
    page.extend(["</ol></nav>", "<main>"])

    for line in network["lines"]:
        line_id = line["id"]
        page.append(
            f'<section id="{_line_anchor(line_id)}" data-kind="line" data-line-id="{escape(line_id, quote=True)}">'
            f'<h2><span class="line-swatch" style="background:{escape(line["color"], quote=True)}"></span>'
            f'{escape(line["name"])} <span class="line-id">({escape(line_id)})</span></h2>'
            '<p class="compact"><a href="#line-directory">Back to lines</a></p>'
        )
        for path_index, path in enumerate(line["paths"]):
            path_id = _path_anchor(line_id, path_index)
            loop = len(path) > 1 and path[0] == path[-1]
            page.append(
                f'<section id="{path_id}" data-kind="path" data-line-id="{escape(line_id, quote=True)}" '
                f'data-path-index="{path_index}"><h3>Path {path_index + 1}</h3>'
            )
            if loop:
                page.append('<p class="loop-note">This loop returns to the first station at its final stop.</p>')
            page.extend([
                "<table><thead><tr><th scope=col>Stop</th><th scope=col>Station</th></tr></thead><tbody>",
            ])
            for stop_index, station_id in enumerate(path):
                station = stations_by_id[station_id]
                return_note = ""
                if loop and stop_index == len(path) - 1:
                    return_note = ' <span class="loop-return">return to the first station</span>'
                page.append(
                    f'<tr id="{_stop_anchor(line_id, path_index, stop_index)}">'
                    f'<th scope=row>{stop_index + 1}</th><td><a data-station-id="{escape(station_id, quote=True)}" '
                    f'href="#{_station_anchor(station_id)}">{escape(station["name"])}{return_note}</a></td></tr>'
                )
            page.extend(["</tbody></table>", "</section>"])
        page.append("</section>")

    page.extend(['<section id="station-index" data-kind="station-index"><h2>Stations</h2>'])
    for station in network["stations"]:
        station_id = station["id"]
        page.append(
            f'<section id="{_station_anchor(station_id)}" data-kind="station" '
            f'data-station-id="{escape(station_id, quote=True)}" class="station-card">'
            f'<h3>{escape(station["name"])}</h3>'
            f'<p class="station-id">Station ID: {escape(station_id)}</p>'
        )
        if station["names"]:
            page.append('<ul class="translations">')
            for language, translated in station["names"].items():
                page.append(
                    f'<li class="translation"><span lang="{escape(language, quote=True)}">'
                    f'{escape(translated)}</span></li>'
                )
            page.append("</ul>")
        page.append("<h4>Lines and paths</h4><ul class=occurrences>")
        for line, path_index, stop_index in occurrences[station_id]:
            page.append(
                f'<li><a href="#{_line_anchor(line["id"])}">{escape(line["name"])}</a> '
                f'<a class="same-station" data-transfer="same-station" href="#{_stop_anchor(line["id"], path_index, stop_index)}">'
                f'path {path_index + 1}, stop {stop_index + 1}</a></li>'
            )
        if not occurrences[station_id]:
            page.append("<li>No line path uses this station.</li>")
        page.append("</ul><h4>Walking transfers</h4><ul class=walking-transfers>")
        for neighbor_id in walking[station_id]:
            page.append(
                f'<li>Walk to <a class="walking-transfer" data-transfer="walking" '
                f'data-station-id="{escape(neighbor_id, quote=True)}" href="#{_station_anchor(neighbor_id)}">'
                f'{escape(stations_by_id[neighbor_id]["name"])}</a> '
                f'<span class="station-id">({escape(neighbor_id)})</span></li>'
            )
        if not walking[station_id]:
            page.append("<li>No walking transfer.</li>")
        page.append("</ul></section>")
    page.extend(["</section>", "</main>", "</body>", "</html>", ""])
    return "\n".join(page)


def main(argv=None):
    parser = argparse.ArgumentParser(description="write an offline HTML rider page from a network JSON file")
    parser.add_argument("network", nargs="?", default="-", help="network JSON file, or - for standard input")
    args = parser.parse_args(argv)
    try:
        if args.network == "-":
            source = sys.stdin.read()
        else:
            with open(args.network, "r", encoding="utf-8-sig") as stream:
                source = stream.read()
        raw = json.loads(source.removeprefix("\ufeff"))
        sys.stdout.write(render_page(raw))
    except (OSError, UnicodeError, json.JSONDecodeError, NetworkError) as error:
        print(f"rider_page: {error}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
