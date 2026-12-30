"""Run python3 tools/test_zip.py with the read_gtfs example built."""

import json
import stat
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

if __package__:
    from .read_zip import default_reader
else:
    sys.dont_write_bytecode = True
    from read_zip import default_reader

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "tools/read_zip.py"
READER = default_reader()
FEED = ROOT / "crates/gtfs/tests/feed"


class ReadZipTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        if READER is None:
            raise RuntimeError("build the read_gtfs example before running this test")

    def setUp(self):
        temporary = tempfile.TemporaryDirectory(dir=ROOT / "target")
        self.addCleanup(temporary.cleanup)
        self.work = Path(temporary.name)
        self.archive = self.work / "city feed.zip"
        self.tables = {p.name: p.read_bytes() for p in FEED.glob("*.txt")}

    def pack(self, prefix="", extra=()):
        with ZipFile(self.archive, "w", ZIP_DEFLATED) as archive:
            for name, data in self.tables.items():
                archive.writestr(prefix + name, data)
            for name, data in extra:
                archive.writestr(name, data)

    def unpacked(self):
        directory = self.work / "unpacked"
        directory.mkdir()
        for name, data in self.tables.items():
            (directory / name).write_bytes(data)
        return directory

    def read_zip(self, *options):
        before = set(self.work.iterdir())
        result = subprocess.run(
            [sys.executable, "-B", SCRIPT, self.archive, *options], cwd=self.work, capture_output=True,
        )
        self.assertEqual(set(self.work.iterdir()), before)
        return result

    def compare(self, directory, *options, success=True):
        expected = subprocess.run([READER, directory, *options], capture_output=True)
        self.assertEqual(expected.returncode == 0, success, expected.stderr)
        result = self.read_zip(*options)
        self.assertEqual(result.returncode, expected.returncode, result.stderr)
        self.assertEqual(result.stdout, expected.stdout)
        self.assertEqual(result.stderr, expected.stderr)
        return result

    def rejected(self, message, *options):
        result = self.read_zip(*options)
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(result.stdout, b"")
        self.assertIn(message, result.stderr)
        self.assertNotIn(b"Traceback", result.stderr)

    def test_root_matches_original_directory(self):
        self.pack()
        self.compare(FEED)

    def test_subdirectory_with_frequencies_translations_and_filters(self):
        self.tables["agency.txt"] = b"agency_id,agency_name\nA,City\n"
        self.tables["trips.txt"] += b"M,W,branch\n"
        self.tables["stop_times.txt"] += b"a1,0,branch,08:00:00,08:01:00\ne,1,branch,08:10:00,08:11:00\n"
        self.tables["frequencies.txt"] = b"trip_id,start_time,end_time,headway_secs\none,08:00:00,09:00:00,180\n"
        self.tables["translations.txt"] = (
            "table_name,field_name,language,translation,record_id\nstops,stop_name,zh,市中心,A\n".encode()
        )
        self.tables["transfers.txt"] = b"from_stop_id,to_stop_id,transfer_type\nA,d,0\nd,A,2\n"
        self.tables["calendar.txt"] = (
            b"service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date\n"
            b"W,1,1,1,1,1,1,1,20240201,20240331\n"
        )
        self.tables["calendar_dates.txt"] = b"service_id,date,exception_type\nW,20240301,2\n"
        self.pack("线路/", [("线路/", b""), ("notes.txt", b"ignore me")])
        directory = self.unpacked()
        options = ["--mode", "rail", "--mode", "metro", "--agency", "A", "--agency", "B",
                   "--date", "20240229", "--frequencies", "--translations", "--transfers"]
        network = json.loads(self.compare(directory, *options).stdout)
        self.assertEqual(network["stations"][0]["names"]["zh"], "市中心")
        self.assertEqual(network["links"], [["A", "d"]])
        self.assertEqual(network["lines"][0]["paths"], [["A", "b", "d"]])
        branches = json.loads(self.compare(directory, *options, "--keep-branches").stdout)
        self.assertEqual(len(branches["lines"][0]["paths"]), 2)
        for selection in (("--date", "20240301"), ("--mode", "rail"), ("--agency", "B")):
            with self.subTest(selection=selection):
                self.assertEqual(json.loads(self.compare(directory, *selection).stdout)["lines"], [])

    def test_never_borrows_optional_tables(self):
        del self.tables["agency.txt"]
        self.pack("feed/", [("agency.txt", b"\xff"), ("other/translations.txt", b"\xff")])
        self.compare(self.unpacked(), "--translations", "--transfers", "--frequencies")
        self.rejected(b"calendar.txt:1:", "--date", "20240229")

    def test_preserves_physical_line_after_multiline_record(self):
        self.tables["routes.txt"] = (
            b'\xef\xbb\xbfroute_id,route_type,route_long_name\r\nM,1,"Main\r\nLine"\r\nB,invalid,Bus\r\n'
        )
        self.pack("feed/")
        result = self.compare(self.unpacked(), success=False)
        self.assertEqual(result.stdout, b"")
        self.assertIn(b"routes.txt:4:", result.stderr)

    def test_optional_table_diagnostic_matches_directory(self):
        self.tables["frequencies.txt"] = (
            b"trip_id,start_time,end_time,headway_secs\none,08:00:00,09:00:00,180\ntwo,08:00:00,09:00:00,0\n"
        )
        self.pack()
        directory = self.unpacked()
        self.compare(directory)
        result = self.compare(directory, "--frequencies", success=False)
        self.assertIn(b"frequencies.txt:3:", result.stderr)

    def test_missing_split_duplicate_and_multiple_feeds(self):
        with self.assertWarnsRegex(UserWarning, "Duplicate name"):
            self.pack(extra=[("routes.txt", b"")])
        self.rejected(b"duplicate")
        self.pack(extra=[("ROUTES.TXT", b"")])
        self.rejected(b"duplicate")
        self.pack(extra=[("second/" + name, data) for name, data in self.tables.items()])
        self.rejected(b"multiple")
        stops = self.tables.pop("stops.txt")
        self.pack("one/", [("two/stops.txt", stops)])
        self.rejected(b"multiple")
        self.pack()
        self.rejected(b"stops.txt:1:")

    def test_rejects_unsafe_entries_even_if_not_selected(self):
        for path in ("../unused", "/unused", "C:/unused", "a\\unused", "a//unused", "a/./unused", "a/../unused"):
            with self.subTest(path=path):
                self.pack(extra=[(path, b"")])
                self.rejected(b"unsafe")
        link = ZipInfo("unused")
        link.create_system = 3
        link.external_attr = (stat.S_IFLNK | 0o777) << 16
        self.pack(extra=[(link, b"routes.txt")])
        self.rejected(b"entry type")

    def test_rejects_nul_before_zipfile_truncates_name(self):
        self.pack(extra=[("unused-name", b"")])
        self.archive.write_bytes(self.archive.read_bytes().replace(b"unused-name", b"unused\x00name"))
        self.rejected(b"unsafe")

    def test_limit_counts_only_selected_tables_together(self):
        size = sum(map(len, self.tables.values()))
        self.tables["translations.txt"] = b"unused" * size
        self.pack(extra=[("large.bin", b"x" * size)])
        result = self.read_zip("--max-bytes", str(size))
        self.assertEqual(result.returncode, 0, result.stderr)
        self.rejected(b"limit", "--max-bytes", str(size - 1))
        self.rejected(b"limit", "--max-bytes", str(size), "--translations")

    def test_corrupt_table_only_read_when_requested(self):
        self.pack()
        with ZipFile(self.archive, "a") as archive:
            archive.writestr("translations.txt", b"unspoiled")
        self.archive.write_bytes(self.archive.read_bytes().replace(b"unspoiled", b"corrupted"))
        self.compare(FEED)
        self.rejected(b"CRC", "--translations")

    def test_invalid_zip_and_reader_failure_leave_no_files(self):
        self.archive.write_bytes(b"not a zip archive")
        self.rejected(b"zip")
        self.pack()
        self.rejected(b"missing-reader", "--read-gtfs", str(self.work / "missing-reader"))


if __name__ == "__main__":
    unittest.main()
