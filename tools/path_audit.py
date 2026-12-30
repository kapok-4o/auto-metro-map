"""Audit service paths within each line of a Network JSON file.

    python3 tools/path_audit.py network.json [--json]

All indices are zero-based. The reference is the longer path, or the earlier
one for a tie. Starting at its offset and following the reported direction
reproduces the other path, including repeated calls. Paths with fewer than
two calls have no interval to compare.

Priority is duplicate, reverse, loop rotation, then strict subpath. For
multiple rotations or subpaths, prefer forward, then the lowest offset.
Only a repeated first stop at the end permits wrapping, for at most one lap.
"""

import argparse
import json
import sys
from itertools import combinations
from pathlib import Path


NOTE = "A subpath may be an intentional short-turn service. Review before removing it."


def _match(reference, path):
    """Return one reason, direction and original starting station index."""
    size = len(path)
    closed = reference[0] == reference[-1]
    if size == len(reference):
        if path == reference:
            return "duplicate", "forward", 0
        if path == reference[::-1]:
            return "reverse", "reverse", 0 if closed else size - 1
        if not closed or path[0] != path[-1]:
            return None
        reason = "rotation"
    else:
        reason = "subpath"

    # Drop just the closing marker. A forward trip starts in the first
    # copy, a backward trip in the second. Neither can exceed the original.
    lap = len(reference) - 1 if closed else 0
    if closed:
        stops = reference[:-1] * 2
        starts = range(lap)
        ends = range(lap, len(stops))
    else:
        stops = reference
        starts = range(len(stops) - size + 1)
        ends = range(size - 1, len(stops))

    for start in starts:
        if stops[start] == path[0] and stops[start:start + size] == path:
            return reason, "forward", start
    backward = path[::-1]
    for end in ends:
        if stops[end] == path[0] and stops[end - size + 1:end + 1] == backward:
            return reason, "reverse", end - lap
    return None


def _paths(line, where):
    paths = line.get("paths")
    if not isinstance(paths, list):
        raise ValueError(f"{where}.paths must be an array")
    for i, path in enumerate(paths):
        if not isinstance(path, list):
            raise ValueError(f"{where}.paths[{i}] must be an array")
        for j, stop in enumerate(path):
            if not isinstance(stop, str) or not stop.strip():
                raise ValueError(f"{where}.paths[{i}][{j}] must be a nonblank station ID")
        if len(path) >= 2:
            yield i, path


def audit(network):
    """Report each matching pair once, in input line and pair order."""
    if not isinstance(network, dict) or not isinstance(network.get("lines"), list):
        raise ValueError("expected a network with a lines array")
    matches = []
    for index, line in enumerate(network["lines"]):
        where = f"lines[{index}]"
        line_id = line.get("id") if isinstance(line, dict) else None
        if not isinstance(line_id, str) or not line_id.strip():
            raise ValueError(f"{where}.id must be a nonblank line ID")
        for (i, reference), (j, path) in combinations(_paths(line, where), 2):
            if len(path) > len(reference):
                i, j = j, i
                reference, path = path, reference
            match = _match(reference, path)
            if match is not None:
                reason, direction, offset = match
                matches.append({
                    "line": line_id, "reference": i, "path": j,
                    "reason": reason, "direction": direction, "offset": offset,
                })
    return matches


def main(argv=None):
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument("network", type=Path)
    parser.add_argument("--json", action="store_true", help="print a JSON report")
    args = parser.parse_args(argv)
    try:
        matches = audit(json.loads(args.network.read_text(encoding="utf-8")))
    except (OSError, ValueError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 2

    if args.json:
        print(json.dumps({"matches": matches, "note": NOTE}, ensure_ascii=False, indent=2))
    elif matches:
        for match in matches:
            print("Line {line}  paths[{path}] is a {reason} of paths[{reference}] "
                  "({direction} from offset {offset})".format(**match))
        print(NOTE)
    else:
        print("No matching paths.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
