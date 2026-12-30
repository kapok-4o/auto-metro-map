"""Convert GPX 1.1 routes to network JSON on stdout.

  python3 tools/gpx_in.py city.gpx --name City --color '7=#d7263d' > city.json

Each rte needs a number (line ID), a name and at least two distinct named
stops. Routes with the same number become separate paths in file order.
Only direct rtept children are stops. Repeat a stop to revisit it or close
a loop. Station IDs follow sorted (name, longitude, latitude) order.
"""

import argparse
import json
import re
import sys
import xml.etree.ElementTree as ET
from decimal import Decimal
from zlib import crc32


GPX = "{http://www.topografix.com/GPX/1/1}"
PALETTE = (
    "#b32642", "#23845b", "#8e3c94", "#d58414",
    "#006fa6", "#ae542d", "#447c27", "#d53036",
    "#713db8", "#007e82", "#586a86", "#008559",
    "#db580f", "#1264bc", "#c33079", "#736448",
)


def line_colors(options):
    colors = {}
    for option in options:
        number, _, color = option.partition("=")
        if not number.strip() or not re.fullmatch(r"#[0-9a-fA-F]{6}", color):
            raise ValueError(f"--color: expected NUMBER=#RRGGBB, got {option!r}")
        if number in colors:
            raise ValueError(f"--color: duplicate line number {number!r}")
        colors[number] = color
    return colors


def required_text(element, field, at):
    value = element.findtext(GPX + field, "").strip()
    if not value.replace("\ufeff", "").strip():
        raise ValueError(f"{at}/{field}: expected nonblank text")
    return value


def coordinate(point, field, limit, at):
    raw = point.get(field, "").strip()
    if not re.fullmatch(r"[+-]?(?:[0-9]+(?:\.[0-9]*)?|\.[0-9]+)", raw):
        raise ValueError(f"{at}/@{field}: expected a decimal coordinate, got {raw!r}")
    value = Decimal(raw)
    if not -limit <= value <= limit:
        raise ValueError(f"{at}/@{field}: expected a value between {-limit} and {limit}, got {raw!r}")
    return value


def from_gpx(root, name, colors):
    if root.tag != GPX + "gpx" or root.get("version") != "1.1":
        raise ValueError("gpx: expected a GPX 1.1 document with its namespace and version")
    if (not name.replace("\ufeff", "").strip()
            or re.search(r"[\x00-\x08\x0b\x0c\x0e-\x1f\ud800-\udfff\ufffe\uffff]", name)):
        raise ValueError("--name: expected nonblank text valid in UTF-8 and XML")

    lines = {}
    stops = set()
    for i, route in enumerate(root.findall(GPX + "rte"), 1):
        at = f"gpx/rte[{i}]"
        number = required_text(route, "number", at)
        title = required_text(route, "name", at)
        if number not in lines:
            # Key the palette by line ID so other routes and overrides cannot shift it.
            default = PALETTE[crc32(number.encode()) % len(PALETTE)]
            lines[number] = {"id": number, "name": title, "color": colors.get(number, default), "paths": []}
        elif lines[number]["name"] != title:
            raise ValueError(f"{at}/name: conflicting name for line {number!r}")

        path = []
        for j, point in enumerate(route.findall(GPX + "rtept"), 1):
            where = f"{at}/rtept[{j}]"
            # Keep exact decimal values for identity and bounds until JSON output.
            path.append((required_text(point, "name", where),
                         coordinate(point, "lon", 180, where),
                         coordinate(point, "lat", 90, where)))
        if len(set(path)) < 2:
            raise ValueError(f"{at}/rtept: expected at least two distinct stations")
        stops.update(path)
        lines[number]["paths"].append(path)

    if not lines:
        raise ValueError("gpx: no rte routes found (trk and wpt are ignored)")
    for number in colors:
        if number not in lines:
            raise ValueError(f"--color: unknown line number {number!r}")

    ids = {stop: f"s{i}" for i, stop in enumerate(sorted(stops), 1)}
    stations = [{"id": sid, "name": title, "lon": float(lon), "lat": float(lat)}
                for (title, lon, lat), sid in ids.items()]
    for line in lines.values():
        line["paths"] = [[ids[stop] for stop in path] for path in line["paths"]]
    return {"name": name, "stations": stations, "lines": list(lines.values())}


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("file", help="GPX file, or - for stdin")
    parser.add_argument("--name", required=True, help="network name")
    parser.add_argument("--color", action="append", default=[], metavar="NUMBER=#RRGGBB",
                        help="override a line color (repeat for other lines)")
    args = parser.parse_args()
    try:
        colors = line_colors(args.color)
        root = ET.parse(sys.stdin.buffer if args.file == "-" else args.file).getroot()
        network = from_gpx(root, args.name, colors)
    except (ET.ParseError, OSError, ValueError, LookupError) as error:
        parser.error(str(error))
    print(json.dumps(network, ensure_ascii=False, allow_nan=False, indent=2))


if __name__ == "__main__":
    main()
