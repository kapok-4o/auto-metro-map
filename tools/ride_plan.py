"""Plan one trip by station ID, minimizing boardings, then walking links,
then stops ridden (one per adjacent pair of calls). Times are ignored.

Each path is a separate two-way service, even within one line. Walking is
allowed only along links, in either direction. Ties keep the first optimum
found while visiting neighbors in input order. Path and stop indices start
at zero. On a loop the closing call shares index zero with the first call.

Valid queries exit with 0. A same_station trip has zero cost. An unreachable
trip has null cost. Invalid input exits with 2.

Example trip from A to C with a change between branches of line R at B

    python3 -B tools/ride_plan.py - A C --json <<'JSON'
    {"name":"Mini","stations":[
      {"id":"A","name":"Park","lat":0,"lon":0},
      {"id":"B","name":"Market","lat":0,"lon":1},
      {"id":"C","name":"Port","lat":1,"lon":1}],
     "lines":[{"id":"R","name":"Red","color":"#ff0000",
               "paths":[["A","B"],["B","C"]]}]}
JSON
"""

import argparse
import heapq
import json
import sys
from itertools import count, pairwise
from typing import NamedTuple

if __package__:
    from .rider_page import _validate_network
else:
    from rider_page import _validate_network


class Call(NamedTuple):
    line: str
    path: int
    index: int
    station: str


def _graph(network):
    # A station ID means off the train. Only boarding can enter a service
    # from there, even if the last ride had the same line ID.
    graph = {station["id"]: [] for station in network["stations"]}
    for line in network["lines"]:
        for path_index, path in enumerate(line["paths"]):
            if len(path) < 2:
                continue
            loop = path[0] == path[-1]
            stops = path[:-1] if loop else path
            calls = [Call(line["id"], path_index, i, stop) for i, stop in enumerate(stops)]
            for call in calls:
                graph[call.station].append((call, (1, 0, 0)))
                graph[call] = [(call.station, (0, 0, 0))]
            if loop and len(calls) > 2:
                calls.append(calls[0])
            for a, b in pairwise(calls):
                graph[a].append((b, (0, 0, 1)))
                graph[b].append((a, (0, 0, 1)))

    for a, b in network["links"]:
        graph[a].append((b, (0, 1, 0)))
        graph[b].append((a, (0, 1, 0)))
    return graph


def _shortest_path(graph, origin, destination):
    """Dijkstra with lexicographic costs. Break heap ties by insertion order."""
    serial = count()
    best = {origin: (0, 0, 0)}
    previous = {}
    queue = [(best[origin], next(serial), origin)]
    while queue:
        cost, _, state = heapq.heappop(queue)
        if cost != best[state]:
            continue
        if state == destination:
            states = [state]
            while states[-1] != origin:
                states.append(previous[states[-1]])
            states.reverse()
            return cost, states
        boardings, walks, stops = cost
        for neighbor, (board, walk, ride) in graph[state]:
            candidate = (boardings + board, walks + walk, stops + ride)
            if neighbor in best and best[neighbor] <= candidate:
                continue
            best[neighbor] = candidate
            previous[neighbor] = state
            heapq.heappush(queue, (candidate, next(serial), neighbor))
    return None, []


def _steps(states):
    steps = []
    for a, b in pairwise(states):
        if isinstance(b, Call):
            if isinstance(a, str):
                steps.append({
                    "kind": "ride", "line": b.line, "path": b.path,
                    "from": a, "stops": [], "stop_indices": [],
                })
            steps[-1]["stops"].append(b.station)
            steps[-1]["stop_indices"].append(b.index)
        elif isinstance(a, Call):
            steps[-1]["to"] = b
        else:
            steps.append({"kind": "walk", "from": a, "to": b})
    return steps


def plan(network, origin, destination):
    """Return a trip with inclusive ride stops, or null cost if unreachable."""
    # The rider page's set lookup and finite-number check can fail before
    # validation reports a malformed mode or an oversized coordinate.
    try:
        validated = _validate_network(network)
    except TypeError as error:
        raise ValueError("invalid network: line mode must be a string") from error
    except OverflowError as error:
        raise ValueError("invalid network: station coordinate out of range") from error
    graph = _graph(validated)
    for station in (origin, destination):
        if not isinstance(station, str) or station not in graph:
            raise ValueError(f"unknown station ID {station!r}")
    cost, states = _shortest_path(graph, origin, destination)
    status = "same_station" if origin == destination else "ok"
    if cost is None:
        status = "unreachable"
    return {
        "from": origin, "to": destination, "status": status,
        "cost": None if cost is None else dict(zip(("boardings", "walks", "stops"), cost)),
        "steps": _steps(states),
        "note": "Travel and waiting times are ignored.",
    }


def format_text(report, network):
    stations = {s["id"]: s["name"] for s in network["stations"]}
    lines = {line["id"]: line["name"] for line in network["lines"]}

    def label(names, key):
        return repr(key) if names[key] == key else f"{names[key]!r} ({key!r})"

    def station(key):
        return label(stations, key)

    rows = [f"{station(report['from'])} to {station(report['to'])}", report["note"]]
    if report["status"] == "unreachable":
        rows.append("Unreachable.")
        return "\n".join(rows)
    cost = report["cost"]
    rows.append(
        f"Boardings: {cost['boardings']}  Transfers: {max(0, cost['boardings'] - 1)}  "
        f"Walking links: {cost['walks']}  Stops ridden: {cost['stops']}"
    )
    if report["status"] == "same_station":
        rows.append("Already at the destination.")
    for step in report["steps"]:
        start, end = station(step["from"]), station(step["to"])
        if step["kind"] == "walk":
            rows.append(f"Walk from {start} to {end}.")
        else:
            service = f"{label(lines, step['line'])} path[{step['path']}]"
            intermediate = ", ".join(map(station, step["stops"][1:-1]))
            via = f" via {intermediate}" if intermediate else ""
            rows.append(f"Board {service} at {start}{via} and alight at {end}.")
    return "\n".join(rows)


def main(argv=None):
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument("network", help="Network JSON file, or - for standard input")
    parser.add_argument("origin", help="starting station ID")
    parser.add_argument("destination", help="destination station ID")
    parser.add_argument("--json", action="store_true", help="print JSON instead of directions")
    args = parser.parse_args(argv)
    try:
        if args.network == "-":
            network = json.loads(sys.stdin.read().removeprefix("\ufeff"))
        else:
            with open(args.network, encoding="utf-8-sig") as stream:
                network = json.load(stream)
        report = plan(network, args.origin, args.destination)
    except (OSError, ValueError) as error:
        parser.error(str(error))
    if args.json:
        print(json.dumps(report, ensure_ascii=False, indent=2))
    else:
        print(format_text(report, network))


if __name__ == "__main__":
    main()
