"""Check the raw bytes exported by the stages example across three systems.

On each host, build stages from the same commit and use a fresh export directory.
Keep that checkout and its examples unchanged until the manifest is written.

    target/release/examples/stages --rounds 1 --export snapshots
    python3 -B tools/host_bytes.py manifest snapshots -o linux.json

Choose a different manifest name on each host, outside the export directory.
Then gather the manifests and run, in any order:

    python3 -B tools/host_bytes.py compare linux.json macos.json windows.json

The manifest reads Git HEAD and hashes the three example inputs at collection
time. It excludes the timing rows printed by stages. Differences, missing
systems and invalid manifests all give a nonzero exit status.
"""

import argparse
import hashlib
import json
import platform
import re
import subprocess
import sys
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
SYSTEMS = ("Linux", "macOS", "Windows")
CITIES = ("london", "vienna", "chengdu")
INPUTS = {f"{city}.json" for city in CITIES}
FILES = {
    f"{city}-{shape}.{suffix}"
    for city in CITIES
    for shape in ("natural", "portrait")
    for suffix in ("map.json", "report.json", "svg")
}
GROUPS = (("inputs", INPUTS), ("files", FILES))


def check_names(actual, expected, group):
    errors = []
    if expected - actual:
        errors.append(f"missing {group}: {', '.join(sorted(expected - actual))}")
    if actual - expected:
        errors.append(f"unexpected {group}: {', '.join(sorted(actual - expected))}")
    if errors:
        raise ValueError("; ".join(errors))


def fingerprint(path):
    if path.is_symlink() or not path.is_file():
        raise ValueError(f"expected a regular file: {path.name}")
    data = path.read_bytes()
    return {"bytes": len(data), "sha256": hashlib.sha256(data).hexdigest()}


def manifest(directory):
    check_names({entry.name for entry in directory.iterdir()}, FILES, "files")
    system = platform.system()
    commit = subprocess.check_output(
        ["git", "rev-parse", "--verify", "HEAD"], cwd=ROOT, stderr=subprocess.PIPE, text=True
    ).strip()
    return {
        "schema": 1,
        "system": "macOS" if system == "Darwin" else system,
        "arch": platform.machine(),
        "commit": commit,
        "inputs": {name: fingerprint(ROOT / "examples" / name) for name in sorted(INPUTS)},
        "files": {name: fingerprint(directory / name) for name in sorted(FILES)},
    }


def unique_keys(pairs):
    # json.load normally discards all but the last occurrence of a key.
    result = {}
    for name, value in pairs:
        if name in result:
            raise ValueError(f"duplicate key: {name}")
        result[name] = value
    return result


def validate(data):
    if not isinstance(data, dict) or type(data.get("schema")) is not int or data["schema"] != 1:
        raise ValueError("manifest version mismatch: expected schema 1")
    if data.get("system") not in SYSTEMS:
        raise ValueError("expected system Linux, macOS or Windows")
    if not isinstance(data.get("arch"), str) or not re.fullmatch(r"[\w.+-]+", data["arch"]):
        raise ValueError("missing or invalid architecture")
    if not isinstance(data.get("commit"), str) or not re.fullmatch(r"[0-9a-f]{40}([0-9a-f]{24})?", data["commit"]):
        raise ValueError("expected a full Git commit ID")
    for group, expected in GROUPS:
        records = data.get(group)
        if not isinstance(records, dict):
            raise ValueError(f"missing or invalid {group}")
        check_names(records.keys(), expected, group)
        for name, record in records.items():
            if not isinstance(record, dict) or type(record.get("bytes")) is not int or record["bytes"] < 0:
                raise ValueError(f"invalid byte length for {name}")
            digest = record.get("sha256")
            if not isinstance(digest, str) or not re.fullmatch(r"[0-9a-f]{64}", digest):
                raise ValueError(f"invalid SHA-256 for {name}")


def compare(paths):
    hosts = {}
    seen = set()
    errors = []
    for index, path in enumerate(paths, 1):
        try:
            data = json.loads(path.read_bytes(), object_pairs_hook=unique_keys)
            # A supplied but incompatible baseline is a different problem from
            # a system that never supplied a manifest.
            system = data.get("system") if isinstance(data, dict) else None
            if system in SYSTEMS:
                if system in seen:
                    errors.append(f"duplicate system: {system}")
                seen.add(system)
            validate(data)
            hosts.setdefault(system, data)
        except OSError as error:
            errors.append(f"manifest #{index}: {error.strerror}")
        except ValueError as error:
            errors.append(f"manifest #{index}: {error}")

    for system in SYSTEMS:
        if system not in seen:
            errors.append(f"missing system: {system}")

    def check(label, values):
        if len(set(values.values())) > 1:
            details = ", ".join(f"{s}={values[s]}" for s in SYSTEMS if s in values)
            errors.append(f"{label}: {details}")

    check("version mismatch (commit)", {s: m["commit"] for s, m in hosts.items()})
    for group, names in GROUPS:
        kind = "input" if group == "inputs" else "file"
        for name in sorted(names):
            for key, label in (("bytes", "byte length"), ("sha256", "digest")):
                values = {system: data[group][name][key] for system, data in hosts.items()}
                check(f"{kind} {label} mismatch for {name}", values)
    return errors


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    create = commands.add_parser("manifest", help="hash a complete stages export")
    create.add_argument("directory", type=Path)
    create.add_argument("-o", "--output", type=Path, help="new JSON file (default: stdout)")
    diff = commands.add_parser("compare", help="require one manifest per system")
    diff.add_argument("manifests", type=Path, nargs="*")
    args = parser.parse_args(argv)

    if args.command == "compare":
        errors = compare(args.manifests)
        if errors:
            print(*errors, sep="\n", file=sys.stderr)
            return 1
        print(f"All {len(FILES)} files match on {', '.join(SYSTEMS)}.")
        return 0

    try:
        data = manifest(args.directory)
        validate(data)
        text = json.dumps(data, indent=2, sort_keys=True)
        if args.output is None:
            print(text)
        else:
            if args.output.parent.resolve() == args.directory.resolve():
                parser.error("write the manifest outside the export directory")
            with args.output.open("x", encoding="utf-8", newline="\n") as output:
                print(text, file=output)
    except subprocess.CalledProcessError:
        parser.error("cannot determine the Git commit")
    except OSError as error:
        parser.error(error.strerror)
    except ValueError as error:
        parser.error(str(error))
    return 0


if __name__ == "__main__":
    sys.exit(main())
