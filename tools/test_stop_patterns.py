"""Run python3 -B tools/test_stop_patterns.py from the repository root."""

import csv
import io
import json
import subprocess
import sys
import tempfile
import textwrap
import unittest
from pathlib import Path


STATIONS = """id,name,lon,lat
D,"West, Park",12.5,-3
B,桥,13,-3
X,Closed,14,-3
01,Central,15,-3
A,East,16,-3
C,Port,17,-3
Y,Planned,18,-3
"""
MATRIX = """station,local,short,express,return
D,1,,1,1
B,1,1,0,1
X,0,0,0,0
01,1,1,1,1
A,1,1,0,1
C,1,,1,1
"""
MAPPING = """column,line,direction,color
return,01,reverse,#ab12CD
express,01,forward,#ab12CD
local,01,forward,#ab12CD
short,1,forward,#765432
"""


class StopPatternsTest(unittest.TestCase):
    def run_cli(self, matrix=MATRIX, mapping=MAPPING, stations=STATIONS):
        with tempfile.TemporaryDirectory(dir=".") as directory:
            inputs = {}
            for name, text in (("stations", stations), ("matrix", matrix), ("mapping", mapping)):
                path = Path(directory) / (name + ".csv")
                inputs[path] = text.replace("\n", "\r\n").encode("utf-8-sig")
                path.write_bytes(inputs[path])
            result = subprocess.run(
                [sys.executable, "-B", "tools/stop_patterns.py", *inputs, "--name", "示例"],
                capture_output=True, encoding="utf-8",
            )
            for path, original in inputs.items():
                self.assertEqual(path.read_bytes(), original)
            return result

    def check_columns(self, network, matrix, mapping):
        # Undo each direction and replay the visits to recover the stop marks.
        services = {row["column"]: row for row in csv.DictReader(io.StringIO(mapping))}
        paths = {line["id"]: iter(line["paths"]) for line in network["lines"]}
        header, *rows = csv.reader(io.StringIO(matrix))
        for index, column in enumerate(header[1:], 1):
            with self.subTest(column=column):
                service = services[column]
                path = next(paths[service["line"]])
                stops = iter(reversed(path) if service["direction"] == "reverse" else path)
                pending = next(stops, None)
                marks = []
                for row in rows:
                    marks.append(row[0] == pending)
                    if marks[-1]:
                        pending = next(stops, None)
                self.assertIsNone(pending)
                self.assertEqual(marks, [row[index] == "1" for row in rows])
        for remaining in paths.values():
            self.assertEqual(list(remaining), [])

    def test_help_example(self):
        help_text = subprocess.check_output(
            [sys.executable, "-B", "tools/stop_patterns.py", "--help"], encoding="utf-8",
        )
        self.assertIn("stations.csv matrix.csv mapping.csv --name Demo", help_text)
        tables = {}
        for name in ("stations", "matrix", "mapping"):
            block = help_text.split(f"\n{name}.csv\n", 1)[1].split("\n\n", 1)[0]
            tables[name] = textwrap.dedent(block)
        result = self.run_cli(**tables)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stderr, "")
        self.check_columns(json.loads(result.stdout), tables["matrix"], tables["mapping"])

    def test_local_express_short_and_reverse(self):
        result = self.run_cli()
        self.assertEqual(result.returncode, 0, result.stderr)
        network = json.loads(result.stdout)
        self.assertEqual(network["name"], "示例")
        self.assertEqual([s["id"] for s in network["stations"]], ["D", "B", "01", "A", "C"])
        self.assertEqual(network["stations"][0], {"id": "D", "name": "West, Park", "lon": 12.5, "lat": -3})
        self.assertEqual(network["lines"], [
            {"id": "01", "name": "01", "color": "#ab12CD", "paths": [
                ["D", "B", "01", "A", "C"], ["D", "01", "C"], ["C", "A", "01", "B", "D"],
            ]},
            {"id": "1", "name": "1", "color": "#765432", "paths": [["B", "01", "A"]]},
        ])
        self.assertEqual(result.stderr, 'Unserved stations: ["X", "Y"]\n')
        self.check_columns(network, MATRIX, MAPPING)

    def test_unserved_ids_with_commas_remain_distinct(self):
        result = self.run_cli(stations=STATIONS.replace("Y,Planned", '"Y, Z",Planned'))
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stderr, 'Unserved stations: ["X", "Y, Z"]\n')

    def test_turnback_revisits_and_identical_services(self):
        matrix = """station,out,back,extra
D,1,1,1
B,1,0,1
01,1,1,1
B,1,1,1
A,1,1,1
C,1,1,1
"""
        mapping = """column,line,direction,color
out,L,forward,#999999
back,L,reverse,#999999
extra,L,forward,#999999
"""
        result = self.run_cli(matrix, mapping)
        self.assertEqual(result.returncode, 0, result.stderr)
        network = json.loads(result.stdout)
        self.assertEqual(network["lines"][0]["paths"], [
            ["D", "B", "01", "B", "A", "C"],
            ["C", "A", "B", "01", "D"],
            ["D", "B", "01", "B", "A", "C"],
        ])
        self.assertEqual([s["id"] for s in network["stations"]].count("B"), 1)
        self.check_columns(network, matrix, mapping)

    def reject(self, location, *messages, **inputs):
        result = self.run_cli(**inputs)
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(result.stdout, "")
        self.assertNotIn("Traceback", result.stderr)
        self.assertIn(location, result.stderr)
        for message in messages:
            self.assertIn(message, result.stderr)

    def test_bad_mark_and_missing_or_extra_cell(self):
        for row, column, reason in (
            ("B,1,1,?,1", 4, "express"),
            ("B,1,1,0", 5, "return"),
            ("B,1,1,0,1,0", 6, "extra"),
            ("Z,0,0,0,0", 1, "unknown station"),
        ):
            with self.subTest(row=row):
                self.reject(f"matrix.csv:3: column {column}", reason,
                            matrix=MATRIX.replace("B,1,1,0,1", row))

    def test_quoted_header_and_physical_row_numbers(self):
        label = '"快车,\n早班"'
        matrix = MATRIX.replace("express", label)
        mapping = MAPPING.replace("express", label)
        result = self.run_cli(matrix, mapping)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.check_columns(json.loads(result.stdout), matrix, mapping)
        self.reject("matrix.csv:4: column 4", "快车", "unknown mark", "'yes'",
                    matrix=matrix.replace("B,1,1,0,1", "B,1,1,yes,1"), mapping=mapping)

    def test_missing_or_repeated_column(self):
        self.reject("matrix.csv:1:", "missing", "express", "mapping.csv:3: column 1",
                    matrix=MATRIX.replace(",express", ""))
        self.reject("matrix.csv:1: column 4", "duplicate", "local",
                    matrix=MATRIX.replace("express", "local"))
        self.reject("matrix.csv:1: column 4", "express", "mapping",
                    mapping=MAPPING.replace("express,01,forward,#ab12CD\n", ""))

    def test_each_column_needs_two_distinct_stations(self):
        mapping = """column,line,direction,color
local,L,forward,#123456
express,L,forward,#123456
"""
        for marks in ("000", "010", "101"):
            matrix = "station,local,express\n" + "".join(
                f"{station},1,{mark}\n" for station, mark in zip("DBD", marks)
            )
            with self.subTest(marks=marks):
                self.reject("matrix.csv:1: column 3", "express", "two distinct",
                            matrix=matrix, mapping=mapping)

    def test_invalid_mapping(self):
        for row, number, reason in (
            ("local,01,forward,#ab12CD", 1, "duplicate"),
            (",01,forward,#ab12CD", 1, "invalid"),
            ("short,1,left,#765432", 3, "direction"),
            ("short,1,forward,#123", 4, "invalid color"),
            ("short,01,forward,#765432", 4, "conflicting color"),
        ):
            with self.subTest(row=row):
                self.reject(f"mapping.csv:5: column {number}", reason,
                            mapping=MAPPING.replace("short,1,forward,#765432", row))

    def test_missing_tables_and_invalid_station(self):
        self.reject("matrix.csv:1: column 1", "station", matrix="")
        self.reject("matrix.csv:1: column 2", "service", matrix="station\n",
                    mapping="column,line,direction,color\n")
        self.reject("stations.csv:3:", "lat", stations=STATIONS.replace("13,-3", "13,91"))
        self.reject("stations.csv:9:", "duplicate", stations=STATIONS + "D,Other,0,0\n")


if __name__ == "__main__":
    unittest.main()
