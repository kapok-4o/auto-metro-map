"""Review station correspondences between two geographic Networks, without changing IDs.

    python3 -B tools/id_match.py old.json new.json
    python3 -B tools/id_match.py old.json new.json --locks pairs.json --json

Each "-" reads one line of JSON from stdin. This example confirms B and 8.

    python3 -B tools/id_match.py - - --locks - <<'JSON'
{"name":"Old","stations":[{"id":"A","name":"West End","lon":0,"lat":0},{"id":"B","name":"Park","lon":0.01,"lat":0}],"lines":[{"id":"L","name":"Red","color":"#ee0000","paths":[["A","B"]]}]}
{"name":"New","stations":[{"id":"8","name":"PARK","lon":0.01,"lat":0},{"id":"9","name":"West-End","lon":0.0001,"lat":0}],"lines":[{"id":"R","name":"Red","color":"#ee0000","paths":[["8","9"]]}]}
[["B","8"]]
JSON

Locks reserve both IDs before ranking, even outside the 500 m search radius.
Proximity contributes up to 40 points (linear to zero at 500 m). Equal
nonempty primary names add 40. Neighbor names add 20 times the size of
the intersection divided by the size of the union (Jaccard similarity).
Empty sets give no bonus. Components are rounded to two decimal places.
Names use Unicode NFKC and case folding, ignoring spaces and punctuation.
Only consecutive stops on a service count as neighbors, in both directions,
excluding walking links.

CSV on stdout has one row per locked or high pair and one per remaining
station. High requires at least 70 points and a lead of at least 10 on
both sides in a single pass. A negative margin means another candidate
scored higher. A missing rival leaves the margin blank.
For conflict or unmatched rows, best_candidate_id and scores describe the
best alternative only (ties displayed by ID). Use --json for all evidence.
"""

import argparse
import csv
import json
import math
import sys
import unicodedata
from bisect import bisect_left, bisect_right
from collections import defaultdict
from dataclasses import dataclass, field
from pathlib import Path

if __package__:
    from . import geojson_out as geo
    from .odd_gaps import RADIUS_M, metres
else:
    import geojson_out as geo
    from odd_gaps import RADIUS_M, metres


SEARCH_M = 500
MIN_SCORE = 70
MIN_LEAD = 10


def normalize(name):
    folded = unicodedata.normalize("NFKC", name).casefold()
    return "".join(c for c in folded if not c.isspace() and not unicodedata.category(c).startswith("P"))


@dataclass
class Station:
    record: dict
    normalized: str
    neighbors: set = field(default_factory=set)


def _stations(network, side):
    if not isinstance(network, dict):
        raise ValueError(f"{side}: expected a Network object")
    geo.titles(network, side + ".")
    stations = {}
    for at, row in geo.rows(network, "stations"):
        geo.titles(row, f"{side}.{at}.")
        geo.coordinate(row.get("lon"), f"{side}.{at}.lon", 180)
        geo.coordinate(row.get("lat"), f"{side}.{at}.lat", 90)
        stations[row["id"]] = Station(row, normalize(row["name"]))

    for at, line in geo.rows(network, "lines"):
        where = f"{side}.{at}.paths"
        for i, path in enumerate(geo.array(line.get("paths"), where)):
            stops = geo.resolve(path, f"{where}[{i}]", stations)
            for a, b in zip(stops, stops[1:]):
                if a is b:
                    continue
                if b.normalized:
                    a.neighbors.add(b.normalized)
                if a.normalized:
                    b.neighbors.add(a.normalized)
    for i, link in enumerate(geo.array(network.get("links", []), f"{side}.links")):
        where = f"{side}.links[{i}]"
        if len(geo.resolve(link, where, stations)) != 2:
            raise ValueError(f"{where}: expected a pair of stations")
    return stations


def _locks(pairs, old, new):
    if not isinstance(pairs, (list, tuple)):
        raise ValueError("locks: expected an array of [old ID, new ID] pairs")
    used_old, used_new = set(), set()
    for i, pair in enumerate(pairs):
        if not isinstance(pair, (list, tuple)) or len(pair) != 2:
            raise ValueError(f"locks[{i}]: expected [old ID, new ID]")
        for key, side, stations, used in ((pair[0], "old", old, used_old), (pair[1], "new", new, used_new)):
            if not isinstance(key, str) or key not in stations:
                raise ValueError(f"locks[{i}]: unknown {side} station {key!r}")
            if key in used:
                raise ValueError(f"locks[{i}]: {side} station {key!r} locked twice")
            used.add(key)
    return used_old, used_new


def _score(a, b, distance):
    union = a.neighbors | b.neighbors
    common = a.neighbors & b.neighbors
    proximity = round(40 * max(0, 1 - distance / SEARCH_M), 2)
    name = 40 if a.normalized and a.normalized == b.normalized else 0
    neighbors = round(20 * len(common) / len(union), 2) if union else 0
    return {
        "old_id": a.record["id"], "new_id": b.record["id"],
        "old_name": a.record["name"], "new_name": b.record["name"],
        "distance_m": round(distance, 3), "geo_score": proximity,
        "name_score": name, "neighbor_score": neighbors,
        "score": round(proximity + name + neighbors, 2),
        "old_normalized": a.normalized, "new_normalized": b.normalized,
        "old_neighbors": sorted(a.neighbors), "new_neighbors": sorted(b.neighbors),
        "old_margin": None, "new_margin": None,
    }


