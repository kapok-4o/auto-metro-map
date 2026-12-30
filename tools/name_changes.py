"""Compare station labels in two finished Map JSON files.

    python3 tools/name_changes.py before.json after.json [--json]

One row per changed or ambiguous station, sorted by station ID. In JSON,
each side is null for an absent station, [] for an unlabelled station, or
a list of labels. Multiple labels are shown without guessing a pairing.
Offsets are [x, y] in grid cells from the station to the first baseline.
Reflow preserves the joined text apart from whitespace. Adding a translation
changes the content (renamed) as well as the bilingual flag.
"""

import argparse
import json
import math
import sys
from pathlib import Path


def _records(drawing, table, side):
    rows = drawing.get(table)
    if not isinstance(rows, list):
        raise ValueError(f"{side}.{table}: expected an array")
    for i, row in enumerate(rows):
        where = f"{side}.{table}[{i}]"
        if not isinstance(row, dict):
            raise ValueError(f"{where}: expected an object")
        yield where, row


def _number(value, where):
    if type(value) not in (int, float) or not math.isfinite(value):
        raise ValueError(f"{where}: expected a finite number")
    return value


def _point(row, where):
    at = row.get("at")
    if not isinstance(at, list) or len(at) != 2:
        raise ValueError(f"{where}.at: expected two coordinates")
    return [_number(v, f"{where}.at[{i}]") for i, v in enumerate(at)]


def _label(row, station_at, where):
    text = row.get("text")
    if not isinstance(text, list) or not all(isinstance(line, str) for line in text):
        raise ValueError(f"{where}.text: expected an array of strings")
    bilingual = row.get("bilingual", False)
    if not isinstance(bilingual, bool):
        raise ValueError(f"{where}.bilingual: expected a boolean")
    if row.get("anchor") not in ("start", "middle", "end"):
        raise ValueError(f"{where}.anchor: expected start, middle or end")
    scale = row.get("font_scale")
    at = _point(row, where)
    return {
        "text": text,
        "bilingual": bilingual,
        "anchor": row["anchor"],
        "angle": _number(row.get("angle"), f"{where}.angle"),
        "font_scale": 1 if scale is None else _number(scale, f"{where}.font_scale"),
        "offset": [_number(v - s, f"{where}.offset[{i}]") for i, (v, s) in enumerate(zip(at, station_at))],
    }


def _index(drawing, side):
    if not isinstance(drawing, dict):
        raise ValueError(f"{side}: expected a Map object")
    points = {}
    for where, station in _records(drawing, "stations", side):
        key = station.get("id")
        if not isinstance(key, str) or not key.strip():
            raise ValueError(f"{where}.id: expected a nonblank station ID")
        if key in points:
            raise ValueError(f"{where}.id: duplicate station ID {key!r}")
        points[key] = _point(station, where)

    labels = {key: [] for key in points}
    for where, row in _records(drawing, "labels", side):
        key = row.get("station")
        if not isinstance(key, str) or key not in points:
            raise ValueError(f"{where}.station: unknown station {key!r}")
        labels[key].append(_label(row, points[key], where))
    for candidates in labels.values():
        if len(candidates) > 1:
            candidates.sort(key=json.dumps)
    return labels


def _content(lines):
    return "".join("".join(lines).split())


def _changes(old, new):
    changes = []
    if old is None:
        changes.append("station_added")
    elif new is None:
        changes.append("station_removed")
    if len(old or []) > 1 or len(new or []) > 1:
        changes.append("ambiguous")
    if changes:
        return changes
    if not old or not new:
        if old == new:
            return []
        return ["label_lost" if old else "label_restored"]

    a, b = old[0], new[0]
    if a["text"] != b["text"]:
        same = _content(a["text"]) == _content(b["text"])
        changes.append("reflowed" if same else "renamed")
    for field in ("bilingual", "anchor", "font_scale"):
        if a[field] != b[field]:
            changes.append(field)
    # Treat whole turns and roundoff from subtracting map coordinates as zero.
    turn = a["angle"] % 360 - b["angle"] % 360
    if abs(math.remainder(turn, 360)) > 1e-9:
        changes.append("angle")
    if any(abs(x - y) > 1e-9 for x, y in zip(a["offset"], b["offset"])):
        changes.append("moved")
    return changes


def compare(before, after):
    """Return the changes by station ID, independently of both table orders."""
    old, new = _index(before, "before"), _index(after, "after")
    rows = []
    for key in sorted(old.keys() | new.keys()):
        a, b = old.get(key), new.get(key)
        changes = _changes(a, b)
        if changes:
            rows.append({"station": key, "changes": changes, "before": a, "after": b})
    return rows


def _describe(labels):
    if labels is None:
        return "absent"
    if not labels:
        return "unlabelled"
    parts = []
    for label in labels:
        text = json.dumps(label["text"], ensure_ascii=False)
        translation = " bilingual" if label["bilingual"] else ""
        parts.append(
            f"{text}{translation} {label['anchor']} {label['angle']}° "
            f"×{label['font_scale']} offset={label['offset']}"
        )
    return " | ".join(parts)


def format_text(rows):
    lines = ["station\tchanges\tbefore\tafter"]
    for row in rows:
        key = json.dumps(row["station"], ensure_ascii=False)
        lines.append("\t".join([
            key, ",".join(row["changes"]), _describe(row["before"]), _describe(row["after"]),
        ]))
    return "\n".join(lines)


def _read(path):
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except ValueError as error:
        raise ValueError(f"{path.name}: {error}") from error


def main(argv=None):
    parser = argparse.ArgumentParser(
        description=__doc__.splitlines()[0], epilog=__doc__.split("\n\n")[-1],
    )
    parser.add_argument("before", type=Path)
    parser.add_argument("after", type=Path)
    parser.add_argument("--json", action="store_true", help="write JSON instead of a tab-separated table")
    args = parser.parse_args(argv)
    try:
        rows = compare(_read(args.before), _read(args.after))
    except (OSError, ValueError, OverflowError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 2
    print(json.dumps(rows, ensure_ascii=False, indent=2) if args.json else format_text(rows))
    return 0


if __name__ == "__main__":
    sys.exit(main())
