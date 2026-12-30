"""Draw networks in order and write an offline index.html.

    python3 tools/batch_atlas.py --draw target/release/examples/draw --out atlas examples/tiny.json examples/vienna.json
    python3 tools/batch_atlas.py --draw target/debug/examples/draw --out maps --list cities.txt --timeout 30

Use one network path per line in cities.txt, relative to that file, e.g.
    examples/tiny.json
    examples/vienna.json

The output directory must be new. Each successful entry keeps its original
SVG and JSON report (001.svg, 001.json, ...). A failed entry keeps its number
in the index. Label coverage is the share of stations with names on the map.
The command exits 1 after the batch if any entry failed.
"""

import argparse
from html import escape
import json
import math
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import xml.etree.ElementTree as ET


def invalid_number(token):
    # Python's JSON decoder otherwise accepts NaN and infinities.
    raise ValueError(f"Invalid JSON number: {token}")


def counts(raw):
    """Read draw's top-level measurements without rewriting the report."""
    try:
        report = json.loads(raw.decode("utf-8"), parse_constant=invalid_number)
    except (ValueError, RecursionError) as error:
        raise ValueError("Invalid draw report: expected JSON") from error
    if not isinstance(report, dict):
        raise ValueError("Invalid draw report: expected an object")
    for key in ("stations", "hard_violations", "labelled"):
        value = report.get(key)
        if type(value) is not int or value < 0:
            raise ValueError(f"Invalid draw report: expected a non-negative integer for {key}")
    if report["labelled"] > report["stations"]:
        raise ValueError("Invalid draw report: labelled exceeds stations")
    return report["stations"], report["hard_violations"], report["labelled"]


def draw_one(args, source, number):
    # Only publish a pair after draw has finished and both outputs check out.
    with tempfile.TemporaryDirectory(dir=args.out) as work:
        svg = Path(work) / f"{number}.svg"
        try:
            result = subprocess.run(
                [args.draw, source, svg], capture_output=True, timeout=args.timeout,
            )
        except subprocess.TimeoutExpired as error:
            raise ValueError(f"draw timed out after {args.timeout:g} s") from error
        if result.returncode:
            detail = result.stderr.decode("utf-8", errors="replace").strip()
            raise ValueError(f"draw exited with status {result.returncode}" + (f": {detail}" if detail else ""))
        metrics = counts(result.stdout)
        if svg.is_symlink() or not svg.is_file():
            raise ValueError("Missing SVG")
        try:
            root = ET.parse(svg).getroot()
        except (ET.ParseError, LookupError, ValueError) as error:
            raise ValueError("Invalid SVG") from error
        if root.tag not in ("svg", "{http://www.w3.org/2000/svg}svg"):
            raise ValueError("Expected an SVG document")
        report = svg.with_suffix(".json")
        with report.open("xb") as file:
            file.write(result.stdout)
        svg.rename(args.out / svg.name)
        report.rename(args.out / report.name)
        return metrics


def index_page(title, rows, failed):
    title = escape(title)
    return f"""<!doctype html>
<html lang="en">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
<style>
body {{ margin: 2rem auto; padding: 0 1rem; max-width: 70rem; font: 1rem/1.5 system-ui, sans-serif;
       color: #172c40; background: #fafafa }}
div {{ overflow-x: auto }}
table {{ border-collapse: collapse; width: 100%; background: white; font-variant-numeric: tabular-nums }}
th, td {{ padding: .75rem; text-align: left; border-bottom: 1px solid #d9e2e8 }}
thead {{ background: #153b52; color: white }}
small {{ display: block; font-weight: normal; color: #495c68 }}
a {{ color: #005ea0; margin-right: .5rem }}
.error {{ color: #962607; overflow-wrap: anywhere }}
</style>
<h1>{title}</h1>
<p>{len(rows) - failed} of {len(rows)} maps drawn · {failed} failed</p>
<div><table>
<thead><tr><th>#</th><th>Network</th><th>Stations</th><th>Hard violations</th>
<th>Label coverage</th><th>Files or failure</th></tr></thead>
<tbody>
{"".join(rows)}
</tbody></table></div>
</html>
"""


def build_atlas(args, networks):
    args.out.mkdir()
    rows = []
    failed = 0
    for index, source in enumerate(networks, 1):
        number = f"{index:03d}"
        name, credit = source.name, ""
        try:
            if not source.is_file():
                raise ValueError("Missing network file")
            network = json.loads(source.read_text(encoding="utf-8"))
            if not isinstance(network, dict):
                raise ValueError("Expected a network object")
            if not isinstance(network.get("name", ""), str) or not isinstance(network.get("attribution", ""), str):
                raise ValueError("Expected text for name and attribution")
            name = network.get("name") or source.name
            credit = network.get("attribution", "")
            stations, hard, labelled = draw_one(args, source, number)
        except (OSError, ValueError, RecursionError, OverflowError) as error:
            failed += 1
            stations = hard = coverage = "—"
            reason = getattr(error, "strerror", None) or str(error)
            files = f'<span class="error">{escape(reason)}</span>'
        else:
            coverage = f"{labelled}/{stations} ({labelled / stations:.1%})" if stations else "—"
            files = f'<a href="{number}.svg">SVG</a> <a href="{number}.json">Report</a>'
        rows.append(
            f'<tr><td>{number}</td><th scope="row">{escape(name)}<small>{escape(credit)}</small></th>'
            f'<td>{stations}</td><td>{hard}</td><td>{coverage}</td><td>{files}</td></tr>\n'
        )
    html = index_page(args.title, rows, failed)
    (args.out / "index.html").write_text(html, encoding="utf-8", errors="replace")
    if failed:
        print(f"{failed} of {len(rows)} networks failed. See index.html for details.", file=sys.stderr)
        return 1
    return 0


def main():
    cli = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter,
                                  allow_abbrev=False)
    cli.add_argument("--draw", type=Path, required=True, help="path to an existing draw executable")
    cli.add_argument("--out", "--output", type=Path, required=True, help="new directory for the atlas")
    cli.add_argument("--timeout", type=float, default=120, help="seconds per network (default: 120)")
    cli.add_argument("--title", default="Metro atlas", help="page title")
    cli.add_argument("--list", type=Path, metavar="FILE", help="UTF-8 list of paths, skipping blank lines")
    cli.add_argument("networks", nargs="*", type=Path, help="network JSON files in display order")
    args = cli.parse_args()
    if not math.isfinite(args.timeout) or args.timeout <= 0:
        cli.error("--timeout must be positive and finite")
    if not args.draw.is_file() or not os.access(args.draw, os.X_OK):
        cli.error("--draw must be an existing executable")
    args.draw = args.draw.absolute()
    if args.list and args.networks:
        cli.error("use either --list or network paths")
    networks = args.networks
    try:
        if args.list:
            lines = args.list.read_text(encoding="utf-8-sig").splitlines()
            networks = [args.list.parent / line.strip() for line in lines if line.strip()]
        if not networks:
            cli.error("provide at least one network")
        return build_atlas(args, [path.absolute() for path in networks])
    except FileExistsError:
        cli.error("the output directory must not already exist")
    except (OSError, ValueError) as error:
        cli.error(str(error))


if __name__ == "__main__":
    sys.exit(main())
