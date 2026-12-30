"""Check nominal station name sizes on a printed auto-metro-map SVG.

    python3 tools/print_type.py map.svg --width-mm 297 --height-mm 210 --margin-mm 10 --min-pt 8

Fit the viewBox uniformly inside the margins. Label and line numbers start
at 1 in drawing order, with lines counted separately for each text element.
This measures numeric font-size attributes, not the height of glyphs.
"""

import argparse
import json
import math
import re
import sys
import xml.etree.ElementTree as ET
from decimal import Decimal, InvalidOperation
from fractions import Fraction
from pathlib import Path


POINTS_PER_MM = 72 / Fraction("25.4")


def number(value, field):
    token = str(value).strip()
    try:
        decimal = Decimal(token)
    except InvalidOperation:
        raise ValueError(f"{field} must be a number") from None
    if not decimal.is_finite() or "_" in token:
        raise ValueError(f"{field} must be a finite number")
    if decimal and not 0 < abs(float(decimal)) < math.inf:
        raise ValueError(f"{field} is out of range")
    # Keep decimal inputs exact through the fit and the threshold comparison.
    return Fraction(decimal)


def positive(value, field):
    result = number(value, field)
    if result <= 0:
        raise ValueError(f"{field} must be positive")
    return result


def points_per_unit(view_box, width_mm, height_mm, margin_mm):
    parts = re.split(r"\s*,\s*|\s+", view_box.strip())
    if len(parts) != 4:
        raise ValueError("viewBox needs x, y, width and height")
    _, _, width, height = (number(part, "viewBox") for part in parts)
    if width <= 0 or height <= 0:
        raise ValueError("viewBox width and height must be positive")

    margin = number(margin_mm, "margin-mm")
    if margin < 0:
        raise ValueError("margin-mm must be non-negative")
    printable_width = positive(width_mm, "width-mm") - 2 * margin
    printable_height = positive(height_mm, "height-mm") - 2 * margin
    if printable_width <= 0 or printable_height <= 0:
        raise ValueError("margins leave no printable area")
    return min(printable_width / width, printable_height / height) * POINTS_PER_MM


def font_size(row, parents):
    # The closest size wins, but transforms on every ancestor still apply.
    size = None
    node = row
    while node is not None:
        if re.search(r"(?:^|;)\s*(?:font|font-size|transform|scale)\s*:", node.get("style", ""), re.I):
            raise ValueError("unsupported inline font or transform style on station labels")
        transform = node.get("transform", "").strip()
        if transform and not re.fullmatch(r"(?:(?:rotate|translate)\s*\([^()]*\)[\s,]*)+", transform):
            raise ValueError(f"unsupported transform on station labels: {transform}")
        if size is None and "font-size" in node.attrib:
            size = positive(node.get("font-size"), "font-size")
        node = parents.get(node)
    if size is None:
        raise ValueError("station name has no inherited font-size")
    return size


def check(svg, width_mm, height_mm, margin_mm, min_pt):
    root = ET.fromstring(svg)
    if root.tag not in ("svg", "{http://www.w3.org/2000/svg}svg"):
        raise ValueError("expected an SVG document")
    scale = points_per_unit(root.get("viewBox", ""), width_mm, height_mm, margin_mm)
    minimum = positive(min_pt, "min-pt")
    labels = root.find(".//{*}g[@id='labels']")
    if labels is None:
        raise ValueError("missing labels group")

    parents = {child: parent for parent in root.iter() for child in parent}
    rows = []
    below = []
    for label, text in enumerate(labels.iterfind(".//{*}text"), 1):
        # svg.rs writes a single row directly, or a tspan for each wrapped row.
        lines = [text, *text.iterfind("{*}tspan")]
        lines = [node for node in lines if node.text and node.text.strip()]
        for line, node in enumerate(lines, 1):
            points = font_size(node, parents) * scale
            row = {"label": label, "line": line, "text": node.text, "pt": float(points)}
            if row["pt"] == 0:
                raise ValueError("printed size is too small to represent in points")
            rows.append(row)
            if points < minimum:
                below.append(row)
    return {"min_pt": float(minimum), "rows": rows, "below_min": below}


def print_table(report):
    print("Label\tLine\tSize (pt)\tText")
    for row in report["rows"]:
        print(f"{row['label']}\t{row['line']}\t{row['pt']:.2f}\t{row['text']}")
    print(f"Below {report['min_pt']:g} pt ({len(report['below_min'])}):")
    for row in report["below_min"]:
        print(f"{row['label']}\t{row['line']}\t{row['pt']}\t{row['text']}")


def main(argv=None):
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter,
        epilog="Exit status 0 if clear, 1 for undersized rows, 2 for invalid input.",
    )
    parser.add_argument("svg", help="project SVG file or - for standard input")
    parser.add_argument("--width-mm", required=True, help="paper width in mm")
    parser.add_argument("--height-mm", required=True, help="paper height in mm")
    parser.add_argument("--margin-mm", default="0", help="margin on each side in mm (default 0)")
    parser.add_argument("--min-pt", required=True, help="minimum nominal type size in points")
    parser.add_argument("--json", action="store_true", help="write a JSON report")
    args = parser.parse_args(argv)
    try:
        svg = sys.stdin.read() if args.svg == "-" else Path(args.svg).read_text(encoding="utf-8")
        report = check(svg, args.width_mm, args.height_mm, args.margin_mm, args.min_pt)
    except (OSError, ValueError, OverflowError, ET.ParseError) as error:
        parser.error(str(error))
    if args.json:
        print(json.dumps(report, ensure_ascii=False, allow_nan=False, indent=2))
    else:
        print_table(report)
    return 1 if report["below_min"] else 0


if __name__ == "__main__":
    sys.exit(main())
