r"""Export a finished auto-metro-map Map as a UTF-8 TikZ fragment.

    python3 tools/tikz_map.py drawing.json > metro.tex
    python3 tools/tikz_map.py - < drawing.json > metro.tex

Load tikz in the paper's preamble and use \input{metro.tex} inside a figure.
One grid cell is 30 TeX points, giving 9pt labels at the default text size.
Use XeLaTeX or LuaLaTeX with fonts covering the map's scripts.

Only tracks, station marks, labels and attribution are drawn. Each straight
segment gets its own lane offsets. Round caps approximate the SVG bends,
so tight corners can have small gaps or overlaps.
"""

import argparse
import json
import math
from pathlib import Path
import re
import sys


CELL_PT = 30
# Classic SVG theme and text.rs, in grid cells and multiples of the label size.
PITCH = 0.16
TEXT_SIZE = 0.3
LEADING = 1.15
SECONDARY = 0.67
ANCHORS = {"start": "base west", "middle": "base", "end": "base east"}
TEX_ESCAPES = str.maketrans({
    **{c: "\\" + c for c in "#$%&_{}"},
    "\\": r"\textbackslash{}", "^": r"\textasciicircum{}", "~": r"\textasciitilde{}",
    "\n": " ", "\r": " ", "\t": " ",
})


def number(value):
    """Keep PGF dimensions decimal, without exponents or negative zero."""
    if not math.isfinite(value):
        raise ValueError("expected a finite number")
    text = f"{value:.6f}".rstrip("0").rstrip(".")
    return "0" if text == "-0" else text


def point(x, y):
    # Reflect the positions explicitly so text stays upright.
    return f"({number(x)},{number(-y)})"


def color_hex(color):
    if not re.fullmatch(r"#(?:[0-9a-fA-F]{3}){1,2}", color):
        raise ValueError("expected a line color in #RGB or #RRGGBB format")
    digits = color[1:].upper()
    return "".join(c * 2 for c in digits) if len(digits) == 3 else digits


def track_commands(track, line_count):
    lines = track["lines"]
    if any(type(i) is not int or not 0 <= i < line_count for i in lines):
        raise ValueError("invalid track line index")
    points = track["points"]
    for (x, y), (u, v) in zip(points, points[1:]):
        dx, dy = u - x, v - y
        length = math.hypot(dx, dy)
        if length == 0:
            continue
        # In the map's y-down frame (-dy, dx) points to the right of travel.
        # The first lane is on the left. A sole lane has exactly zero offset.
        for slot, line in enumerate(lines):
            shift = (slot - (len(lines) - 1) / 2) * PITCH
            ox, oy = -dy / length * shift, dx / length * shift
            a = point(x + ox, y + oy)
            b = point(u + ox, v + oy)
            yield rf"\draw[ammLine{line}] {a} -- {b};"


def node(options, at, text, size):
    size_pt = size * CELL_PT
    font = rf"\fontsize{{{number(size_pt)}pt}}{{{number(size_pt * LEADING)}pt}}\selectfont"
    return rf"\node[{options},font={{{font}}}] at {at} {{{text.translate(TEX_ESCAPES)}}};"


def label_commands(label):
    rows = label["text"]
    if not isinstance(rows, list) or not all(isinstance(row, str) for row in rows):
        raise ValueError("label text must be an array of strings")
    x, y = label["at"]
    angle = math.fmod(label["angle"], 360)
    radians = math.radians(angle)
    anchor = ANCHORS[label["anchor"]]
    options = f"anchor={anchor},rotate={number(-angle)}"
    scale = label.get("font_scale")
    size = TEXT_SIZE * (scale if scale and scale > 0 else 1)
    # Rotate the row origins about the first baseline, just like the glyphs.
    for i, row in enumerate(rows):
        down = i * LEADING * size
        at = point(x - down * math.sin(radians), y + down * math.cos(radians))
        secondary = label.get("bilingual") and i == 1
        yield node(options, at, row, size * SECONDARY if secondary else size)


def render(drawing):
    """Return one locally scoped tikzpicture from a decoded Map."""
    if not isinstance(drawing, dict) or "tracks" not in drawing or "labels" not in drawing:
        raise ValueError("expected a finished Map with tracks and labels")
    out = [
        rf"% 1 grid cell = {CELL_PT}pt. Map coordinates (x,y) become (x,-y).",
        r"% Load \usepackage{tikz} and use XeLaTeX or LuaLaTeX with fonts covering the labels.",
        r"% For Chinese, configure a CJK font, e.g. with \usepackage{ctex}.",
        "% Shared lanes use straight segments with round caps. Bends may have gaps or overlaps.",
        r"\begingroup",
        rf"\begin{{tikzpicture}}[x={CELL_PT}pt,y={CELL_PT}pt,inner sep=0pt,outer sep=0pt]",
    ]
    for i, line in enumerate(drawing["lines"]):
        color = color_hex(line["color"])
        out.append(rf"\definecolor{{ammLine{i}}}{{HTML}}{{{color}}}")

    out.append(rf"\begin{{scope}}[line width={number(PITCH * CELL_PT)}pt,line cap=round]")
    for track in drawing["tracks"]:
        out.extend(track_commands(track, len(drawing["lines"])))
    out.append(r"\end{scope}")

    for station in drawing["stations"]:
        at = point(*station["at"])
        radius = PITCH * (max(1, len(station["lines"])) / 2 + 0.2) * CELL_PT
        out.append(rf"\filldraw[fill=white,draw=black,line width=1pt] {at} circle[radius={number(radius)}pt];")
    for label in drawing["labels"]:
        out.extend(label_commands(label))
    credit = drawing.get("attribution", "")
    if not isinstance(credit, str):
        raise ValueError("attribution must be a string")
    if credit:
        out.append(node("anchor=north west,yshift=-4pt", "(current bounding box.south west)", credit, 0.24))
    out.extend([r"\end{tikzpicture}", r"\endgroup", ""])
    return "\n".join(out)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("map", nargs="?", default="-", help="finished Map JSON file, or - for standard input")
    args = parser.parse_args()
    try:
        source = sys.stdin.read() if args.map == "-" else Path(args.map).read_text(encoding="utf-8")
        sys.stdout.write(render(json.loads(source)))
    except OSError as error:
        parser.error(error.strerror)
    except (ValueError, TypeError, KeyError, OverflowError) as error:
        parser.error(f"invalid Map JSON: {error}")


if __name__ == "__main__":
    main()
