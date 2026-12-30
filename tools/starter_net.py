"""Generate an editable, fictional Network as JSON on standard output."""

import argparse
import json
import math
import random


MIN_STATIONS = {"straight": 2, "branch": 4, "ring": 6}
PREFIXES = ("Alder", "Briar", "Clover", "Elm", "Juniper", "Larch", "Pine", "Willow")
PLACES = ("Bay", "Bridge", "Gate", "Hill", "Market", "Park", "Square", "Wharf")
MAX_STATIONS = len(PREFIXES) * len(PLACES)
COLORS = ("#c9304b", "#007d68", "#2463b4", "#c05b09", "#8246a6")

EXAMPLES = """Run any of these examples from the repository root.
  python3 tools/starter_net.py straight --stations 5 --origin 10 50 --seed 7
  python3 tools/starter_net.py branch --stations 7 --origin 10 50 --seed 7
  python3 tools/starter_net.py ring --stations 9 --origin 10 50 --seed 7

Save the output as a new JSON file. To add a spur to the five-stop example,
  1. Append this record to stations
     {"id": "s6", "name": "Ivy Pier", "lon": 10.02, "lat": 50.01}
  2. Add ["s3", "s6"] as a second path in lines[0].paths.
To extend an existing path, insert the new ID in travel order.
For a transfer, use the same station ID on two lines.
To close a ring, repeat the first ID at the end of the path, e.g.
  ["s1", "s2", "s3", "s4", "s1"]
Insert new stops before that final ID. List each station only once in stations.
"""


def ring_paths(count, add_station):
    # An even ring puts the two transfers opposite one another. Reserve
    # one terminus outside each end of the diameter for the crossing line.
    size = 2 * (count // 3)
    radius = size / 4
    ring = []
    for i in range(size):
        angle = math.tau * i / size
        # sin(pi) is not exactly zero. Keep both transfers at the origin latitude.
        y = 0 if i == size // 2 else radius * math.sin(angle)
        ring.append(add_station(radius * (1 - math.cos(angle)), y))

    inside = count - size - 2
    crossing = [add_station(-1, 0), ring[0]]
    for i in range(1, inside + 1):
        crossing.append(add_station(2 * radius * i / (inside + 1), 0))
    crossing.extend([ring[size // 2], add_station(2 * radius + 1, 0)])
    return ring + [ring[0]], crossing


def generate(shape, count, origin, seed):
    minimum = MIN_STATIONS[shape]
    if not minimum <= count <= MAX_STATIONS:
        raise ValueError(f"--stations must be between {minimum} and {MAX_STATIONS} for {shape}")

    rng = random.Random(seed)
    names = [f"{prefix} {place}" for prefix in PREFIXES for place in PLACES]
    rng.shuffle(names)
    colors = rng.sample(COLORS, 2)
    stations = []

    def add_station(x, y):
        station_id = f"s{len(stations) + 1}"
        lon = origin[0] + x * 0.01
        lat = origin[1] + y * 0.01
        if not -180 <= lon <= 180:
            raise ValueError(f"{station_id} longitude outside [-180, 180]. Adjust --origin")
        if not -90 <= lat <= 90:
            raise ValueError(f"{station_id} latitude outside [-90, 90]. Adjust --origin")
        stations.append({
            "id": station_id, "name": names.pop(),
            "lon": round(lon, 6) if x else lon, "lat": round(lat, 6) if y else lat,
        })
        return station_id

    if shape == "ring":
        ring, crossing = ring_paths(count, add_station)
        routes = [("Ring", [ring]), ("Crosstown", [crossing])]
    else:
        branch_size = count // 3 if shape == "branch" else 0
        trunk = [add_station(x, 0) for x in range(count - branch_size)]
        paths = [trunk]
        if branch_size:
            junction = len(trunk) // 2
            spur = [add_station(junction, y) for y in range(1, branch_size + 1)]
            paths.append([trunk[junction], *spur])
        routes = [("Main Line", paths)]

    return {
        "name": f"Starter {shape.title()}",
        "attribution": "Invented",
        "stations": stations,
        "lines": [
            {"id": str(i + 1), "name": name, "color": colors[i], "paths": paths}
            for i, (name, paths) in enumerate(routes)
        ],
    }


def main():
    parser = argparse.ArgumentParser(
        description=__doc__, epilog=EXAMPLES, formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    parser.add_argument("shape", choices=MIN_STATIONS,
                        help="an eastbound line, a trunk with a spur, or a ring with two transfers")
    minima = ", ".join(f"{n} for {shape}" for shape, n in MIN_STATIONS.items())
    parser.add_argument("--stations", type=int, default=8, metavar="N",
                        help=f"total distinct stations (default 8, maximum {MAX_STATIONS}, minimum {minima})")
    parser.add_argument("--origin", type=float, nargs=2, default=(10, 50), metavar=("LON", "LAT"),
                        help="first station in degrees (default 10 50). All longitudes must be within "
                             "±180 and latitudes within ±90")
    parser.add_argument("--seed", type=int, default=0,
                        help="integer seed for station names and line colors (default 0)")
    args = parser.parse_args()
    try:
        network = generate(args.shape, args.stations, args.origin, args.seed)
    except ValueError as error:
        parser.error(str(error))
    print(json.dumps(network, indent=2, allow_nan=False))


if __name__ == "__main__":
    main()
