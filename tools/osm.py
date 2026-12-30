"""Builds networks from OpenStreetMap route relations.

    python3 tools/osm.py --overpass saved.json --name "My City" > network.json

Offline conversion reads a saved Overpass response with route relations and
their stop nodes in `elements`. It writes only the network JSON to stdout.
Subway, light rail, tram, monorail and train routes are supported.

To rebuild the preset examples:

    python3 tools/osm.py vienna chengdu
    python3 tools/osm.py --water london vienna chengdu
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

`near` disambiguates a station, and `into_near` disambiguates a merge target.
`paths` and `links` use station names or [name, near]. They follow merges and
cannot reference dropped stations. Both ends of a link must remain on a line.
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
from functools import lru_cache
from pathlib import Path

API = "https://overpass-api.de/api/interpreter"
ROUTES = '["route"~"^(subway|light_rail|monorail)$"]'
MODES = {"subway": "metro", "light_rail": "tram", "tram": "tram", "monorail": "monorail", "train": "rail"}
LANGUAGES = ("en", "zh-Hans", "ja", "de", "fr")
STOP_ROLES = ("stop", "stop_entry_only", "stop_exit_only")


ROOT = Path(__file__).parent


@lru_cache(maxsize=1)
def cities():
    """Where to look, as a box (south, west, north, east) or a point with a radius."""
    return json.loads((ROOT / "cities.json").read_text(encoding="utf-8"))


def fetch(city):
    cache = ROOT / "cache" / f"{city}.json"
    if cache.exists():
        return json.loads(cache.read_text(encoding="utf-8"))
    elements = download(city)
    cache.parent.mkdir(exist_ok=True)
    cache.write_text(json.dumps(elements, ensure_ascii=False), encoding="utf-8")
    return elements


def download(city):
    place = cities()[city]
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
    place = cities()[city]
    network = route_network(fetch(city), place["name"], preset=True)
    if "names" in place:
        network["names"] = place["names"]
    correct(network, ROOT / "fixes" / f"{city}.json")
    tidy_names(network)
    target = ROOT.parent / "examples" / f"{city}.json"
    target.write_text(json.dumps(network, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")
    print(city, len(network["stations"]), "stations", len(network["lines"]), "lines:", " ".join(line["id"] for line in network["lines"]))


def from_overpass(data, name):
    """Convert a saved Overpass response without fetching data or applying city fixes."""
    if not isinstance(data, dict):
        raise ValueError("expected an Overpass object with elements")
    if "remark" in data:
        raise ValueError(f"Overpass remark: {data['remark']}")
    if not isinstance(data.get("elements"), list):
        raise ValueError("expected an elements array")
    network = route_network(data["elements"], name)
    if not network["lines"]:
        raise ValueError("no supported route with at least two named stops")
    tidy_names(network)
    return network


def stop_nodes(relation, nodes, *, preset):
    members = relation.get("members")
    if not isinstance(members, list):
        raise ValueError(f"relation {relation['id']}: expected members array")
    for i, member in enumerate(members):
        if not isinstance(member, dict):
            raise ValueError(f"relation {relation['id']}: invalid member {i}")
        if member.get("type") != "node" or member.get("role") not in STOP_ROLES:
            continue
        ref = member.get("ref")
        if type(ref) is not int:
            raise ValueError(f"relation {relation['id']}: invalid node ref at member {i}")
        node = nodes.get(ref)
        if node is None:
            if preset:
                continue
            raise ValueError(f"relation {relation['id']}: missing stop node {ref} at member {i}")
        tags = node.get("tags", {})
        if not isinstance(tags.get("name"), str) or not tags["name"].strip():
            continue
        for key, limit in (("lon", 180), ("lat", 90)):
            value = node.get(key)
            if type(value) not in (float, int) or not -limit <= value <= limit:
                raise ValueError(f"relation {relation['id']}: node {ref} has invalid {key}")
        yield node


def route_network(elements, name, *, preset=False):
    """Group nearby stops and keep services that contribute distinct track."""
    nodes, routes = {}, []
    for i, e in enumerate(elements):
        if not isinstance(e, dict) or "type" not in e or type(e.get("id")) is not int:
            raise ValueError(f"elements[{i}]: expected type and numeric id")
        if not isinstance(e.get("tags", {}), dict):
            raise ValueError(f"elements[{i}]: invalid tags")
        if e["type"] == "node":
            nodes[e["id"]] = e
        elif e["type"] == "relation":
            routes.append(e)
    stations, by_name = [], defaultdict(list)

    def station(node):
        """Stops with the same name within 400 m are one station."""
        tags = node["tags"]
        name = tags["name"].strip()
        names = {}
        for language in LANGUAGES:
            translation = tags.get("name:" + language)
            if isinstance(translation, str) and translation and translation != name:
                names[language] = translation
        point = (node["lon"], node["lat"])
        for s in by_name[name]:
            if metres(s, node) < 400:
                s["points"].append(point)
                if not preset:
                    for language, translation in names.items():
                        s["names"].setdefault(language, translation)
                return s
        s = {"id": f"s{len(stations) + 1}", "name": name, "lon": node["lon"], "lat": node["lat"],
             "points": [point], "names": names}
        stations.append(s)
        by_name[name].append(s)
        return s

    lines = {}
    for r in sorted(routes, key=lambda r: r["id"]):
        tags = r.get("tags", {})
        key = tags.get("ref") or tags.get("name")
        if not isinstance(key, str) or not key.strip():
            continue
        # Presets already select routes in the query and assign modes in fixes.
        mode = None
        if not preset:
            kind = tags.get("route")
            if tags.get("type", "route") != "route" or not isinstance(kind, str) or kind not in MODES:
                continue
            mode = MODES[kind]
        if "disused" in tags or tags.get("state") in ("proposed", "construction") or tags.get("opening_date"):
            continue
        path = []
        for n in stop_nodes(r, nodes, preset=preset):
            s = station(n)
            if not path or path[-1] != s["id"]:
                path.append(s["id"])
        if len(path) < 2:
            continue
        line = lines.setdefault((key, mode), {"id": key, "name": key, "short": key, "colors": Counter(), "paths": []})
        if mode:
            line["mode"] = mode
        color = tags.get("colour")
        if isinstance(color, str) and re.fullmatch("#[0-9a-fA-F]{6}", color):
            line["colors"][color] += 1
        line["paths"].append(path)

    fallback = ["#d7263d", "#1b998b", "#2e86ab", "#f46036", "#5b3f8c", "#e2a400", "#3a7d44", "#8c5e3c"]
    out = []
    line_ids = set()
    for i, line in enumerate(sorted(lines.values(), key=lambda l: l["id"])):
        # Distinct modes can share a badge. Only disambiguate the internal id.
        while line["id"] in line_ids:
            line["id"] = f"{line['mode']}:{line['id']}"
        line_ids.add(line["id"])
        paths, known = [], set()
        for p in sorted(line.pop("paths"), key=len, reverse=True):
            hops = {frozenset(h) for h in zip(p, p[1:])}
            if not hops <= known:
                paths.append(p)
                known.update(hops)
        colors = line.pop("colors")
        color = colors.most_common(1)[0][0] if colors else fallback[i % len(fallback)]
        out.append({**line, "color": color, "paths": paths})
    used = {s for line in out for p in line["paths"] for s in p}
    for s in stations:
        points = s.pop("points")
        s["lon"] = round(sum(p[0] for p in points) / len(points), 5)
        s["lat"] = round(sum(p[1] for p in points) / len(points), 5)
        if not s["names"]:
            del s["names"]
    return {"name": name, "attribution": "© OpenStreetMap contributors, ODbL",
            "stations": [s for s in stations if s["id"] in used], "lines": out}


def tidy_names(network):
    for s in network["stations"]:
        if "zh-Hans" in s.get("names", {}):
            s["names"]["zh-Hans"] = tidy(s["names"]["zh-Hans"], s["name"])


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

    def fail(where, message):
        sys.exit(f"{path.name}: {where}: {message}")

    # Keep the original names available for matching, including merged and
    # dropped stops. Only the final IDs may appear in paths and walking links.
    stations = [s.copy() for s in network["stations"]]
    final_ids = {}
    for i, station in enumerate(stations):
        sid = station["id"]
        if sid in final_ids:
            fail(f"network.stations[{i}].id", f"duplicate station id {sid}")
        final_ids[sid] = sid

    def find(name, where, near=None):
        found = [s for s in stations if s["name"] == name]
        if not found:
            fail(where, f"no station called {name}")
        if len(found) > 1:
            if near is None:
                field = "into_near" if where.endswith(".merge_into") else "near"
                fail(where, f"ambiguous station {name} occurs {len(found)} times, add `{field}`")
            if not isinstance(near, list) or len(near) != 2 or not all(type(n) in (int, float) for n in near):
                fail(where, f"expected [lon, lat] to disambiguate {name}")
            point = {"lon": near[0], "lat": near[1]}
            found.sort(key=lambda s: metres(s, point))
            if math.isclose(metres(found[0], point), metres(found[1], point)):
                fail(where, f"ambiguous station {name} near {near}")
        return found[0]

    renamed = []
    for i, fix in enumerate(fixes.get("stations", [])):
        where = f"stations[{i}]"
        if fix.get("add"):
            # Some sources supply their own IDs. Keep the preset numbering.
            sid = f"a{len(stations) + 1}"
            if sid in final_ids:
                fail(where, f"duplicate station id {sid}")
            final_ids[sid] = sid
            stations.append({"id": sid, **{k: fix[k] for k in ("name", "lon", "lat", "names") if k in fix}})
            continue
        station = find(fix["match"], where + ".match", fix.get("near"))
        sid = station["id"]
        if final_ids[sid] is None:
            fail(where + ".match", f"dropped station {station['name']}")
        if "merge_into" in fix or fix.get("drop"):
            if final_ids[sid] != sid:
                fail(where + ".match", f"{station['name']} already merged")
            into = None
            if "merge_into" in fix:
                target = find(fix["merge_into"], where + ".merge_into", fix.get("into_near"))
                into = final_ids[target["id"]]
                if into is None:
                    fail(where + ".merge_into", f"dropped station {target['name']}")
                if into == sid:
                    fail(where + ".merge_into", f"cyclic merge of {station['name']}")
            for original, current in final_ids.items():
                if current == sid:
                    final_ids[original] = into
        else:
            renamed.append((station, fix))
            if fix.get("names"):
                station["names"] = {**station.get("names", {}), **fix["names"]}
            for key in ("lon", "lat"):
                station[key] = fix.get(key, station[key])
    for station, fix in renamed:
        station["name"] = fix.get("name", station["name"])

    def stop(ref, where):
        if isinstance(ref, list) and len(ref) != 2:
            fail(where, "expected [name, near]")
        name, near = ref if isinstance(ref, list) else (ref, None)
        sid = final_ids[find(name, where, near)["id"]]
        if sid is None:
            fail(where, f"dropped station {name}")
        return sid

    def compact(ids):
        result = []
        for sid in ids:
            if sid is not None and (not result or result[-1] != sid):
                result.append(sid)
        return result

    lines = [line.copy() for line in network["lines"]]
    by_id = {}
    for i, line in enumerate(lines):
        if line["id"] in by_id:
            fail(f"network.lines[{i}].id", f"duplicate line id {line['id']}")
        by_id[line["id"]] = line
        line["paths"] = [compact(final_ids[s] for s in p) for p in line["paths"]]

    for i, fix in enumerate(fixes.get("lines", [])):
        where = f"lines[{i}]"
        match = fix["match"]
        line = by_id.pop(match, None)
        new_line = line is None
        if new_line:
            if fix.get("drop") or not fix.get("paths"):
                fail(where + ".match", f"no line {match}")
            line = {"id": match, "name": match, "short": match, "color": "#808080", "paths": []}
            lines.append(line)
        if fix.get("drop"):
            lines.remove(line)
            continue
        line.update({k: fix[k] for k in ("id", "name", "short", "color", "mode") if k in fix})
        if line["id"] in by_id:
            fail(where + ".id", f"duplicate line id {line['id']}")
        by_id[line["id"]] = line
        if fix.get("paths"):
            line["paths"] = [
                compact(stop(ref, f"{where}.paths[{j}][{k}]") for k, ref in enumerate(p))
                for j, p in enumerate(fix["paths"])
            ]
            if new_line and not any(len(p) >= 2 for p in line["paths"]):
                fail(where + ".paths", f"new line {match} needs a path connecting two stations")

    used = {s for line in lines for p in line["paths"] for s in p}
    links = []
    for i, pair in enumerate(fixes.get("links", [])):
        if not isinstance(pair, list) or len(pair) != 2:
            fail(f"links[{i}]", "expected two stations")
        link = []
        for j, ref in enumerate(pair):
            where = f"links[{i}][{j}]"
            sid = stop(ref, where)
            if sid not in used:
                fail(where, f"station {ref} ({sid}) is not on any line")
            link.append(sid)
        if link[0] != link[1]:
            links.append(link)

    if "attribution" in fixes:
        network["attribution"] += ". " + fixes["attribution"]
    network["stations"] = [s for s in stations if s["id"] in used]
    network["lines"] = lines
    network["links"] = links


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


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--overpass", type=Path, metavar="FILE", help="convert a saved Overpass response to stdout offline")
    parser.add_argument("--name", help="network name for --overpass")
    parser.add_argument("--water", action="store_true", help="add water to an existing example without rebuilding routes")
    parser.add_argument("--output-dir", type=Path, help="write water examples here instead of examples/")
    parser.add_argument("cities", nargs="*", help="preset cities to rebuild")
    args = parser.parse_args(argv)
    if args.overpass:
        if args.cities or args.water or args.output_dir:
            parser.error("--overpass cannot be combined with cities, --water or --output-dir")
        if not args.name or not args.name.strip():
            parser.error("--overpass requires --name")
        try:
            data = json.loads(args.overpass.read_text(encoding="utf-8"))
            network = from_overpass(data, args.name)
        except (OSError, ValueError) as error:
            parser.error(f"{args.overpass}: {error}")
        print(json.dumps(network, ensure_ascii=False, indent=1))
        return
    if args.name is not None:
        parser.error("--name requires --overpass")
    if not args.cities:
        parser.error("provide a preset city or --overpass FILE --name NAME")
    if args.output_dir and not args.water:
        parser.error("--output-dir requires --water")
    choices = RIVERS if args.water else cities()
    for name in args.cities:
        if name not in choices:
            parser.error(f"no {'water' if args.water else 'route'} selection for {name}")
    for index, name in enumerate(args.cities):
        if index:
            time.sleep(3)
        if args.water:
            add_water(name, args.output_dir or ROOT.parent / "examples")
        else:
            build(name)


if __name__ == "__main__":
    main()
