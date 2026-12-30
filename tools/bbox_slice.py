"""Keep consecutive calls inside an inclusive longitude/latitude box.

    python3 -B tools/bbox_slice.py city.json --bbox -1 50 1 52 -o centre.json

Use west > east to cross the date line. This example keeps B -> C -> A
across the start of a loop. X is outside the box.

    python3 -B tools/bbox_slice.py - --bbox 170 -10 -170 10 <<'JSON'
{"name":"Islands","stations":[
  {"id":"A","name":"Bay","lon":170,"lat":0},
  {"id":"X","name":"West","lon":165,"lat":1},
  {"id":"B","name":"Port","lon":-175,"lat":2},
  {"id":"C","name":"East","lon":179,"lat":1}],
 "lines":[{"id":"R","name":"Ring","color":"#009988","paths":[["A","X","B","C","A"]]}]}
JSON

Write a Network to stdout or create a new file with -o. Keep stations
served by the remaining paths and walks between those stations. Preserve
attribution and all water geometry, even outside the box. Exit nonzero
if no track connects two distinct stations.

bbox_slice describes the latest cut. Its sources map each line ID to the
original path_index and start_index for each output path in order (both
zero-based). discarded lists runs with just one distinct station, even
if another path still serves it.
"""

import argparse
import json
import re
import sys
from pathlib import Path

if __package__:
    from . import geojson_out as geo
    from .merge_nets import _records, _stations, _water
    from .shrink_case import read_json
else:
    import geojson_out as geo
    from merge_nets import _records, _stations, _water
    from shrink_case import read_json


def _runs(path, inside):
    """Return (source start, stops) for each maximal in-box run."""
    runs = []
    for i, stop in enumerate(path):
        if stop not in inside:
            continue
        if i == 0 or path[i - 1] not in inside:
            runs.append((i, []))
        runs[-1][1].append(stop)

    # A split loop lists the same call twice at the seam. Join before
    # deciding which runs are singletons. Leave an intact loop closed.
    if len(runs) > 1 and path[0] == path[-1] and path[0] in inside:
        start, tail = runs.pop()
        if len(tail) > 1:
            runs[0] = (start, tail[:-1] + runs[0][1])
    return runs


def _slice_line(line, field, stations, inside):
    geo.text(line.get("name"), field + ".name")
    if "short" in line:
        geo.text(line["short"], field + ".short")
    if not re.fullmatch(r"#[0-9a-fA-F]{6}", geo.text(line.get("color"), field + ".color")):
        raise ValueError(f"{field}.color: expected #RRGGBB")
    if line.get("mode", "metro") not in ("metro", "rail", "tram", "monorail"):
        raise ValueError(f"{field}.mode: unsupported transport mode")

    paths = []
    origins = []
    discarded = []
    for i, path in enumerate(geo.array(line.get("paths"), field + ".paths")):
        geo.resolve(path, f"{field}.paths[{i}]", stations)
        for start, run in _runs(path, inside):
            origin = {"path_index": i, "start_index": start}
            if len(set(run)) == 1:
                discarded.append({"line_id": line["id"], **origin, "station_id": run[0]})
            else:
                paths.append(run)
                origins.append(origin)
    return paths, origins, discarded


def slice_network(network, west, south, east, north):
    """Build a drawable Network without changing the source or joining branches."""
    geo.coordinate(west, "west", 180)
    geo.coordinate(east, "east", 180)
    geo.coordinate(south, "south", 90)
    geo.coordinate(north, "north", 90)
    if south > north:
        raise ValueError("south must not exceed north")
    if not isinstance(network, dict):
        raise ValueError("expected a Network object")
    geo.titles(network)
    if "attribution" in network:
        geo.text(network["attribution"], "attribution")
    _water(network, "network")
    stations = _stations(network, "network")
    inside = set()
    for key, (_, station) in stations.items():
        lon = station["lon"]
        in_lon = west <= lon <= east if west <= east else (lon >= west or lon <= east)
        if in_lon and south <= station["lat"] <= north:
            inside.add(key)

    lines = []
    sources = {}
    discarded = []
    for field, line in _records(network, "network", "lines"):
        paths, origins, dropped = _slice_line(line, field, stations, inside)
        discarded.extend(dropped)
        if paths:
            lines.append({**line, "paths": paths})
            sources[line["id"]] = origins

    served = {stop for line in lines for path in line["paths"] for stop in path}
    links = []
    for i, link in enumerate(geo.array(network.get("links", []), "links")):
        geo.resolve(link, f"links[{i}]", stations)
        if len(link) != 2:
            raise ValueError(f"links[{i}]: expected a pair of station IDs")
        if link[0] in served and link[1] in served:
            links.append(link)
    if not lines:
        raise ValueError("no track between distinct stations in the box. "
                         f"Discarded runs: {json.dumps(discarded, ensure_ascii=False)}")

    result = {
        **network,
        "stations": [s for s in network["stations"] if s["id"] in served],
        "lines": lines,
        "bbox_slice": {
            "bbox": [west, south, east, north],
            "water": "unchanged",
            "sources": sources,
            "discarded": discarded,
        },
    }
    if "links" in network:
        result["links"] = links
    return result


def main(argv=None):
    cli = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    cli.add_argument("network", type=Path, help="UTF-8 Network JSON file, or - for stdin")
    cli.add_argument("--bbox", type=float, nargs=4, required=True,
                     metavar=("WEST", "SOUTH", "EAST", "NORTH"), help="inclusive bounds in degrees")
    cli.add_argument("-o", "--output", type=Path, help="create a new Network JSON file (default: stdout)")
    args = cli.parse_args(argv)
    try:
        data = sys.stdin.buffer.read() if args.network == Path("-") else args.network.read_bytes()
        result = slice_network(read_json(data.decode("utf-8-sig")), *args.bbox)
        output = (json.dumps(result, allow_nan=False, ensure_ascii=False, indent=2) + "\n").encode("utf-8")
        if args.output is None:
            sys.stdout.buffer.write(output)
        else:
            with args.output.open("xb") as stream:
                stream.write(output)
    except (OSError, ValueError, RecursionError) as error:
        cli.error(str(error))


if __name__ == "__main__":
    main()
