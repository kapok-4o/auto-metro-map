"""Estimate local station coordinates from a drawing and known station IDs.

    python3 -B tools/geo_fit.py plan.csv controls.csv --max-error-m 20 -o stations.csv
    python3 -B tools/csv_import.py stations.csv details.csv --name Metro

Example plan.csv (UTF-8, one common drawing unit for both axes)
    id,name,x,y
    A,West,0,0
    B,East,4,0
    C,North,0,4
    D,Market,1,2

Example controls.csv (UTF-8, degrees)
    id,lon,lat
    A,12,48
    B,12.012,48.016
    C,11.974,48.032

Use at least three well-spread, non-collinear controls. All known and
estimated positions must fit within 2 degrees per axis, latitude +/-85
degrees, without crossing the antimeridian.

The output is id,name,lon,lat in drawing order. All rows are estimates from
one least-squares affine fit. The JSON report on stderr gives distances in
metres at the controls' middle latitude and lists stations outside their
convex hull. Three controls can fit exactly even on a distorted drawing.
Control residuals cannot bound errors at other stations.
"""

import argparse
import csv
import json
import math
from pathlib import Path
import sys

if __package__:
    from .csv_import import records
    from .geojson_in import local_projection
    from .print_type import number
else:
    from csv_import import records
    from geojson_in import local_projection
    from print_type import number


MAX_AXIS_RATIO = 10**6


def read_plan(table):
    names, points = {}, {}
    for where, (key, name, x, y) in records(table, "id,name,x,y"):
        if key in points:
            raise ValueError(f"{where}: duplicate station id {key!r}")
        names[key] = name
        points[key] = number(x, f"{where}: x"), number(y, f"{where}: y")
    return names, points


def read_controls(table, points):
    known = {}
    for where, (key, lon, lat) in records(table, "id,lon,lat"):
        if key not in points:
            raise ValueError(f"{where}: unknown station {key!r}")
        if key in known:
            raise ValueError(f"{where}: duplicate control id {key!r}")
        known[key] = number(lon, f"{where}: lon"), number(lat, f"{where}: lat")
    if len(known) < 3:
        raise ValueError(f"{table.name}: need at least three controls")
    return known


def affine(controls, known):
    """Solve the two centred least-squares systems with one scatter matrix."""
    # number() preserves decimal inputs as fractions. Keep the fit and hull
    # exact, even for a drawing with a large offset or a zero residual limit.
    n = len(controls)
    x0 = sum(x for x, y in controls) / n
    y0 = sum(y for x, y in controls) / n
    centred = [(x - x0, y - y0) for x, y in controls]
    xx = sum(x * x for x, y in centred)
    xy = sum(x * y for x, y in centred)
    yy = sum(y * y for x, y in centred)
    det = xx * yy - xy * xy
    # det / trace^2 is scale and rotation invariant. Reject a spread
    # along the minor axis of roughly a millionth of the major axis or less.
    if det * MAX_AXIS_RATIO**2 <= (xx + yy)**2:
        raise ValueError("coincident, collinear or nearly collinear drawing controls")

    def solve(values):
        # Centred x and y each sum to zero, so the intercept drops out.
        xz = sum(x * z for (x, y), z in zip(centred, values))
        yz = sum(y * z for (x, y), z in zip(centred, values))
        a = (yy * xz - xy * yz) / det
        b = (xx * yz - xy * xz) / det
        return a, b, sum(values) / n - a * x0 - b * y0

    lon, lat = zip(*known)
    a, b, c = solve(lon)
    d, e, f = solve(lat)
    if abs(a * e - b * d) * MAX_AXIS_RATIO <= a*a + b*b + d*d + e*e:
        raise ValueError("degenerate affine fit: check the geographic controls")

    def estimate(x, y):
        return a * x + b * y + c, d * x + e * y + f

    return estimate


def cross(a, b, p):
    return (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])


def extrapolated(points, controls):
    # Build the counterclockwise hull from its lower and upper chains.
    def half(ordered):
        hull = []
        for p in ordered:
            while len(hull) >= 2 and cross(hull[-2], hull[-1], p) <= 0:
                hull.pop()
            hull.append(p)
        return hull[:-1]

    sites = set(controls)
    ordered = sorted(sites)
    hull = half(ordered) + half(reversed(ordered))
    edges = list(zip(hull, hull[1:] + hull[:1]))
    return [key for key, p in points.items()
            if p not in sites and any(cross(a, b, p) < 0 for a, b in edges)]


def fit(points, known):
    positions = [([float(lon), float(lat)], f"control {key!r}") for key, (lon, lat) in known.items()]
    local_projection(positions)
    controls = [points[key] for key in known]
    estimate = affine(controls, known.values())

    # Use geojson_in's local scales at the controls' mid-latitude. Subtract
    # before rounding to floats so a residual exactly at the limit passes.
    latitudes = [lat for lon, lat in known.values()]
    mid = (min(latitudes) + max(latitudes)) / 2
    cosine = math.cos(math.radians(mid))
    fitted, residuals = {}, {}
    for key, (x, y) in points.items():
        lon, lat = estimate(x, y)
        fitted[key] = [float(lon), float(lat)]
        positions.append((fitted[key], f"station {key!r}"))
        if key in known:
            ref_lon, ref_lat = known[key]
            east = (lon - ref_lon) * 111_320 * cosine
            north = (lat - ref_lat) * 110_574
            residuals[key] = math.hypot(east, north)
    local_projection(positions)  # Check the combined extent, including extrapolations.
    return fitted, {
        "estimated": True,
        "control_residuals_m": residuals,
        "max_error_m": max(residuals.values()),
        "extrapolated": extrapolated(points, controls),
    }


def write_stations(output, names, fitted):
    writer = csv.writer(output)
    writer.writerow(["id", "name", "lon", "lat"])
    for key, name in names.items():
        writer.writerow([key, name, *fitted[key]])


def main(argv=None):
    cli = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    cli.add_argument("plan", type=Path, help="station CSV with header id,name,x,y")
    cli.add_argument("controls", type=Path, help="known station CSV with header id,lon,lat")
    cli.add_argument("--max-error-m", type=float, required=True,
                     help="maximum allowed control residual in metres (inclusive)")
    cli.add_argument("-o", "--output", type=Path, help="create a new station CSV (default: stdout)")
    args = cli.parse_args(argv)
    if not math.isfinite(args.max_error_m) or args.max_error_m < 0:
        cli.error("--max-error-m must be finite and nonnegative")
    try:
        names, points = read_plan(args.plan)
        known = read_controls(args.controls, points)
        fitted, report = fit(points, known)
        print(json.dumps(report, ensure_ascii=False, allow_nan=False), file=sys.stderr)
        if report["max_error_m"] > args.max_error_m:
            raise ValueError(f"maximum control residual exceeds --max-error-m {args.max_error_m}")
        if args.output is None:
            write_stations(sys.stdout, names, fitted)
        else:
            with args.output.open("x", encoding="utf-8", newline="") as output:
                write_stations(output, names, fitted)
    except (ValueError, OSError, OverflowError) as error:
        cli.error(str(error))


if __name__ == "__main__":
    main()
