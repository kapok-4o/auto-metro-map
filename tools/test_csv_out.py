"""Run python3 -B tools/test_csv_out.py from the repository root."""

import csv
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path


def run_tool(tool, *args):
    return subprocess.run(
        [sys.executable, "-B", f"tools/{tool}.py", *args],
        capture_output=True, encoding="utf-8",
    )


def read_table(path):
    with path.open(encoding="utf-8", newline="") as source:
        return list(csv.reader(source, strict=True))


def example():
    return {
        "name": "City Metro",
        "stations": [
            {"id": "01", "name": "中央,东口", "lon": 120.1, "lat": 30},
            {"id": "02", "name": "西门", "lon": 120, "lat": 30},
        ],
        "lines": [{"id": "R", "name": "红线", "color": "#ab1234", "paths": [["01", "02"]]}],
    }


class CsvOutTest(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory(dir=".")
        self.addCleanup(directory.cleanup)
        root = Path(directory.name)
        self.source = root / "network.json"
        self.stations = root / "stations.csv"
        self.details = root / "details.csv"

    def test_branches_and_loop_through_import_command(self):
        ends = [str(i) for i in range(1, 12)]
        stations = [{"id": key, "name": f"{key}站", "lon": -i, "lat": i / 7}
                    for i, key in enumerate(ends)]
        stations.extend([
            {"id": "001", "name": '东门，北口,"上层"\r\n换乘', "lon": 180, "lat": -90},
            {"id": "01", "name": "未通车", "lon": -180, "lat": 90},
        ])
        lines = [
            {"id": "1", "name": "支线,\n快车", "color": "#aB012F",
             "paths": [["001", key] for key in ends]},
            {"id": "01", "name": "环线", "color": "#001122",
             "paths": [["001", *ends, "001"], ["1"]]},
        ]
        network = {"name": "示例线网", "stations": stations, "lines": lines}
        original = json.dumps(network, ensure_ascii=False).encode("utf-8")
        self.source.write_bytes(original)
        result = run_tool("csv_out", self.source, self.stations, self.details)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.source.read_bytes(), original)
        self.assertEqual(read_table(self.stations)[0], ["id", "name", "lon", "lat"])
        header, *rows = read_table(self.details)
        self.assertEqual(header, ["line", "name", "color", "path", "seq", "station"])
        self.assertEqual([row[3:] for row in rows if row[0] == "1"], [
            [f"{i:02}", str(seq), stop]
            for i, path in enumerate(lines[0]["paths"], 1)
            for seq, stop in enumerate(path, 1)
        ])

        imported = run_tool("csv_import", self.stations, self.details, "--name", network["name"])
        self.assertEqual(imported.returncode, 0, imported.stderr)
        # Only the outer arrays are sorted by the importer. Compare every path and stop in order.
        self.assertEqual(json.loads(imported.stdout), {
            "name": network["name"],
            "stations": sorted(stations, key=lambda station: station["id"]),
            "lines": sorted(lines, key=lambda line: line["id"]),
        })

    def test_example_and_omitted_fields(self):
        network = example()
        network.update(names={"zh": "城市地铁"}, attribution="示例", links=[["01", "02"]],
                       water=[{"kind": "river", "name": "河", "points": [[120, 30], [121, 31]]}])
        network["stations"][0].update(names={"en": "Central"}, zone=1)
        network["lines"][0].update(short="红", mode="tram")
        self.source.write_text(json.dumps(network), encoding="utf-8-sig")
        result = run_tool("csv_out", self.source, self.stations, self.details)
        self.assertEqual(result.returncode, 0, result.stderr)
        for field in ("--name", "names", "attribution", "links", "water", "stations.names",
                      "stations.zone", "lines.short", "lines.mode"):
            self.assertIn(field, result.stderr)
        imported = run_tool("csv_import", self.stations, self.details, "--name", network["name"])
        self.assertEqual(imported.returncode, 0, imported.stderr)
        self.assertEqual(json.loads(imported.stdout), example())

        help_text = run_tool("csv_out", "--help")
        self.assertEqual(help_text.returncode, 0, help_text.stderr)
        for path in (self.stations, self.details):
            for row in path.read_text(encoding="utf-8").splitlines():
                self.assertIn(row, help_text.stdout)

    def assert_rejected(self, stations, details, reason):
        original = self.source.read_bytes()
        result = run_tool("csv_out", self.source, stations, details)
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(result.stdout, "")
        self.assertNotIn("Traceback", result.stderr)
        self.assertIn(reason, result.stderr)
        self.assertEqual(self.source.read_bytes(), original)
        self.assertFalse(self.stations.exists())
        self.assertFalse(self.details.exists())

    def test_reject_duplicate_ids_within_each_table(self):
        for table in ("stations", "lines"):
            with self.subTest(table=table):
                network = example()
                network[table].append(network[table][0])
                self.source.write_text(json.dumps(network), encoding="utf-8")
                self.assert_rejected(self.stations, self.details, "duplicate")

    def test_reject_unrepresentable_or_invalid_networks(self):
        for table, changes, reason in (
            ("lines", {"paths": []}, "without paths"),
            ("lines", {"paths": [["01", "02"], []]}, "empty path"),
            ("lines", {"paths": [["01", "01"], ["02"]]}, "distinct stations"),
            ("lines", {"paths": [["01", "missing"]]}, "unknown station"),
            ("lines", {"paths": ["01"]}, "array"),
            ("lines", {"color": "#ABC"}, "color"),
            ("lines", {"name": "bad\x00"}, "name"),
            ("stations", {"id": " \ufeff"}, "id"),
            ("stations", {"lon": True}, "lon"),
            ("stations", {"lat": 91}, "lat"),
            ("stations", {"name": "x" * (csv.field_size_limit() + 1)}, "field size"),
        ):
            with self.subTest(table=table, reason=reason):
                network = example()
                network[table][0].update(changes)
                self.source.write_text(json.dumps(network), encoding="utf-8")
                self.assert_rejected(self.stations, self.details, reason)

    def test_reject_bad_json(self):
        self.source.write_text('{"name": "one", "name": "two"}', encoding="utf-8")
        self.assert_rejected(self.stations, self.details, "duplicate JSON key")

    def test_outputs_must_be_new_and_distinct(self):
        self.source.write_text(json.dumps(example()), encoding="utf-8")
        self.assert_rejected(self.stations, self.stations, "different")
        existing = self.source.with_name("existing.csv")
        existing.write_bytes(b"keep me")
        for stations, details in (
            (self.source, self.details),
            (self.stations, self.source),
            (self.stations, existing),
        ):
            with self.subTest(stations=stations, details=details):
                self.assert_rejected(stations, details, "already exists")
                self.assertEqual(existing.read_bytes(), b"keep me")


if __name__ == "__main__":
    unittest.main()
