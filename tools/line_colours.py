"""Find Network line colours that may be hard to tell apart.

For each #RRGGBB channel, set c = byte / 255. The linear sRGB channel is
c / 12.92 if c <= 0.04045, otherwise ((c + 0.055) / 1.055)^2.4.
In linear RGB, distance = sqrt((R1-R2)^2 + (G1-G2)^2 + (B1-B2)^2).
Relative luminance Y = 0.2126 R + 0.7152 G + 0.0722 B.
Flag a pair if distance or luminance_delta = abs(Y1-Y2) is at or below
its threshold. These are screening heuristics. The grayscale check ignores
hue and does not simulate colour vision deficiencies or actual print output.

Pairs sharing a segment come first, then pairs sharing only stations,
then pairs with no common stops. Only station IDs in paths count, so
walking links do not merge stations. Letters in brackets are suggested
markers. They avoid existing line IDs and badges and leave colours unchanged.
"""

import argparse
import json
import math
import re
import sys
from dataclasses import dataclass
from itertools import combinations, count, product
from string import ascii_uppercase


DEFAULT_DISTANCE = 0.10
DEFAULT_LUMINANCE = 0.05
CONTACT_ORDER = ("shared_segment", "shared_station", "none")


@dataclass
class Line:
    color: str
    rgb: tuple
    luminance: float
    stations: set
    segments: set


def linear(channel):
    c = channel / 255
    return c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4


def index_by_id(network, field):
    records = network.get(field)
    if not isinstance(records, list):
        raise ValueError(f"{field} must be an array")
    index = {}
    for i, record in enumerate(records):
        key = record.get("id") if isinstance(record, dict) else None
        if not isinstance(key, str) or not key.strip():
            raise ValueError(f"{field}[{i}] needs a non-empty string id")
        if key in index:
            raise ValueError(f"duplicate id {key!r} in {field}")
        index[key] = record
    return index


def read_line(line, stations):
    key = line["id"]
    color = line.get("color")
    if not isinstance(color, str) or not re.fullmatch(r"#[0-9a-fA-F]{6}", color):
        raise ValueError(f"line {key!r}: expected color in #RRGGBB format")
    rgb = tuple(linear(channel) for channel in bytes.fromhex(color[1:]))
    r, g, b = rgb
    luminance = 0.2126 * r + 0.7152 * g + 0.0722 * b

    paths = line.get("paths")
    if not isinstance(paths, list) or not paths:
        raise ValueError(f"line {key!r}: expected a non-empty paths array")
    stops, segments = set(), set()
    for i, path in enumerate(paths):
        if not isinstance(path, list) or not path:
            raise ValueError(f"line {key!r}: expected a non-empty array at paths[{i}]")
        for stop in path:
            if not isinstance(stop, str) or stop not in stations:
                raise ValueError(f"line {key!r} paths[{i}]: unknown station {stop!r}")
            stops.add(stop)
        for a, b in zip(path, path[1:]):
            if a != b:
                segments.add(tuple(sorted((a, b))))
    return Line(color, rgb, luminance, stops, segments)


def marker_names(lines):
    reserved = {
        label.strip().upper()
        for line in lines
        for label in (line["id"], line.get("short"))
        if isinstance(label, str)
    }
    for width in count(1):
        for letters in product(ascii_uppercase, repeat=width):
            name = "".join(letters)
            if name not in reserved:
                yield name


def check_network(network, distance=DEFAULT_DISTANCE, luminance=DEFAULT_LUMINANCE):
    """Compare each unordered pair once, without modifying the Network."""
    if not 0 <= distance <= math.sqrt(3):
        raise ValueError("distance threshold must be in [0, sqrt(3)]")
    if not 0 <= luminance <= 1:
        raise ValueError("luminance threshold must be in [0, 1]")
    if not isinstance(network, dict):
        raise ValueError("expected a Network object")
    stations = index_by_id(network, "stations")
    records = index_by_id(network, "lines")
    lines = {key: read_line(line, stations) for key, line in records.items()}
    thresholds = {"distance": distance, "luminance_delta": luminance}
    conflicts = []
    involved = set()
    for first, second in combinations(sorted(lines), 2):
        a, b = lines[first], lines[second]
        metrics = {
            "distance": math.dist(a.rgb, b.rgb),
            "luminance_delta": abs(a.luminance - b.luminance),
        }
        reasons = [name for name, value in metrics.items() if value <= thresholds[name]]
        if not reasons:
            continue

        segments = sorted(a.segments & b.segments)
        stops = a.stations & b.stations
        # List shared stops separately only if no reported segment covers them.
        for segment in segments:
            stops.difference_update(segment)
        contact = "shared_segment" if segments else "shared_station" if stops else "none"
        conflicts.append({
            "lines": [first, second],
            "colors": [a.color, b.color],
            "contact": contact,
            "segments": [list(segment) for segment in segments],
            "stations": sorted(stops),
            **metrics,
            "reasons": reasons,
        })
        involved.update((first, second))

    conflicts.sort(key=lambda pair: CONTACT_ORDER.index(pair["contact"]))
    markers = dict(zip(sorted(involved), marker_names(records.values())))
    return {"thresholds": thresholds, "conflicts": conflicts, "markers": markers}


def print_text(report):
    if not report["conflicts"]:
        print("No line colour conflicts.")
    for pair in report["conflicts"]:
        labels = " / ".join(
            f"{key} {color} [{report['markers'][key]}]"
            for key, color in zip(pair["lines"], pair["colors"])
        )
        places = [f"{a}–{b}" for a, b in pair["segments"]] + pair["stations"]
        print(
            f"{labels}  {pair['contact']} {', '.join(places)}  "
            f"distance={pair['distance']:.6g}  luminance_delta={pair['luminance_delta']:.6g}  "
            f"triggered by {', '.join(pair['reasons'])}"
        )


def main(argv=None):
    parser = argparse.ArgumentParser(
        description=__doc__,
        formatter_class=argparse.RawDescriptionHelpFormatter,
        epilog="Exits with 0 if clear, 1 for conflicts, 2 for invalid input or arguments.",
    )
    parser.add_argument("network", help="Network JSON file or - for standard input")
    parser.add_argument("--json", action="store_true", help="write a stable JSON report")
    parser.add_argument(
        "--distance", "--distance-threshold", type=float, default=DEFAULT_DISTANCE,
        help="Euclidean distance threshold in [0, sqrt(3)] (default: %(default)s)",
    )
    parser.add_argument(
        "--luminance", "--luminance-threshold", type=float, default=DEFAULT_LUMINANCE,
        help="absolute luminance difference in [0, 1] (default: %(default)s)",
    )
    args = parser.parse_args(argv)
    try:
        if args.network == "-":
            network = json.load(sys.stdin)
        else:
            with open(args.network, encoding="utf-8") as source:
                network = json.load(source)
        report = check_network(network, args.distance, args.luminance)
    except (OSError, ValueError) as error:
        parser.error(str(error))

    if args.json:
        print(json.dumps(report, ensure_ascii=False, indent=2, sort_keys=True))
    else:
        print_text(report)
    return 1 if report["conflicts"] else 0


if __name__ == "__main__":
    sys.exit(main())
