"""Run python3 -B tools/test_csv_import.py from the root with Node 22 on PATH."""

import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path


STATIONS = [
    '1,"Park, East",12.25,-3.5',
    '001,"Central\nSquare",-180,90',
    '02,South,180,-90',
    '01,West,0,0',
]
DETAILS = [
    '1,Ring,#A0b123,1,11,001',
    '01,"Blue, Line",#012abc,1,10,02',
    '01,"Blue, Line",#012abc,01,2,01',
    '1,Ring,#A0b123,1,1,001',
    '01,"Blue, Line",#012abc,1,2,01',
    '1,Ring,#A0b123,1,10,02',
    '01,"Blue, Line",#012abc,01,10,1',
    '01,"Blue, Line",#012abc,1,1,001',
    '1,Ring,#A0b123,1,2,1',
    '01,"Blue, Line",#012abc,01,1,001',
]


class CsvImportTest(unittest.TestCase):
    def run_cli(self, stations=STATIONS, details=DETAILS, encoding="utf-8-sig"):
        with tempfile.TemporaryDirectory(dir=".") as directory:
            stops = Path(directory) / "stations.csv"
            routes = Path(directory) / "details.csv"
            for path, header, rows in (
                (stops, "id,name,lon,lat", stations),
                (routes, "line,name,color,path,seq,station", details),
            ):
                text = "\r\n".join([header, *rows]) + "\r\n"
                path.write_bytes(text.encode(encoding))
            return subprocess.run(
                [sys.executable, "-B", "tools/csv_import.py", stops, routes, "--name", "示例线网"],
                capture_output=True, encoding="utf-8",
            )

    def test_shuffled_branches_and_loop_round_trip(self):
        result = self.run_cli()
        self.assertEqual(result.returncode, 0, result.stderr)
        shuffled = self.run_cli(STATIONS[::-1], DETAILS[::-1], encoding="utf-8")
        self.assertEqual(shuffled.returncode, 0, shuffled.stderr)
        self.assertEqual(shuffled.stdout, result.stdout)

        parsed = subprocess.run(
            ["node", "--experimental-strip-types", "--input-type=module", "-e", """
                import { readFileSync } from 'node:fs'
                import { parseNetwork } from './web/src/network.ts'
                console.log(JSON.stringify(parseNetwork(readFileSync(0, 'utf8'))))
            """],
            input=result.stdout, capture_output=True, encoding="utf-8",
        )
        self.assertEqual(parsed.returncode, 0, parsed.stderr)
        network = json.loads(parsed.stdout)
        self.assertEqual(network["name"], "示例线网")
        self.assertEqual(network["stations"], [
            {"id": "001", "name": "Central\nSquare", "lon": -180, "lat": 90},
            {"id": "01", "name": "West", "lon": 0, "lat": 0},
            {"id": "02", "name": "South", "lon": 180, "lat": -90},
            {"id": "1", "name": "Park, East", "lon": 12.25, "lat": -3.5},
        ])
        self.assertEqual(network["lines"], [
            {"id": "01", "name": "Blue, Line", "color": "#012abc",
             "paths": [["001", "01", "1"], ["001", "01", "02"]]},
            {"id": "1", "name": "Ring", "color": "#A0b123",
             "paths": [["001", "1", "02", "001"]]},
        ])

    def assert_rejected(self, result, location, reason):
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(result.stdout, "")
        self.assertIn(location, result.stderr)
        self.assertIn(reason, result.stderr)
        self.assertNotIn("Traceback", result.stderr)

    def test_station_errors_on_first_physical_line(self):
        for row, reason in (
            ('001,"Another\nCentral",0,0', "duplicate"),
            ('03,"Too far\nwest",-181,0', "lon"),
            ('03,North,0,90.1', "lat"),
            ('03,Missing,NaN,0', "lon"),
            ('03,Missing,0,inf', "lat"),
            ('03,Missing,0,west', "lat"),
            ('03,Typo,1_2,0', "lon"),
            ('03,Bad\x01name,0,0', "name"),
            (' \ufeff,Blank,0,0', "empty id"),
            ('03,"Unclosed\nquote,0,0', "CSV"),
            ('03,Short,0', "columns"),
        ):
            with self.subTest(row=row):
                result = self.run_cli(stations=[*STATIONS, row])
                self.assert_rejected(result, "stations.csv:7:", reason)

    def test_invalid_utf8_after_a_blank_line(self):
        rows = [*STATIONS, "", "03,Café,0,0"]
        result = self.run_cli(stations=rows, encoding="latin-1")
        self.assert_rejected(result, "stations.csv:8:", "name")

    def test_detail_errors_on_first_physical_line(self):
        # The two valid records occupy physical lines 2 through 5.
        rows = ['1,"Red\nLine",#ff0000,a,02,01', '1,"Red\nLine",#ff0000,a,10,02']
        for row, reason in (
            ('1,"Red\nLine",#ff0000,a,2,1', "duplicate"),
            ('1,"Other\nLine",#ff0000,b,2,1', "conflicting name"),
            ('1,"Red\nLine",#000000,b,2,1', "conflicting color"),
            ('1,"Red\nLine",#ff0000,b,2,99', "unknown station"),
            ('1,"Red\nLine",#ff0000,a,1.5,1', "seq"),
            ('2,Green,#gg0000,a,2,1', "color"),
        ):
            with self.subTest(row=row):
                result = self.run_cli(details=[*rows, row])
                self.assert_rejected(result, "details.csv:6:", reason)

    def test_needs_a_path_between_distinct_stations(self):
        rows = ["1,Red,#ff0000,a,1,01", "1,Red,#ff0000,a,2,01", "1,Red,#ff0000,b,1,02"]
        self.assert_rejected(self.run_cli(details=rows), "details.csv:", "distinct stations")


if __name__ == "__main__":
    unittest.main()
