"""Compare transfer opportunities between lines in two Network JSON files.

    python3 tools/transfer_diff.py before.json after.json [--json]

Each shared station ID gives one direct transfer. Each undirected walking
link gives at most one walk per line pair, even if both lines serve both
ends. Line pairs and walking station pairs are sorted independently by ID.
"""

import argparse
import json
import sys
from collections import defaultdict
from dataclasses import dataclass, field
from itertools import combinations, product
from pathlib import Path


@dataclass
class _Transfers:
    direct: set = field(default_factory=set)
    walking: set = field(default_factory=set)

    def counts(self):
        return {"direct": len(self.direct), "walking": len(self.walking)}


def _array(value, location):
    if not isinstance(value, list):
        raise ValueError(f"{location}: expected an array")
    return value


def _records(network, side, table):
    seen = set()
    location = f"{side}.{table}"
    for index, record in enumerate(_array(network.get(table), location)):
        row = f"{location}[{index}]"
        if not isinstance(record, dict):
            raise ValueError(f"{row}: expected an object")
        key = record.get("id")
        if not isinstance(key, str) or not key.strip():
            raise ValueError(f"{row}.id: expected a nonblank string")
        if key in seen:
            raise ValueError(f"{row}.id: duplicate ID {key!r}")
        seen.add(key)
        yield row, record


def _station_ids(value, location, serving):
    for index, key in enumerate(_array(value, location)):
        if not isinstance(key, str) or key not in serving:
            raise ValueError(f"{location}[{index}]: unknown station {key!r}")
    return value


def _index(network, side):
    if not isinstance(network, dict):
        raise ValueError(f"{side}: expected a Network object")
    serving = {s["id"]: set() for _, s in _records(network, side, "stations")}
    for row, line in _records(network, side, "lines"):
        paths = _array(line.get("paths"), f"{row}.paths")
        for index, path in enumerate(paths):
            for stop in _station_ids(path, f"{row}.paths[{index}]", serving):
                serving[stop].add(line["id"])

    transfers = defaultdict(_Transfers)
    for stop, lines in serving.items():
        for pair in combinations(sorted(lines), 2):
            transfers[pair].direct.add(stop)

    # Validate at the original indices before normalising undirected links.
    walks = set()
    for index, link in enumerate(_array(network.get("links", []), f"{side}.links")):
        location = f"{side}.links[{index}]"
        stops = _station_ids(link, location, serving)
        if len(stops) != 2:
            raise ValueError(f"{location}: expected two station IDs")
        a, b = sorted(stops)
        if a != b:
            walks.add((a, b))
    for a, b in walks:
        for left, right in product(serving[a], serving[b]):
            if left != right:
                pair = tuple(sorted((left, right)))
                transfers[pair].walking.add((a, b))
    return transfers


def _transition(old, new):
    if new.direct and not old.direct:
        return "first_direct"
    if old.direct and not new.direct and new.walking:
        return "walking_only"
    if not new.direct and not new.walking:
        return "last_lost"
    return None


def _changes(old, new, encode):
    return {
        "added": [encode(item) for item in sorted(new - old)],
        "removed": [encode(item) for item in sorted(old - new)],
    }


def compare(before, after):
    """List changed line pairs, counting all opportunities on each side.

    first_direct means the first shared stop, walking_only means the last
    shared stop was lost but a walk remains, and last_lost means neither
    kind remains. Other changes have a null transition.
    """
    old = _index(before, "before")
    new = _index(after, "after")
    changes = []
    for pair in sorted(old.keys() | new.keys()):
        a, b = old[pair], new[pair]
        if a == b:
            continue
        changes.append({
            "lines": list(pair),
            "before": a.counts(),
            "after": b.counts(),
            "direct": _changes(a.direct, b.direct, str),
            "walking": _changes(a.walking, b.walking, list),
            "transition": _transition(a, b),
        })
    return {"transfer_changes": changes}


def format_text(report):
    labels = {
        "first_direct": "First direct transfer",
        "walking_only": "Walking only",
        "last_lost": "Last transfer lost",
    }
    rows = []
    for change in report["transfer_changes"]:
        first, second = change["lines"]
        counts = ", ".join(
            f"{kind} {change['before'][kind]} -> {change['after'][kind]}"
            for kind in ("direct", "walking")
        )
        rows.append(f"Lines {first!r} / {second!r} ({counts})")
        if change["transition"]:
            rows.append("  " + labels[change["transition"]])
        for action in ("added", "removed"):
            for stop in change["direct"][action]:
                rows.append(f"  Direct {action}: {stop!r}")
        for action in ("added", "removed"):
            for a, b in change["walking"][action]:
                rows.append(f"  Walking {action}: {a!r} -- {b!r}")
    return "\n".join(rows) if rows else "No transfer changes."


def _read(path):
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as error:
        raise ValueError(f"{path}: {error}") from error


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("before", type=Path, help="original Network JSON")
    parser.add_argument("after", type=Path, help="updated Network JSON")
    parser.add_argument("--json", action="store_true", help="output JSON instead of text")
    args = parser.parse_args(argv)
    try:
        report = compare(_read(args.before), _read(args.after))
    except ValueError as error:
        print(f"error: {error}", file=sys.stderr)
        return 2
    if args.json:
        print(json.dumps(report, indent=2, ensure_ascii=False))
    else:
        print(format_text(report))
    return 0


if __name__ == "__main__":
    sys.exit(main())
