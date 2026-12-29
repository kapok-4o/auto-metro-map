"""Builds example networks from OpenStreetMap route relations.

    python3 tools/osm.py vienna chengdu
    python3 tools/osm.py --water london vienna chengdu guangzhou newyork
    python3 tools/osm.py --water --output-dir tools/cache/water-test paris

Writes examples/<city>.json. Data © OpenStreetMap contributors, ODbL.

The raw answer is kept in tools/cache, delete it to fetch again. Corrections live
in tools/fixes/<city>.json and are applied on every run, each with its source:

    {"expected": {"lines": 5, "stations": 98, "source": "https://…"},
     "stations": [{"match": "Old", "near": [16.3, 48.2], "name": "New", "names": {"en": "New"}, "source": "https://…"},
                  {"match": "Twin", "near": [16.4, 48.2], "merge_into": "Old", "source": "https://…"},
                  {"add": true, "name": "Missing", "lon": 16.5, "lat": 48.3, "source": "https://…"}],
     "lines": [{"match": "U1", "name": "U1", "short": "U1", "color": "#e20613", "paths": [["A", "B"]], "source": "https://…"},
               {"match": "X", "drop": true, "source": "https://…"}],
     "links": [["A", "B"]],
     "attribution": "A credit the other sources ask for"}

`near` is only needed when a name occurs twice. `paths` and `links` use station
names, or [name, near] for a name that occurs twice.
"""

import argparse
import heapq
import json
import math
import re
import sys
import time
import urllib.parse
import urllib.request
from collections import Counter, defaultdict
from pathlib import Path

API = "https://overpass-api.de/api/interpreter"
# Where to look, as a box (south, west, north, east) or a point with a radius.
CITIES = json.loads((Path(__file__).parent / "cities.json").read_text(encoding="utf-8"))
ROUTES = '["route"~"^(subway|light_rail|monorail)$"]'
LANGUAGES = ("en", "zh-Hans", "ja", "de", "fr")
STOP_ROLES = ("stop", "stop_entry_only", "stop_exit_only")


ROOT = Path(__file__).parent


def fetch(city):
    cache = ROOT / "cache" / f"{city}.json"
    if cache.exists():
        return json.loads(cache.read_text(encoding="utf-8"))
    elements = download(city)
    cache.parent.mkdir(exist_ok=True)
    cache.write_text(json.dumps(elements, ensure_ascii=False), encoding="utf-8")
    return elements


def download(city):
    place = CITIES[city]
    area = ",".join(map(str, place["box"] if "box" in place else ["around:%d" % (place["km"] * 1000), *place["at"]]))
    query = f"[out:json][timeout:120];relation{place.get('filter', ROUTES)}({area});out body;node(r);out body;"
    return overpass(city, query)["elements"]


