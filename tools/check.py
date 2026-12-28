"""Looks for mistakes in example networks.

    python3 tools/check.py vienna

Prints one line per finding. Counts are compared with `expected` in tools/fixes/<city>.json.
"""

import json
import math
import sys
from collections import Counter, defaultdict
from pathlib import Path

ROOT = Path(__file__).parent


def metres(a, b):
    k = math.cos(math.radians(a["lat"])) * 111_320
    return math.hypot((a["lon"] - b["lon"]) * k, (a["lat"] - b["lat"]) * 110_574)


def check(city):
    network = json.loads((ROOT.parent / "examples" / f"{city}.json").read_text(encoding="utf-8"))
    fixes = ROOT / "fixes" / f"{city}.json"
    expected = json.loads(fixes.read_text(encoding="utf-8")).get("expected", {}) if fixes.exists() else {}
    stations = {s["id"]: s for s in network["stations"]}
    found = []
    for kind in ("lines", "stations"):
        have, want = len(network[kind]), expected.get(kind)
        if want is None:
            found.append(f"no expected number of {kind}")
        elif have != want:
            found.append(f"{have} {kind}, expected {want}")
    for name, count in Counter(s["name"] for s in stations.values()).items():
        if count > 1:
            points = [s for s in stations.values() if s["name"] == name]
            found.append(f"{name} occurs {count} times, {metres(points[0], points[1]):.0f} m apart")
    listed = sorted(stations.values(), key=lambda s: s["lat"])
    for i, a in enumerate(listed):
        for b in listed[i + 1:]:
            if b["lat"] - a["lat"] > 0.002:
                break
            if a["name"] != b["name"] and metres(a, b) < 120:
                found.append(f"{a['name']} and {b['name']} are only {metres(a, b):.0f} m apart")
    hops = defaultdict(set)
    for line in network["lines"]:
        color = line["color"]
        if len(color) != 7 or not color.startswith("#"):
            found.append(f"{line['id']}: colour {color}")
        lengths = []
        for path in line["paths"]:
            for name, count in Counter(path).items():
                if count > 1 and not (path[0] == path[-1] == name and count == 2):
                    found.append(f"{line['id']}: calls {count} times at {stations[name]['name']} in one path")
            for a, b in zip(path, path[1:]):
                lengths.append((metres(stations[a], stations[b]), a, b))
                hops[line["id"]].add(frozenset((a, b)))
        middle = sorted(lengths)[len(lengths) // 2][0]
        for length, a, b in lengths:
            if length > max(6 * middle, 9000) or length < 200:
                found.append(f"{line['id']}: {stations[a]['name']} to {stations[b]['name']} is {length:.0f} m")
        ends = Counter(s for hop in hops[line["id"]] for s in hop)
        tips = [stations[s]["name"] for s, n in ends.items() if n == 1]
        found.append(f"{line['id']}: {len(ends)} stations, ends {', '.join(sorted(tips)) or 'none, it is a ring'}")
    for code in ("en", "zh-Hans"):
        missing = [s["name"] for s in stations.values() if s["name"].isascii() is False and code not in s.get("names", {})]
        if missing:
            found.append(f"{len(missing)} names without {code}: {', '.join(missing[:8])}")
    print(city)
    for text in found:
        print("  " + text)


for name in sys.argv[1:] or sorted(p.stem for p in (ROOT.parent / "examples").glob("*.json")):
    if name != "tiny":
        check(name)
