#!/usr/bin/env python3
"""Suggest readable line colours from a fixed palette.

The input Network is never modified.  Colour proximity uses the same linear
sRGB distance and luminance thresholds as tools/line_colours.py.  Lines named
by --locked keep their input colours, while other lines receive colours from
the palette.  The small-search path enumerates every assignment.  Larger
search spaces use a deterministic, bounded coordinate search.
"""

import argparse
import json
import math
import re
import sys
from collections import defaultdict
from itertools import combinations, product
from pathlib import Path

import line_colours


DEFAULT_DISTANCE = line_colours.DEFAULT_DISTANCE
DEFAULT_LUMINANCE = line_colours.DEFAULT_LUMINANCE
DEFAULT_MAX_STATES = 100_000
CONTACT_WEIGHTS = {
    "shared_segment": 3,
    "shared_station": 2,
    "none": 1,
}
COLOUR_PATTERN = re.compile(r"#[0-9a-fA-F]{6}\Z")


def canonical_colour(value, label="colour"):
    if not isinstance(value, str) or not COLOUR_PATTERN.fullmatch(value.strip()):
        raise ValueError(f"{label} must be in #RRGGBB format")
    return value.strip().lower()


def parse_palette(value):
    """Read a palette from a list, a JSON value, a file, or comma-separated text."""
    if isinstance(value, (list, tuple)):
        raw = list(value)
    elif isinstance(value, str):
        text = value.strip()
        if not text:
            raise ValueError("palette must contain at least one colour")
        possible_path = Path(text)
        if possible_path.is_file():
            try:
                with possible_path.open(encoding="utf-8") as source:
                    raw_value = json.load(source)
            except (OSError, json.JSONDecodeError) as error:
                raise ValueError(f"could not read palette {text!r}: {error}") from error
            raw = _palette_values(raw_value)
        elif text.startswith("[") or text.startswith("{"):
            try:
                raw = _palette_values(json.loads(text))
            except json.JSONDecodeError as error:
                raise ValueError(f"invalid palette JSON: {error}") from error
        else:
            raw = text.split(",")
    else:
        raw = _palette_values(value)

    colours = sorted({canonical_colour(item, f"palette[{index}]") for index, item in enumerate(raw)})
    if not colours:
        raise ValueError("palette must contain at least one colour")
    return colours


def _palette_values(value):
    if isinstance(value, list):
        return value
    if isinstance(value, dict):
        for key in ("colors", "colours", "palette"):
            if key in value and isinstance(value[key], list):
                return value[key]
    raise ValueError("palette must be an array or an object containing an array")


def parse_locked(value):
    """Accept line IDs as a sequence, a JSON array, or comma-separated text."""
    if value is None:
        return []
    if isinstance(value, (list, tuple, set)):
        raw = list(value)
    elif isinstance(value, str):
        text = value.strip()
        if not text:
            return []
        if text.startswith("["):
            try:
                raw = json.loads(text)
            except json.JSONDecodeError as error:
                raise ValueError(f"invalid locked line JSON: {error}") from error
            if not isinstance(raw, list):
                raise ValueError("locked line JSON must be an array")
        else:
            raw = text.split(",")
    else:
        raise ValueError("locked lines must be an array or comma-separated IDs")

    locked = []
    seen = set()
    for index, item in enumerate(raw):
        if not isinstance(item, str) or not item.strip():
            raise ValueError(f"locked[{index}] must be a non-empty line ID")
        line_id = item.strip()
        if line_id not in seen:
            locked.append(line_id)
            seen.add(line_id)
    return locked


def _validate_thresholds(distance, luminance):
    if not 0 <= distance <= math.sqrt(3):
        raise ValueError("distance threshold must be in [0, sqrt(3)]")
    if not 0 <= luminance <= 1:
        raise ValueError("luminance threshold must be in [0, 1]")


def _network_lines(network):
    if not isinstance(network, dict):
        raise ValueError("expected a Network object")
    stations = line_colours.index_by_id(network, "stations")
    records = line_colours.index_by_id(network, "lines")
    if not records:
        raise ValueError("lines must contain at least one line")
    parsed = {line_id: line_colours.read_line(record, stations) for line_id, record in records.items()}
    return records, parsed


def _contact(first, second):
    segments = sorted(first.segments & second.segments)
    stations = first.stations & second.stations
    for segment in segments:
        stations.difference_update(segment)
    if segments:
        contact = "shared_segment"
    elif stations:
        contact = "shared_station"
    else:
        contact = "none"
    return contact, segments, sorted(stations)


