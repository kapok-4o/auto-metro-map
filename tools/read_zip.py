"""Read a local GTFS ZIP with the built read_gtfs example.

    python3 tools/read_zip.py city.zip --mode metro --translations > network.json

Keep the four required tables together at the root or in one subdirectory.
Only the selected tables count towards the default 512 MiB unpacked limit.
"""

import argparse
from pathlib import Path
import stat
import subprocess
import sys
import tempfile
from zipfile import BadZipFile, ZipFile
import zlib


ROOT = Path(__file__).resolve().parents[1]
REQUIRED = {"routes.txt", "trips.txt", "stops.txt", "stop_times.txt"}
DEFAULT_MAX_BYTES = 512 * 1024 * 1024


def default_reader():
    candidates = (
        ROOT / "target" / profile / folder / "read_gtfs"
        for profile in ("debug", "release") for folder in ("examples", "")
    )
    return max((p for p in candidates if p.is_file()), key=lambda p: p.stat().st_mtime_ns, default=None)


def parse_args():
    cli = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter,
                                  allow_abbrev=False)
    cli.add_argument("archive", type=Path)
    cli.add_argument("--read-gtfs", type=Path, metavar="PATH",
                     help="reader executable (default: newest debug or release build in target)")
    cli.add_argument("--max-bytes", type=int, default=DEFAULT_MAX_BYTES,
                     help="total uncompressed bytes of selected tables (default: %(default)s)")
    cli.add_argument("--mode", action="append", default=[], choices=("metro", "tram", "monorail", "rail"),
                     help="replace the default modes (repeatable)")
    cli.add_argument("--agency", action="append", default=[], metavar="ID", help="select an operator (repeatable)")
    cli.add_argument("--date", action="append", default=[], metavar="YYYYMMDD")
    cli.add_argument("--frequencies", action="store_true")
    cli.add_argument("--keep-branches", action="store_true")
    cli.add_argument("--translations", action="store_true")
    cli.add_argument("--transfers", action="store_true")
    args = cli.parse_args()
    if args.max_bytes <= 0:
        cli.error("--max-bytes must be positive")
    args.read_gtfs = args.read_gtfs.absolute() if args.read_gtfs else default_reader()
    if args.read_gtfs is None:
        cli.error("build the read_gtfs example or pass --read-gtfs PATH")
    return args


def reader_options(args):
    options = []
    wanted = REQUIRED | {"agency.txt"}
    for flag in ("mode", "agency", "date"):
        for value in getattr(args, flag):
            options.extend(["--" + flag, value])
    if args.date:
        wanted.update(("calendar.txt", "calendar_dates.txt"))
    for flag in ("frequencies", "translations", "transfers"):
        if getattr(args, flag):
            options.append("--" + flag)
            wanted.add(flag + ".txt")
    if args.keep_branches:
        options.append("--keep-branches")
    return options, wanted


def member_path(info):
    # Check the original spelling before zipfile can truncate at NUL or
    # a path library can normalize away empty components and dots.
    path = info.orig_filename.removesuffix("/")
    if ("\\" in path or ":" in path or any(ord(c) < 32 for c in path)
            or any(part in ("", ".", "..") for part in path.split("/"))):
        raise ValueError(f"unsafe ZIP path: {info.orig_filename!r}")
    kind = stat.S_IFMT(info.external_attr >> 16)
    if kind and kind != (stat.S_IFDIR if info.is_dir() else stat.S_IFREG):
        raise ValueError(f"unexpected ZIP entry type: {path!r}")
    return path


def select_tables(archive, wanted):
    seen = set()
    groups = {}
    for info in archive.infolist():
        path = member_path(info)
        # Reject collisions even on hosts with case-sensitive filenames.
        key = path.casefold()
        if key in seen:
            raise ValueError(f"duplicate ZIP entry: {path!r}")
        seen.add(key)
        parent, _, name = path.rpartition("/")
        if not info.is_dir() and name in wanted:
            groups.setdefault(parent, {})[name] = info

    # An optional table in another directory never belongs to this feed.
    feeds = [tables for tables in groups.values() if REQUIRED.intersection(tables)]
    if len(feeds) > 1:
        raise ValueError("GTFS tables in multiple directories")
    tables = feeds[0] if feeds else {}
    missing = REQUIRED.difference(tables)
    if missing:
        raise ValueError("\n".join(f"{name}:1: missing file" for name in sorted(missing)))
    return tables


def unpack(archive, tables, directory, limit):
    error = f"selected GTFS tables exceed the {limit} byte limit"
    if sum(info.file_size for info in tables.values()) > limit:
        raise ValueError(error)
    remaining = limit
    for name, info in tables.items():
        # Only fixed table basenames reach the filesystem. Copy raw bytes
        # so read_gtfs sees the same physical lines as in a directory.
        with archive.open(info) as source, (directory / name).open("xb") as target:
            while chunk := source.read(min(64 * 1024, remaining + 1)):
                remaining -= len(chunk)
                if remaining < 0:
                    raise ValueError(error)
                target.write(chunk)


def main():
    args = parse_args()
    options, wanted = reader_options(args)
    try:
        with tempfile.TemporaryDirectory(dir=".", prefix=".read-gtfs-") as directory:
            with ZipFile(args.archive) as archive:
                tables = select_tables(archive, wanted)
                unpack(archive, tables, Path(directory), args.max_bytes)
            return subprocess.run([args.read_gtfs, *options, directory]).returncode
    except (BadZipFile, OSError, ValueError, RuntimeError, EOFError, zlib.error) as error:
        print(f"read_zip: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
