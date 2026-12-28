"""Builds example networks from OpenStreetMap route relations.

    python3 tools/osm.py vienna chengdu

Writes examples/<city>.json. Data © OpenStreetMap contributors, ODbL.
"""

import json
import math
import sys
import time
import urllib.parse
import urllib.request
from collections import Counter, defaultdict
from pathlib import Path

API = "https://overpass-api.de/api/interpreter"
CITIES = {
    # name: (south, west, north, east), filters on the route relations
    "vienna": ((48.10, 16.18, 48.32, 16.58), '["route"="subway"]'),
    "chengdu": ((30.30, 103.65, 30.95, 104.55), '["route"="subway"]'),
    "london": ((51.35, -0.65, 51.73, 0.30), '["route"="subway"]'),
    "guangzhou": ((22.55, 112.85, 23.65, 113.95), '["route"="subway"]["network"~"广州|佛山"]'),
    "berlin": ((52.35, 13.05, 52.70, 13.80), '["route"="subway"]'),
    "tokyo": ((35.50, 139.40, 35.95, 140.10), '["route"="subway"]["ref"~"^[A-Z]$"]["operator"~"東京地下鉄|東京都交通局"]'),
    "paris": ((48.75, 2.15, 48.99, 2.55), '["route"="subway"]["ref"!="Orlyval"]'),
}
LANGUAGES = ("en", "zh-Hans", "ja", "de", "fr")
STOP_ROLES = ("stop", "stop_entry_only", "stop_exit_only")


def fetch(city):
    (s, w, n, e), route = CITIES[city]
    query = f"[out:json][timeout:120];relation{route}({s},{w},{n},{e});out body;node(r);out body;"
    request = urllib.request.Request(API, urllib.parse.urlencode({"data": query}).encode(), {"User-Agent": "auto-metro-map"})
    for wait in (0, 20, 60):
        time.sleep(wait)
        try:
            with urllib.request.urlopen(request, timeout=180) as reply:
                return json.load(reply)["elements"]
        except OSError as error:
            print(city, error, file=sys.stderr)
    sys.exit(f"{city}: no answer from Overpass")


def metres(a, b):
    k = math.cos(math.radians(a["lat"])) * 111_320
    return math.hypot((a["lon"] - b["lon"]) * k, (a["lat"] - b["lat"]) * 110_574)


def build(city):
    elements = fetch(city)
    nodes = {e["id"]: e for e in elements if e["type"] == "node"}
    routes = [e for e in elements if e["type"] == "relation" and e["tags"].get("ref") or e["type"] == "relation" and e["tags"].get("name")]
    stations, by_name = [], defaultdict(list)

    def station(node):
        """Stops with the same name within 400 m are one station."""
        name = node["tags"].get("name", "").strip()
        for s in by_name[name]:
            if metres(s, node) < 400:
                s["points"].append((node["lon"], node["lat"]))
                return s
        s = {"id": f"s{len(stations) + 1}", "name": name, "lon": node["lon"], "lat": node["lat"], "points": [(node["lon"], node["lat"])],
             "names": {k: node["tags"][f"name:{k}"] for k in LANGUAGES if node["tags"].get(f"name:{k}", name) != name}}
        stations.append(s)
        by_name[name].append(s)
        return s

    lines = {}
    for r in sorted(routes, key=lambda r: r["id"]):
        tags = r["tags"]
        if "disused" in tags or tags.get("state") in ("proposed", "construction") or tags.get("opening_date"):
            continue
        stops = [nodes[m["ref"]] for m in r["members"] if m["type"] == "node" and m["role"] in STOP_ROLES and m["ref"] in nodes]
        stops = [n for n in stops if n.get("tags", {}).get("name")]
        path = []
        for n in stops:
            s = station(n)
            if not path or path[-1] != s["id"]:
                path.append(s["id"])
        if len(path) < 2:
            continue
        key = tags.get("ref") or tags["name"]
        line = lines.setdefault(key, {"id": key, "name": key, "short": key, "colors": Counter(), "paths": []})
        if tags.get("colour"):
            line["colors"][tags["colour"]] += 1
        line["paths"].append(path)

    fallback = ["#d7263d", "#1b998b", "#2e86ab", "#f46036", "#5b3f8c", "#e2a400", "#3a7d44", "#8c5e3c"]
    out = []
    for i, line in enumerate(sorted(lines.values(), key=lambda l: l["id"])):
        paths = []
        for p in sorted(line.pop("paths"), key=len, reverse=True):
            hops = {frozenset(h) for h in zip(p, p[1:])}
            known = {frozenset(h) for q in paths for h in zip(q, q[1:])}
            if not hops <= known:
                paths.append(p)
        colors = line.pop("colors")
        color = colors.most_common(1)[0][0] if colors else fallback[i % len(fallback)]
        out.append({**line, "color": color if color.startswith("#") else fallback[i % len(fallback)], "paths": paths})
    used = {s for line in out for p in line["paths"] for s in p}
    for s in stations:
        points = s.pop("points")
        s["lon"] = round(sum(p[0] for p in points) / len(points), 5)
        s["lat"] = round(sum(p[1] for p in points) / len(points), 5)
        if not s["names"]:
            del s["names"]
    network = {"name": city.title(), "attribution": "© OpenStreetMap contributors, ODbL",
               "stations": [s for s in stations if s["id"] in used], "lines": out}
    target = Path(__file__).parent.parent / "examples" / f"{city}.json"
    target.write_text(json.dumps(network, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")
    print(city, len(network["stations"]), "stations", len(out), "lines:", " ".join(line["id"] for line in out))


for name in sys.argv[1:] or CITIES:
    build(name)
    time.sleep(3)