def _pairs(parsed):
    pairs = []
    line_ids = sorted(parsed)
    for first_id, second_id in combinations(line_ids, 2):
        contact, segments, stations = _contact(parsed[first_id], parsed[second_id])
        pairs.append({
            "lines": (first_id, second_id),
            "contact": contact,
            "segments": segments,
            "stations": stations,
            "weight": CONTACT_WEIGHTS[contact],
        })
    return pairs


def _colour_metrics(colour):
    rgb = tuple(linear for linear in (line_colours.linear(int(channel, 16)) for channel in (colour[1:3], colour[3:5], colour[5:7])))
    r, g, b = rgb
    luminance = 0.2126 * r + 0.7152 * g + 0.0722 * b
    return rgb, luminance


def _near_colour(first, second, metrics, distance, luminance):
    first_rgb, first_luminance = metrics[first]
    second_rgb, second_luminance = metrics[second]
    values = {
        "distance": math.dist(first_rgb, second_rgb),
        "luminance_delta": abs(first_luminance - second_luminance),
    }
    reasons = [
        name for name, value, threshold in (
            ("distance", values["distance"], distance),
            ("luminance_delta", values["luminance_delta"], luminance),
        )
        if value <= threshold
    ]
    return values, reasons


def _assignment_score(assignment, original, pairs, metrics, distance, luminance):
    counts = {contact: 0 for contact in CONTACT_WEIGHTS}
    weighted = 0
    conflicts = []
    for pair in pairs:
        first, second = pair["lines"]
        values, reasons = _near_colour(
            assignment[first], assignment[second], metrics, distance, luminance
        )
        if not reasons:
            continue
        counts[pair["contact"]] += 1
        weighted += pair["weight"]
        conflicts.append((pair, values, reasons))

    changed = sum(
        assignment[line_id].lower() != original[line_id].lower() for line_id in sorted(assignment)
    )
    total_conflicts = len(conflicts)
    tie_break = tuple(assignment[line_id] for line_id in sorted(assignment))
    score = (weighted, changed, total_conflicts, tie_break)
    return score, counts, conflicts


def _search_assignment(records, parsed, palette, locked, distance, luminance, max_states):
    line_ids = sorted(records)
    locked_set = set(locked)
    original = {line_id: canonical_colour(records[line_id]["color"]) for line_id in line_ids}
    fixed = {line_id: original[line_id] for line_id in locked_set}
    unlocked = [line_id for line_id in line_ids if line_id not in locked_set]
    metrics = {colour: _colour_metrics(colour) for colour in set(palette) | set(original.values())}
    pairs = _pairs(parsed)
    search_space = len(palette) ** len(unlocked)

    def evaluate(assignment):
        return _assignment_score(assignment, original, pairs, metrics, distance, luminance)

    if not unlocked:
        assignment = dict(fixed)
        score, counts, conflicts = evaluate(assignment)
        return assignment, score, counts, conflicts, {
            "method": "fixed",
            "evaluated_states": 1,
            "search_space": 1,
            "limit": max_states,
        }

    if search_space <= max_states:
        best = None
        evaluated = 0
        for choices in product(palette, repeat=len(unlocked)):
            assignment = dict(fixed)
            assignment.update(zip(unlocked, choices))
            candidate = evaluate(assignment)
            evaluated += 1
            if best is None or candidate[0] < best[0]:
                best = (candidate[0], assignment)
        score, counts, conflicts = evaluate(best[1])
        assignment = best[1]
        return assignment, score, counts, conflicts, {
            "method": "exhaustive",
            "evaluated_states": evaluated,
            "search_space": search_space,
            "limit": max_states,
        }

    # The bounded path starts from the current colours where possible, then
    # repeatedly tries every colour for one line.  The iteration and colour
    # order are stable, and the state counter is a hard upper bound.
    assignment = dict(fixed)
    first_colour = palette[0]
    for line_id in unlocked:
        assignment[line_id] = original[line_id] if original[line_id] in palette else first_colour
    current = evaluate(assignment)
    evaluated = 1
    improved = True
    while improved and evaluated < max_states:
        improved = False
        for line_id in unlocked:
            local_best = current
            local_colour = assignment[line_id]
            for colour in palette:
                if evaluated >= max_states:
                    break
                if colour == assignment[line_id]:
                    continue
                trial = dict(assignment)
                trial[line_id] = colour
                candidate = evaluate(trial)
                evaluated += 1
                if candidate[0] < local_best[0]:
                    local_best = candidate
                    local_colour = colour
            if local_colour != assignment[line_id]:
                assignment[line_id] = local_colour
                current = local_best
                improved = True
            if evaluated >= max_states:
                break

    score, counts, conflicts = evaluate(assignment)
    return assignment, score, counts, conflicts, {
        "method": "bounded",
        "evaluated_states": evaluated,
        "search_space": search_space,
        "limit": max_states,
    }


