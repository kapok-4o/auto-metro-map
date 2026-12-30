"""Run python3 -B tools/test_csv_big_ids.py from the repository root."""

import csv
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path


# These consecutive integers round to the same float and sort in reverse as text.
LOW = "9999999999999999"
HIGH = "10000000000000000"
BIG_IDS = (HIGH, LOW)
PADDED_IDS = ("01", "1")
SEQ = 4

STATIONS = [
    (LOW, "Lake", 3, 4),
    ("1", "Hill", 1, 2),
    (HIGH, "Park", 5, 6),
    ("01", "Port", 7, 8),
]


def detail_rows(line_ids, path_ids):
    red = (line_ids[0], "Red", "#cc1122")
    blue = (line_ids[1], "Blue", "#2244cc")
    first, last = path_ids
    return [
        [*blue, last, HIGH, LOW],
        [*red, last, "10", LOW],
        [*blue, first, LOW, "01"],
        [*red, first, HIGH, HIGH],
        [*blue, last, "2", HIGH],
        [*red, first, "10", "1"],
        [*red, last, HIGH, "01"],
        [*blue, first, "2", LOW],
        [*red, first, "2", "01"],
        [*blue, last, "10", "01"],
        [*blue, first, HIGH, "1"],
        [*red, last, "2", "1"],
        [*blue, last, LOW, "1"],
        [*red, first, LOW, LOW],
        [*red, last, LOW, HIGH],
        [*blue, first, "10", HIGH],
    ]


class CsvBigIdsTest(unittest.TestCase):
    def run_cli(self, stations, details):
        with tempfile.TemporaryDirectory(dir=".") as directory:
            stops = Path(directory) / "stations.csv"
            routes = Path(directory) / "details.csv"
            for path, header, rows in (
                (stops, "id,name,lon,lat", stations),
                (routes, "line,name,color,path,seq,station", details),
            ):
                with path.open("w", encoding="utf-8", newline="") as table:
                    writer = csv.writer(table)
                    writer.writerow(header.split(","))
                    writer.writerows(rows)
            return subprocess.run(
                [sys.executable, "-B", "tools/csv_import.py", stops, routes, "--name", "Metro"],
                capture_output=True, encoding="utf-8",
            )

    def assert_network(self, result, line_ids):
        self.assertEqual(result.returncode, 0, result.stderr)
        network = json.loads(result.stdout)
        self.assertEqual(network["stations"], [
            {"id": "01", "name": "Port", "lon": 7, "lat": 8},
            {"id": "1", "name": "Hill", "lon": 1, "lat": 2},
            {"id": HIGH, "name": "Park", "lon": 5, "lat": 6},
            {"id": LOW, "name": "Lake", "lon": 3, "lat": 4},
        ])
        # Distinct stop lists expose path ID order even though JSON omits the IDs.
        self.assertEqual(network["lines"], [
            {"id": line_ids[0], "name": "Red", "color": "#cc1122",
             "paths": [["01", "1", LOW, HIGH], ["1", LOW, HIGH, "01"]]},
            {"id": line_ids[1], "name": "Blue", "color": "#2244cc",
             "paths": [[LOW, HIGH, "01", "1"], [HIGH, "01", "1", LOW]]},
        ])

    def test_text_ids_and_integer_seq(self):
        # Both pairs are in text order. Stops must follow seq 2, 10, LOW, HIGH.
        for lines, paths in ((PADDED_IDS, BIG_IDS), (BIG_IDS, PADDED_IDS)):
            with self.subTest(lines=lines, paths=paths):
                details = detail_rows(lines, paths)
                result = self.run_cli(STATIONS, details)
                self.assert_network(result, lines)
                reversed_rows = self.run_cli(STATIONS[::-1], details[::-1])
                self.assert_network(reversed_rows, lines)
                self.assertEqual(reversed_rows.stdout, result.stdout)

    def test_equal_seq_on_different_paths(self):
        details = detail_rows(PADDED_IDS, BIG_IDS)
        # Replace seq 2 at the first stop of each Blue branch.
        details[4][SEQ] = "01"
        details[7][SEQ] = "1"
        self.assert_network(self.run_cli(STATIONS, details), PADDED_IDS)

    def test_duplicate_seq_on_one_path(self):
        details = detail_rows(PADDED_IDS, BIG_IDS)
        # The two large seq values on the same Blue branch occupy lines 2 and 14.
        details[0][SEQ] = "01"
        details[12][SEQ] = "1"
        result = self.run_cli(STATIONS, details)
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(result.stdout, "")
        self.assertEqual(
            result.stderr.strip(),
            f"details.csv:14: duplicate seq 1 on line '1', path '{LOW}'",
        )


if __name__ == "__main__":
    unittest.main()
