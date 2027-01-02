"""Count station glyphs in schematic SVGs, excluding the key and badges.

Use --report-only for older maps. A size is an outer radius, and a shape
includes size, fill and outline. Group the old line-coloured termini together
and classify bars by direction, independently of their length.
"""

import argparse
from pathlib import Path
import re
import xml.etree.ElementTree as ET


def inspect(path):
    root = ET.parse(path).getroot()
    group = root.find(".//*[@id='stations']")
    unit = float(root.attrib["data-unit"])
    radii, shapes, kinds, inks = set(), set(), set(), set()
    count = errors = 0
    for layer in group:
        category = layer.get("class")
        for station in layer.findall(".//*[@data-station]"):
            count += 1
            if len(station) != 1:
                errors += 1
                continue
            mark = station[0]
            width = float(mark.get("stroke-width", "0"))
            if mark.tag.endswith("}circle"):
                outer = float(mark.get("r")) + width / 2
                radii.add(round(outer, 3))
                style = "terminal" if category == "ends" else (mark.get("fill"), mark.get("stroke"))
                shapes.add(("circle", outer, width, style))
                inks.add(style)
                kinds.add(category)
                radius, edge = (0.6, 0.22) if category == "stops" else (1.2, 0.35)
                # data-unit, r and stroke-width are rounded independently to 0.01.
                if (category not in ("stops", "hubs") or abs(outer - radius * unit) > 0.015
                        or abs(width - edge * unit) > 0.01 or not mark.get("stroke")
                        or not mark.get("fill") or mark.get("fill") == mark.get("stroke")):
                    errors += 1
            else:
                errors += 1
                points = re.findall(r"[ML]([-0-9.]+) ([-0-9.]+)", mark.get("d", ""))
                shape = "polygon"
                if len(points) == 2:
                    (x, y), (a, b) = points
                    shape = "horizontal" if y == b else "vertical" if x == a else "diagonal"
                shapes.add((shape, width))
                radii.add(width / 2)
    if not count or len(inks) != 1 or len(shapes) != len(kinds) or len(radii) != len(kinds):
        errors += 1
    return count, len(radii), len(shapes), errors


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("files", type=Path, nargs="+")
    parser.add_argument("--report-only", action="store_true")
    args = parser.parse_args()
    failed = False
    print("file stations radii shapes invalid")
    for path in args.files:
        result = inspect(path)
        print(path.name, *result)
        failed |= bool(result[-1])
    return int(failed and not args.report_only)


if __name__ == "__main__":
    raise SystemExit(main())
