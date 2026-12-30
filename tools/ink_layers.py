"""Write an auto-metro-map SVG with toggleable Inkscape layers to stdout."""

import argparse
import math
import sys
import xml.etree.ElementTree as ET


SVG_NS = "http://www.w3.org/2000/svg"
INK_NS = "http://www.inkscape.org/namespaces/inkscape"
LABELS = {
    "water": "Water",
    "walks": "Walking transfers",
    "tracks": "Lines",
    "stations": "Stations",
    "labels": "Station names",
    "continuations": "Continuations",
    "termini": "Termini",
    "legend": "Legend",
    "wayfinding": "Wayfinding",
}


def mark_layers(root):
    svg = f"{{{SVG_NS}}}"
    ink = f"{{{INK_NS}}}"
    if root.tag != svg + "svg":
        raise ValueError("expected an SVG document")
    box = [float(n) for n in root.get("viewBox", "").replace(",", " ").split()]
    if len(box) != 4 or not all(map(math.isfinite, box)) or min(box[2:]) <= 0:
        raise ValueError("expected a valid map viewBox")
    if len(root.findall(svg + "rect")) != 1:
        raise ValueError("expected one map background rectangle")

    ids = set()
    for element in root.iter():
        name = element.get("id")
        if name is None:
            continue
        if name in ids:
            raise ValueError(f"duplicate SVG id {name!r}")
        ids.add(name)

    groups = {}
    non_layers = {svg + tag for tag in ("title", "desc", "rect", "defs")}
    for child in root:
        if child.tag in non_layers or child.tag in (ET.Comment, ET.ProcessingInstruction):
            continue
        name = child.get("id")
        if child.tag != svg + "g" or name not in LABELS:
            raise ValueError("unexpected top-level element in auto-metro-map SVG")
        groups[name] = child

    # The renderer emits these groups even when there is nothing to paint.
    if not {"tracks", "stations", "labels"} <= groups.keys():
        raise ValueError("expected top-level tracks, stations and labels groups")

    # Keep paint order, including the interleaved backing and route paths.
    for name, group in groups.items():
        group.set(ink + "groupmode", "layer")
        group.set(ink + "label", LABELS[name])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("svg", nargs="?", default="-", help="input map SVG (default: stdin)")
    args = parser.parse_args()
    ET.register_namespace("", SVG_NS)
    ET.register_namespace("inkscape", INK_NS)
    try:
        builder = ET.TreeBuilder(insert_comments=True, insert_pis=True)
        source = sys.stdin.buffer if args.svg == "-" else args.svg
        tree = ET.parse(source, parser=ET.XMLParser(target=builder))
        mark_layers(tree.getroot())
        tree.write(sys.stdout.buffer, encoding="utf-8")
    except (OSError, ET.ParseError, ValueError, LookupError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()