def overpass(city, query):
    request = urllib.request.Request(API, urllib.parse.urlencode({"data": query}).encode(), {"User-Agent": "auto-metro-map"})
    for wait in (0, 20, 60):
        time.sleep(wait)
        try:
            with urllib.request.urlopen(request, timeout=180) as reply:
                data = json.load(reply)
                if "remark" in data or "elements" not in data:
                    raise ValueError("incomplete response")
                return data
        except (OSError, ValueError) as error:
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
    network = {"name": CITIES[city]["name"], "attribution": "© OpenStreetMap contributors, ODbL",
               "stations": [s for s in stations if s["id"] in used], "lines": out}
    if "names" in CITIES[city]:
        network["names"] = CITIES[city]["names"]
    correct(network, ROOT / "fixes" / f"{city}.json")
    for s in network["stations"]:
        if "zh-Hans" in s.get("names", {}):
            s["names"]["zh-Hans"] = tidy(s["names"]["zh-Hans"], s["name"])
    target = ROOT.parent / "examples" / f"{city}.json"
    target.write_text(json.dumps(network, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")
    print(city, len(network["stations"]), "stations", len(network["lines"]), "lines:", " ".join(line["id"] for line in network["lines"]))


def tidy(name, local):
    """Wikidata calls every stop "X站". On a map that goes without saying."""
    if re.search("[\u4e00-\u9fff]", local):
        return name
    is_terminal = re.search("bahnhof|gare|station|estaci|stazione|вокзал", local, re.I)
    return re.sub("(地铁站|轻轨站|车站)$" if is_terminal else "(地铁站|轻轨站|火车站|车站|站)$", "", name) or name


def correct(network, path):
    """Applies the corrections of one city. Every one of them must still match."""
    if not path.exists():
        return
    fixes = json.loads(path.read_text(encoding="utf-8"))
    if "attribution" in fixes:
        network["attribution"] += ". " + fixes["attribution"]

    def find(name, near=None):
        found = [s for s in network["stations"] if s["name"] == name]
        if near:
            found.sort(key=lambda s: metres(s, {"lon": near[0], "lat": near[1]}))
        elif len(found) > 1:
            sys.exit(f"{path.name}: {name} occurs {len(found)} times, add `near`")
        if not found:
            sys.exit(f"{path.name}: no station called {name}")
        return found[0]

    renamed = []
    for fix in fixes.get("stations", []):
        if fix.get("add"):
            added = {"id": f"a{len(network['stations']) + 1}", **{k: fix[k] for k in ("name", "lon", "lat", "names") if k in fix}}
            network["stations"].append(added)
            continue
        station = find(fix["match"], fix.get("near"))
        if "merge_into" in fix:
            into = find(fix["merge_into"], fix.get("into_near"))["id"]
            for line in network["lines"]:
                line["paths"] = [[into if s == station["id"] else s for s in p] for p in line["paths"]]
                line["paths"] = [[s for i, s in enumerate(p) if i == 0 or p[i - 1] != s] for p in line["paths"]]
        elif fix.get("drop"):
            for line in network["lines"]:
                line["paths"] = [[s for s in p if s != station["id"]] for p in line["paths"]]
        else:
            renamed.append((station, fix))
            if fix.get("names"):
                station["names"] = {**station.get("names", {}), **fix["names"]}
            for key in ("lon", "lat"):
                station[key] = fix.get(key, station[key])
    for station, fix in renamed:
        station["name"] = fix.get("name", station["name"])
    def stop(name):
        return (find(*name) if isinstance(name, list) else find(name))["id"]

    for fix in fixes.get("lines", []):
        lines = [line for line in network["lines"] if line["id"] == fix["match"]]
        if not lines and not fix.get("paths"):
            sys.exit(f"{path.name}: no line {fix['match']}")
        line = lines[0] if lines else {"id": fix["match"], "name": fix["match"], "short": fix["match"], "color": "#808080", "paths": []}
        if fix.get("drop"):
            network["lines"].remove(line)
            continue
        if not lines:
            network["lines"].append(line)
        line.update({k: fix[k] for k in ("id", "name", "short", "color", "mode") if k in fix})
        if fix.get("paths"):
            line["paths"] = [[stop(n) for n in p] for p in fix["paths"]]
    network["links"] = [[stop(a), stop(b)] for a, b in fixes.get("links", [])]
    used = {s for line in network["lines"] for p in line["paths"] for s in p}
    network["stations"] = [s for s in network["stations"] if s["id"] in used]


# Only the named trunks near each network. Different local names may refer
# to successive reaches of a river.
RIVERS = {
    "london": ("51.32,-0.55,51.62,0.36", ("River Thames", "Thames")),
    "vienna": ("48.08,16.20,48.36,16.62", ("Donau", "Neue Donau", "Donaukanal")),
    "chengdu": ("30.30,103.80,30.90,104.30", ("锦江", "府河", "沙河")),
    "paris": ("48.65,2.12,49.00,2.55", ("La Seine", "Seine")),
    "berlin": ("52.37,13.08,52.65,13.75", ("Spree",)),
    "guangzhou": ("22.90,113.05,23.30,113.65", ("珠江", "珠江前航道", "珠江后航道", "前航道", "后航道")),
    "newyork": ("40.54,-74.11,40.93,-73.73", ("Hudson River", "East River", "Harlem River")),
    "tokyo": ("35.53,139.63,35.87,139.96", ("隅田川",)),
}


def water_ways(city):
    cache = ROOT / "cache" / f"water-{city}.json"
    if not cache.exists():
        box, names = RIVERS[city]
        if city == "newyork":
            names += ("West Channel", "Hell Gate")
        query = (f'[out:json][timeout:90];way["waterway"~"^(river|canal|tidal_channel)$"]'
                 f'["name"~"^({"|".join(names)})$"]({box});out geom;')
        data = overpass(city, query)
        if not data["elements"]:
            sys.exit(f"{city}: no waterways found")
        cache.parent.mkdir(exist_ok=True)
        cache.write_text(json.dumps(data, ensure_ascii=False), encoding="utf-8")
    return json.loads(cache.read_text(encoding="utf-8"))["elements"]


def trunk(ways):
    """Follow shared node ids, including joins in the middle of a way.
    Two distance sweeps select the main course over short island channels.
    Never bridge a gap between disconnected components.
    """
    graph = defaultdict(dict)
    points = {}
    for way in ways:
        nodes = way["nodes"]
        points.update(zip(nodes, way["geometry"]))
        for a, b in zip(nodes, nodes[1:]):
            graph[a][b] = graph[b][a] = metres(points[a], points[b])

    def farthest(start):
        distance = {start: 0}
        previous = {start: None}
        queue = [(0, start)]
        while queue:
            d, a = heapq.heappop(queue)
            if d > distance[a]:
                continue
            for b, length in graph[a].items():
                cost = d + length
                if cost < distance.get(b, math.inf):
                    previous[b] = a
                    distance[b] = cost
                    heapq.heappush(queue, (cost, b))
        end = max(distance, key=lambda n: (distance[n], n))
        return end, distance[end], previous

    remaining = set(graph)
    best, course = 0, []
    while remaining:
        start, _, component = farthest(min(remaining))
        remaining.difference_update(component)
        end, length, previous = farthest(start)
        if length > best:
            best, course = length, []
            while end is not None:
                course.append(points[end])
                end = previous[end]
    return course


def simplify(course, stations, tolerance):
    """Keep bends larger than tolerance (metres) and all station banks."""
    k = 111_320 * math.cos(math.radians(course[0]["lat"]))

    def project(p):
        return p["lon"] * k, p["lat"] * 110_574

    points = list(map(project, course))
    stops = list(map(project, stations))

    def crosses(a, b, x, y):
        return (a[1] > y) != (b[1] > y) and x < a[0] + (y - a[1]) * (b[0] - a[0]) / (b[1] - a[1])

    def changes_bank(i, j):
        a, b = points[i], points[j]
        for x, y in stops:
            if (min(a[0], b[0]) - tolerance <= x <= max(a[0], b[0]) + tolerance and
                    min(a[1], b[1]) - tolerance <= y <= max(a[1], b[1]) + tolerance):
                if sum(crosses(points[m], points[m+1], x, y) for m in range(i, j)) % 2 != crosses(a, b, x, y):
                    return True
        return False

    keep = [0]
    todo = [(0, len(points)-1)]
    while todo:
        i, j = todo.pop()
        if j == i+1:
            keep.append(j)
            continue
        x, y = points[i]
        dx, dy = points[j][0]-x, points[j][1]-y

        def error(m):
            u, v = points[m][0]-x, points[m][1]-y
            t = max(0, min(1, (u*dx + v*dy) / max(1e-12, dx*dx + dy*dy)))
            return math.hypot(u-t*dx, v-t*dy)

        split = max(range(i+1, j), key=error)
        if error(split) > tolerance or changes_bank(i, j):
            todo.extend(((split, j), (i, split)))
        else:
            keep.append(j)
    return [[course[i]["lon"], course[i]["lat"]] for i in keep]


def add_water(city, output):
    source = ROOT.parent / "examples" / f"{city}.json"
    network = json.loads(source.read_text(encoding="utf-8"))
    ways = sorted(water_ways(city), key=lambda w: w["id"])
    water = []
    for name in RIVERS[city][1]:
        # Follow the Manhattan side of Roosevelt Island. These two
        # tidal reaches join the three pieces called East River in OSM.
        names = (name, "West Channel", "Hell Gate") if name == "East River" else (name,)
        group = [w for w in ways if w["tags"]["name"] in names]
        if not group:
            continue
        course = trunk(group)
        if len(course) < 2 or metres(course[0], course[-1]) < 2000:
            continue
        language = {}
        for code in LANGUAGES:
            key = "name:" + code
            variants = Counter(w["tags"][key] for w in group if key in w["tags"])
            if code == "zh-Hans" and not variants:
                variants = Counter(w["tags"]["name:zh"] for w in group if "name:zh" in w["tags"])
            if variants:
                language[code] = variants.most_common(1)[0][0]
        points = simplify(course, network["stations"], 45)
        if len(points) > 300:
            sys.exit(f"{city}: check simplification of {name}")
        water.append(dict(name=name, names=language, kind="river", points=points))
        print(city, name, len(course), "nodes,", len(points), "points")
    if not water:
        sys.exit(f"{city}: no continuous river")
    network["water"] = water
    credit = "© OpenStreetMap contributors, ODbL"
    if credit not in network.get("attribution", ""):
        network["attribution"] = (network.get("attribution", "") + ". " + credit).lstrip(". ")
    if output.resolve() == (ROOT / "cache").resolve():
        sys.exit("Choose a subdirectory to avoid overwriting the route cache")
    output.mkdir(exist_ok=True, parents=True)
    (output / source.name).write_text(json.dumps(network, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--water", action="store_true", help="add water to an existing example without rebuilding routes")
    parser.add_argument("--output-dir", type=Path, help="write water examples here instead of examples/")
    parser.add_argument("cities", nargs="+", choices=sorted(CITIES.keys() | RIVERS.keys()))
    args = parser.parse_args()
    if args.output_dir and not args.water:
        parser.error("--output-dir requires --water")
    for index, name in enumerate(args.cities):
        if index:
            time.sleep(3)
        if args.water:
            if name not in RIVERS:
                parser.error(f"no water selection for {name}")
            add_water(name, args.output_dir or ROOT.parent / "examples")
        else:
            if name not in CITIES:
                parser.error(f"no route selection for {name}")
            build(name)
