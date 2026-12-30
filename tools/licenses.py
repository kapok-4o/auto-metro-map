"""List dependency licenses without network access (Python 3.11+).

    python3 -B tools/licenses.py
    python3 -B tools/licenses.py --json

Exclude Cargo workspace members and the npm root. Each distinct declaration
appears once. Missing declarations are reported separately even if another
copy has a license. Conflicts show each different expression for the same
ecosystem, name and version, without interpreting SPDX alternatives.
"""

import argparse
import json
import re
import subprocess
import sys
import tomllib
from collections import defaultdict
from pathlib import Path
from urllib.parse import urlsplit


ROOT = Path(__file__).resolve().parents[1]


class InventoryError(ValueError):
    """Diagnostic safe to print without revealing local paths."""


def cargo_metadata(*options):
    command = ["cargo", "metadata", "--locked", "--offline", "--format-version", "1"]
    try:
        result = subprocess.run(command + list(options), cwd=ROOT, capture_output=True, check=True)
    except OSError:
        raise InventoryError("cannot run cargo metadata offline; check the Cargo installation") from None
    except subprocess.CalledProcessError as error:
        # Cargo diagnostics may include local paths. Only quote a crate identifier.
        message = (error.stderr or b"").decode("utf-8", errors="replace")
        match = re.search(
            r"(?:failed to download|no matching package named|failed to get|"
            r"failed to select a version for the requirement) `([\w-]+(?: v[\w.+-]+)?)(?:`| = )",
            message,
        )
        gap = f" for {match[1]}" if match else ""
        raise InventoryError(
            f"cargo metadata failed offline; check Cargo.lock and the local cache{gap}"
        ) from None
    return json.loads(result.stdout)


def check_identity(name, version):
    if not re.fullmatch(r"(?:@[\w.~+-]+/)?[\w.~+-]+", name) or not re.fullmatch(r"[\w.+-]+", version):
        raise InventoryError("invalid dependency name or version")


def load_rust(lock):
    def identity(package):
        return package["name"], package["version"], package.get("source")

    locked = {identity(p) for p in lock["package"]}
    # Inactive optional dependencies may be locked but absent from the default graph.
    for options in ((), ("--all-features",)):
        metadata = cargo_metadata(*options)
        missing = locked - {identity(p) for p in metadata["packages"]}
        if not missing:
            return metadata
    for name, version, _ in missing:
        check_identity(name, version)
    names = ", ".join(sorted(f"{name} {version}" for name, version, _ in missing))
    raise InventoryError(f"offline Cargo metadata missing locked packages: {names}")


def source_label(source):
    """Describe the origin without exposing checkout paths or full download URLs."""
    if not source or source.startswith("file:"):
        return "path"
    if source == "registry+https://github.com/rust-lang/crates.io-index":
        return "crates.io"
    if source.startswith("git"):
        return "git"
    return urlsplit(source).hostname or "path"


def license_expression(package):
    expression = package.get("license")
    if not isinstance(expression, str) or not expression.strip():
        return None
    # A reference to a local file is not a portable license expression.
    if re.search(r"(?:^|\s)(?:file:|~?/\S|[a-z]:[\\/]|\\\\)", expression, re.IGNORECASE):
        return None
    return expression


def is_missing(expression):
    return expression is None or expression.strip().upper() in {"UNKNOWN", "NOASSERTION"}


def build_report(metadata, lock):
    declarations = defaultdict(set)

    def add(ecosystem, name, package, source):
        version = package["version"]
        check_identity(name, version)
        declarations[ecosystem, name, version].add((source, license_expression(package)))

    members = set(metadata["workspace_members"])
    for package in metadata["packages"]:
        if package["id"] not in members:
            add("cargo", package["name"], package, source_label(package.get("source")))
    for key, package in lock["packages"].items():
        if not key or package.get("link"):
            continue
        name = package.get("name") or key.rsplit("node_modules/", 1)[-1]
        source = source_label(package["resolved"]) if "resolved" in package else "unknown"
        add("npm", name, package, source)

    report = {"packages": [], "missing": [], "conflicts": []}
    for (ecosystem, name, version), values in sorted(declarations.items()):
        known = {expr for _, expr in values if not is_missing(expr)}
        group = "conflicts" if len(known) > 1 else "packages"
        for source, expression in sorted(values, key=lambda v: (v[0], v[1] or "")):
            row = dict(ecosystem=ecosystem, source=source, name=name, version=version, license=expression)
            report["missing" if is_missing(expression) else group].append(row)
    return report


def format_table(report):
    columns = ("ecosystem", "source", "name", "version", "license")
    sections = []
    for group, title in (("packages", "Dependencies"), ("missing", "Missing licenses"),
                         ("conflicts", "Conflicting licenses")):
        rows = [tuple(c.title() for c in columns)]
        rows.extend(tuple(p[c] or "(missing)" for c in columns) for p in report[group])
        widths = [max(map(len, col)) for col in zip(*rows)]
        lines = ["  ".join(cell.ljust(w) for cell, w in zip(row, widths)).rstrip() for row in rows]
        sections.append("\n".join([f"{title} ({len(rows) - 1})", *lines]))
    return "\n\n".join(sections)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--json", action="store_true", help="print JSON instead of a table")
    args = parser.parse_args(argv)
    try:
        source = "Cargo.lock"
        rust = tomllib.loads((ROOT / "Cargo.lock").read_text(encoding="utf-8"))
        source = "offline Cargo metadata"
        metadata = load_rust(rust)
        source = "web/package-lock.json"
        lock = json.loads((ROOT / "web/package-lock.json").read_text(encoding="utf-8"))
        source = "dependency records"
        report = build_report(metadata, lock)
    except InventoryError as error:
        print(f"error: {error}", file=sys.stderr)
        return 1
    except (OSError, KeyError, TypeError, AttributeError, ValueError):
        print(f"error: cannot read {source}", file=sys.stderr)
        return 1
    print(json.dumps(report, ensure_ascii=False, indent=2) if args.json else format_table(report))
    return 0


if __name__ == "__main__":
    sys.exit(main())