def _nearby(old, new, locked_old, locked_new):
    # Latitude alone gives a safe lower bound even across the date line.
    band = math.degrees(SEARCH_M / RADIUS_M)
    ordered = sorted(new.keys() - locked_new, key=lambda key: new[key].record["lat"])
    latitudes = [new[key].record["lat"] for key in ordered]
    for key in old.keys() - locked_old:
        a = old[key]
        lat = a.record["lat"]
        start = bisect_left(latitudes, lat - band)
        end = bisect_right(latitudes, lat + band)
        for other in ordered[start:end]:
            b = new[other]
            distance = metres(a.record, b.record)
            if distance <= SEARCH_M:
                yield _score(a, b, distance)


def _rank(groups, other_id, margin):
    # Both indexes share each candidate. Compare it to the best *other*
    # choice, including an equal-scoring one regardless of ID order.
    for choices in groups.values():
        choices.sort(key=lambda c: (-c["score"], c[other_id]))
        if len(choices) < 2:
            continue
        for i, candidate in enumerate(choices):
            rival = choices[1] if i == 0 else choices[0]
            candidate[margin] = round(candidate["score"] - rival["score"], 2)


def _decision(best):
    if not best:
        return "unmatched", "no available station within radius"
    if best["score"] < MIN_SCORE:
        return "unmatched", "below minimum score"
    for side in ("old", "new"):
        gap = best[side + "_margin"]
        if gap is not None and gap < MIN_LEAD:
            if gap < 0:
                return "conflict", f"not best on {side} side"
            return "conflict", f"tie on {side} side" if gap == 0 else f"small lead on {side} side"
    return "high", "clear mutual best"


def match(before, after, locks=()):
    """Report each station once. Only locked and high rows contain both IDs."""
    old, new = _stations(before, "old"), _stations(after, "new")
    locked_old, locked_new = _locks(locks, old, new)
    by_old, by_new = defaultdict(list), defaultdict(list)
    for candidate in _nearby(old, new, locked_old, locked_new):
        by_old[candidate["old_id"]].append(candidate)
        by_new[candidate["new_id"]].append(candidate)
    _rank(by_old, "new_id", "old_margin")
    _rank(by_new, "old_id", "new_margin")

    for left, right in locks:
        a, b = old[left], new[right]
        evidence = _score(a, b, metres(a.record, b.record))
        by_old[left].append(evidence)
        by_new[right].append(evidence)

    rows = []

    def report(left, right, status, reason):
        rows.append({
            "status": status, "old_id": left, "new_id": right,
            "old_name": old[left].record["name"] if left else None,
            "new_name": new[right].record["name"] if right else None,
            "reason": reason, "old_candidates": by_old.get(left, []),
            "new_candidates": by_new.get(right, []),
        })

    # Never promote a runner-up by removing an earlier winner from its ranking.
    paired = set()
    for left in sorted(old):
        best = by_old[left][0] if by_old[left] else None
        status, reason = ("locked", "confirmed pair") if left in locked_old else _decision(best)
        right = best["new_id"] if status in ("high", "locked") else None
        if right:
            paired.add(right)
        report(left, right, status, reason)
    for right in sorted(new.keys() - paired):
        best = by_new[right][0] if by_new[right] else None
        report(None, right, *_decision(best))
    return rows


def write_csv(rows, stream):
    summary = ["status", "old_id", "new_id", "old_name", "new_name", "reason"]
    scores = ["score", "distance_m", "geo_score", "name_score", "neighbor_score", "old_margin", "new_margin"]
    writer = csv.writer(stream)
    writer.writerow(summary + ["best_candidate_id", "best_candidate_name"] + scores)
    for row in rows:
        choices = row["old_candidates"] or row["new_candidates"]
        best = choices[0] if choices else {}
        other = "new" if row["old_id"] else "old"
        alternative = [None, None]
        if not (row["old_id"] and row["new_id"]):
            alternative = [best.get(other + "_id"), best.get(other + "_name")]
        writer.writerow([row[key] for key in summary] + alternative + [best.get(key) for key in scores])


def _read(path):
    try:
        raw = sys.stdin.readline() if path == Path("-") else path.read_text(encoding="utf-8-sig")
        return json.loads(raw)
    except (OSError, ValueError) as error:
        raise ValueError(f"{path}: {error}") from error


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("old", type=Path, help="old Network JSON")
    parser.add_argument("new", type=Path, help="new Network JSON")
    parser.add_argument("--locks", type=Path, help="JSON array of confirmed [old ID, new ID] pairs")
    parser.add_argument("--json", action="store_true", help="print all ranked candidates as JSON instead of CSV")
    args = parser.parse_args(argv)
    try:
        old, new = _read(args.old), _read(args.new)
        locks = _read(args.locks) if args.locks else []
        rows = match(old, new, locks)
        if args.json:
            print(json.dumps(rows, ensure_ascii=False, allow_nan=False, indent=2))
        else:
            write_csv(rows, sys.stdout)
    except (ValueError, OSError, RecursionError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()