def _after_network(network, records, assignment):
    lines = []
    for line_id in sorted(records):
        line = dict(records[line_id])
        line["color"] = assignment[line_id]
        lines.append(line)
    result = dict(network)
    result["lines"] = lines
    return result


def _same_colour_groups(assignment):
    groups = defaultdict(list)
    for line_id, colour in sorted(assignment.items()):
        groups[colour].append(line_id)
    return [
        {"color": colour, "lines": line_ids}
        for colour, line_ids in sorted(groups.items())
        if len(line_ids) > 1
    ]


def _unresolved(conflicts, locked, same_colour_groups, palette, unlocked):
    locked_set = set(locked)
    unresolved = []
    for conflict in conflicts:
        lines = conflict["lines"]
        item = {"kind": "locked_conflict" if set(lines) <= locked_set else "colour_conflict"}
        item.update(conflict)
        unresolved.append(item)
    if len(palette) < len(unlocked):
        unresolved.append({
            "kind": "palette_shortage",
            "available_colors": len(palette),
            "unlocked_lines": len(unlocked),
            "message": "Some unlocked lines must reuse a palette colour.",
        })
    # A same-colour group is already represented by distance and luminance
    # conflicts when thresholds are non-negative.  Keep a direct diagnostic so
    # callers do not need to infer this important shortage from the metrics.
    for group in same_colour_groups:
        unresolved.append({"kind": "same_colour", **group})
    return unresolved


def fit_palette(network, palette, locked=(), distance=DEFAULT_DISTANCE,
                luminance=DEFAULT_LUMINANCE, max_states=DEFAULT_MAX_STATES):
    """Return a deterministic palette suggestion report without changing network."""
    _validate_thresholds(distance, luminance)
    if not isinstance(max_states, int) or isinstance(max_states, bool) or max_states < 1:
        raise ValueError("max_states must be a positive integer")
    colours = parse_palette(palette)
    locked_ids = parse_locked(locked)
    records, parsed = _network_lines(network)
    unknown = sorted(set(locked_ids) - set(records))
    if unknown:
        raise ValueError(f"unknown locked line ID(s): {', '.join(unknown)}")

    before = line_colours.check_network(network, distance, luminance)
    assignment, score, counts, _, search = _search_assignment(
        records, parsed, colours, locked_ids, distance, luminance, max_states
    )
    after = line_colours.check_network(
        _after_network(network, records, assignment), distance, luminance
    )
    same_colour_groups = _same_colour_groups(assignment)
    unlocked = [line_id for line_id in sorted(records) if line_id not in set(locked_ids)]
    unresolved = _unresolved(
        after["conflicts"], locked_ids, same_colour_groups, colours, unlocked
    )

    suggestions = [
        {
            "id": line_id,
            "original": records[line_id]["color"],
            "suggested": assignment[line_id],
            "locked": line_id in set(locked_ids),
            "changed": assignment[line_id].lower() != records[line_id]["color"].lower(),
        }
        for line_id in sorted(records)
    ]
    return {
        "suggestions": suggestions,
        "conflicts_before": before["conflicts"],
        "conflicts_after": after["conflicts"],
        "unresolved": unresolved,
        "same_colour_groups": same_colour_groups,
        "palette": colours,
        "locked": sorted(locked_ids),
        "objective": {
            "weighted_conflicts": score[0],
            "changed_lines": score[1],
            "conflict_count": score[2],
            "contact_weights": dict(CONTACT_WEIGHTS),
            "conflicts_by_contact": counts,
        },
        "search": search,
        "thresholds": {
            "distance": distance,
            "luminance_delta": luminance,
        },
    }


assign_palette = fit_palette


def _load_json(path):
    try:
        if path == "-":
            return json.load(sys.stdin)
        with open(path, encoding="utf-8") as source:
            return json.load(source)
    except (OSError, json.JSONDecodeError) as error:
        raise ValueError(f"could not read network {path!r}: {error}") from error


def print_text(report):
    print("Palette suggestions:")
    for suggestion in report["suggestions"]:
        status = "locked" if suggestion["locked"] else "changed" if suggestion["changed"] else "kept"
        print(f"  {suggestion['id']}: {suggestion['original']} -> {suggestion['suggested']} ({status})")

    for label in ("conflicts_before", "conflicts_after"):
        conflicts = report[label]
        print(f"{label.replace('_', ' ').capitalize()}: {len(conflicts)}")
        for conflict in conflicts:
            lines = " / ".join(
                f"{line_id} {colour}"
                for line_id, colour in zip(conflict["lines"], conflict["colors"])
            )
            places = [f"{a}-{b}" for a, b in conflict["segments"]] + conflict["stations"]
            location = f" at {', '.join(places)}" if places else ""
            print(
                f"  {lines} {conflict['contact']}{location} "
                f"distance={conflict['distance']:.6g} "
                f"luminance_delta={conflict['luminance_delta']:.6g}"
            )

    print(f"Unresolved: {len(report['unresolved'])}")
    for item in report["unresolved"]:
        if item["kind"] == "palette_shortage":
            print(
                f"  palette shortage: {item['available_colors']} colours for "
                f"{item['unlocked_lines']} unlocked lines"
            )
        elif item["kind"] == "same_colour":
            print(f"  same colour {item['color']}: {', '.join(item['lines'])}")
        else:
            print(f"  {item['kind']}: {' / '.join(item['lines'])}")
    print(
        f"Search: {report['search']['method']}, "
        f"evaluated {report['search']['evaluated_states']} state(s)."
    )


EXAMPLE_TEXT = '''Example network JSON:
{
  "name": "small",
  "stations": [
    {"id": "a", "name": "A", "lon": 0, "lat": 0},
    {"id": "b", "name": "B", "lon": 1, "lat": 0}
  ],
  "lines": [
    {"id": "M1", "name": "One", "color": "#ff0000", "paths": [["a", "b"]]},
    {"id": "M2", "name": "Two", "color": "#ff1100", "paths": [["a", "b"]]}
  ]
}
Run: python3 tools/palette_fit.py network.json --palette '#ff0000,#0000ff' --locked M1 --json
'''


def main(argv=None):
    parser = argparse.ArgumentParser(
        description=__doc__,
        formatter_class=argparse.RawDescriptionHelpFormatter,
        epilog=(
            "Example:\n"
            "  python3 tools/palette_fit.py network.json "
            "--palette '#d7263d,#1b998b,#2e86ab' --locked M1 --json\n"
            "Palette may be a comma-separated list, a JSON array, or a JSON file."
        ),
    )
    parser.add_argument("network", nargs="?", help="Network JSON file or - for standard input")
    parser.add_argument("--palette", help="comma-separated colours, JSON array, or palette JSON file")
    parser.add_argument("--locked", default="", help="comma-separated locked line IDs")
    parser.add_argument("--lock", dest="lock_ids", action="append", default=[], help="lock one line ID")
    parser.add_argument("--json", action="store_true", help="write a stable JSON report")
    parser.add_argument(
        "--distance", type=float, default=DEFAULT_DISTANCE,
        help="Euclidean distance threshold in [0, sqrt(3)] (default: %(default)s)",
    )
    parser.add_argument(
        "--luminance", type=float, default=DEFAULT_LUMINANCE,
        help="absolute luminance difference in [0, 1] (default: %(default)s)",
    )
    parser.add_argument(
        "--max-states", type=int, default=DEFAULT_MAX_STATES,
        help="maximum assignments to inspect before bounded search (default: %(default)s)",
    )
    parser.add_argument("--example", action="store_true", help="print a small input and command example")
    args = parser.parse_args(argv)
    if args.example:
        print(EXAMPLE_TEXT, end="")
        return 0
    if not args.network:
        parser.error("the following arguments are required: network")
    if args.palette is None:
        parser.error("the following arguments are required: --palette")

    try:
        network = _load_json(args.network)
        palette = parse_palette(args.palette)
        locked = parse_locked(args.locked)
        for line_id in args.lock_ids:
            locked.extend(parse_locked(line_id))
        report = fit_palette(
            network,
            palette,
            locked,
            args.distance,
            args.luminance,
            args.max_states,
        )
    except (OSError, ValueError) as error:
        parser.error(str(error))

    if args.json:
        print(json.dumps(report, ensure_ascii=False, indent=2, sort_keys=True))
    else:
        print_text(report)
    return 0


if __name__ == "__main__":
    sys.exit(main())
