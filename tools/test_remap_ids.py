"""Run python3 -B tools/test_remap_ids.py from the repository root."""

import csv
import json
import subprocess
import sys
import tempfile
import unittest
from copy import deepcopy
from pathlib import Path


class RemapIdsTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(dir=".")
        self.addCleanup(temp.cleanup)
        self.directory = Path(temp.name)
        self.source = self.directory / "network.json"
        self.stations = self.directory / "stations.csv"
        self.lines = self.directory / "lines.csv"
        self.output = self.directory / "new.json"
        self.network = {
            "name": "1", "names": {"en": "2"}, "attribution": "3",
            "stations": [
                {"id": "1", "name": "东门", "names": {"en": "1"}, "lon": 1, "lat": 2},
                {"id": "2", "name": "东门", "names": {"en": "3"}, "lon": 2, "lat": 3},
                {"id": "3", "name": "2", "lon": 3, "lat": 4},
                {"id": "10", "name": "1", "lon": 4, "lat": 5},
            ],
            "lines": [
                {"id": "1", "name": "2", "short": "1", "color": "#112233",
                 "paths": [["1", "2", "3", "2", "1"], ["10", "1"]]},
                {"id": "3", "name": "1", "names": {"en": "3"}, "color": "#445566",
                 "paths": [["3", "1", "10", "3"]]},
            ],
            "links": [["1", "3"], ["10", "2"], ["2", "2"]],
            "water": [{"kind": "river", "name": "1", "points": [[1, 2], [3, 4]]}],
            "extra": {"id": "1", "paths": [["2"]], "links": [["3", "1"]]},
        }
        self.source.write_text(json.dumps(self.network, ensure_ascii=False), encoding="utf-8-sig")

    def table(self, path, *pairs):
        with path.open("w", encoding="utf-8-sig", newline="") as stream:
            csv.writer(stream).writerows([("old", "new"), *pairs])

    def run_cli(self, *args, source=None):
        return subprocess.run(
            [sys.executable, "-B", "tools/remap_ids.py", source or self.source, *args],
            capture_output=True, encoding="utf-8",
        )

    def assert_rejected(self, args, *messages):
        before = {p: p.read_bytes() for p in self.directory.iterdir()}
        result = self.run_cli(*args)
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(result.stdout, "")
        self.assertNotIn("Traceback", result.stderr)
        for message in messages:
            self.assertIn(message, result.stderr)
        self.assertEqual({p: p.read_bytes() for p in self.directory.iterdir()}, before)

    def test_station_cycle_and_independent_line_swap_round_trip(self):
        self.table(self.stations, ("1", "2"), ("2", "3"), ("3", "1"))
        self.table(self.lines, ("1", "3"), ("3", "1"))
        before = {p: p.read_bytes() for p in self.directory.iterdir()}
        options = ("--stations", self.stations, "--lines", self.lines)
        result = self.run_cli(*options, "--output", self.output)
        self.assertEqual(result.returncode, 0, result.stderr)
        expected = deepcopy(self.network)
        for station, key in zip(expected["stations"], ["2", "3", "1", "10"]):
            station["id"] = key
        first, second = expected["lines"]
        first["id"], second["id"] = "3", "1"
        first["paths"] = [["2", "3", "1", "3", "2"], ["10", "2"]]
        second["paths"] = [["1", "2", "10", "1"]]
        expected["links"] = [["2", "1"], ["10", "3"], ["3", "3"]]
        self.assertEqual(json.loads(self.output.read_bytes()), expected)
        self.assertEqual({p: p.read_bytes() for p in before}, before)

        inverse = self.directory / "inverse.csv"
        self.table(inverse, ("2", "1"), ("3", "2"), ("1", "3"))
        restored = self.directory / "restored.json"
        result = self.run_cli("--stations", inverse, "--lines", self.lines,
                              "-o", restored, source=self.output)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(restored.read_bytes()), self.network)

    def test_preview_counts_each_original_call_and_link_endpoint_without_writing(self):
        self.table(self.stations, ("1", "2"), ("2", "3"), ("3", "1"), ("10", "10"))
        self.table(self.lines, ("1", "3"), ("3", "1"))
        before = {p: p.read_bytes() for p in self.directory.iterdir()}
        result = self.run_cli("--stations", self.stations, "--lines", self.lines, "--dry-run")
        self.assertEqual(result.returncode, 0, result.stderr)
        report = json.loads(result.stdout)
        self.assertEqual(report["stations"], [
            {"old": "1", "new": "2", "paths": 4, "links": 1, "references": 5},
            {"old": "2", "new": "3", "paths": 2, "links": 3, "references": 5},
            {"old": "3", "new": "1", "paths": 3, "links": 1, "references": 4},
        ])
        self.assertEqual(report["lines"], [
            {"old": "1", "new": "3", "references": 0},
            {"old": "3", "new": "1", "references": 0},
        ])
        self.assertEqual(report["changes"], {"station_ids": 3, "line_ids": 2, "paths": 9, "links": 5})
        self.assertEqual({p: p.read_bytes() for p in self.directory.iterdir()}, before)

    def test_open_chain_preserves_quoted_ids_and_absent_links(self):
        del self.network["links"]
        self.source.write_text(json.dumps(self.network), encoding="utf-8")
        new = ' 01,"站"\n北 '
        self.table(self.stations, ("1", "2"), ("2", new))
        result = self.run_cli("--stations", self.stations, "-o", self.output)
        self.assertEqual(result.returncode, 0, result.stderr)
        updated = json.loads(self.output.read_bytes())
        self.assertNotIn("links", updated)
        self.assertEqual([s["id"] for s in updated["stations"]], ["2", new, "3", "10"])
        self.assertEqual(updated["lines"][0]["id"], "1")
        self.assertEqual(updated["lines"][0]["paths"][0], ["2", new, "3", new, "2"])

    def test_line_only_can_take_an_existing_station_id(self):
        self.table(self.lines, ("1", "10"))
        result = self.run_cli("--lines", self.lines, "-o", self.output)
        self.assertEqual(result.returncode, 0, result.stderr)
        expected = deepcopy(self.network)
        expected["lines"][0]["id"] = "10"
        self.assertEqual(json.loads(self.output.read_bytes()), expected)

    def test_schema_nonblank_id_can_be_used_in_both_directions(self):
        # U+0085 is not one of the whitespace characters in the ID schema.
        self.table(self.stations, ("1", "\x85"))
        result = self.run_cli("--stations", self.stations, "-o", self.output)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(self.output.read_bytes())["stations"][0]["id"], "\x85")
        self.table(self.stations, ("\x85", "1"))
        restored = self.directory / "restored.json"
        result = self.run_cli("--stations", self.stations, "-o", restored, source=self.output)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(restored.read_bytes()), self.network)

    def test_conflicts_in_both_tables_report_physical_lines_in_both_modes(self):
        self.table(self.stations, ("1", "new\nid"), ("missing", "X"), ("2", "new\nid"),
                   ("3", "10"), ("10", "\ufeff \u3000"))
        self.table(self.lines, ("2", "missing"), ("3", "1"))
        for mode in [("--dry-run",), ("--output", self.output)]:
            with self.subTest(mode=mode):
                self.assert_rejected(
                    ("--stations", self.stations, "--lines", self.lines, *mode),
                    "stations.csv:4: unknown station", "stations.csv:5: duplicate target",
                    "stations.csv:2", "stations.csv:7: existing station",
                    "stations.csv:8: blank target", "lines.csv:2: unknown line",
                    "lines.csv:3: existing line",
                )

    def test_bad_rows_and_duplicate_sources(self):
        for body, reason in [
            ("from,to\n1,2\n", "1: expected header"),
            ("old,new\n1,\n", "2: blank target"),
            ("old,new\n1,X\n1,Y\n", "3: duplicate source"),
            ("old,new\n1,X\n3,X\n", "3: duplicate target"),
            ("old,new\n1,2\n2,2\n", "3: duplicate target"),
            ("old,new\n\n3,x,y\n", "3: expected 2 columns"),
            ("old,new\n1,a\x00b\n", "2: invalid character"),
        ]:
            with self.subTest(reason=reason):
                self.stations.write_text(body, encoding="utf-8")
                self.assert_rejected(("--stations", self.stations, "-o", self.output),
                                     "stations.csv:" + reason)

    def test_cannot_replace_inputs_or_another_existing_file(self):
        self.table(self.stations, ("1", "X"))
        self.table(self.lines, ("1", "Y"))
        self.output.write_bytes(b"keep")
        for path in [self.source, self.stations, self.lines, self.output]:
            with self.subTest(path=path):
                self.assert_rejected(("--stations", self.stations, "--lines", self.lines, "-o", path),
                                     "exists")

    def test_original_ids_and_references_must_be_unambiguous_before_changes(self):
        self.table(self.stations, ("1", "X"))
        for field, message in [
            ("stations", "stations[1].id"),
            ("lines", "lines[1].id"),
            ("paths", "lines[0].paths[0][0]"),
            ("links", "links[0][1]"),
        ]:
            with self.subTest(field=field):
                network = deepcopy(self.network)
                if field == "paths":
                    network["lines"][0]["paths"][0][0] = "X"
                elif field == "links":
                    network["links"][0][1] = "X"
                else:
                    network[field][1]["id"] = "1"
                self.source.write_text(json.dumps(network), encoding="utf-8")
                self.assert_rejected(("--stations", self.stations, "-o", self.output), message)

    def test_preview_and_creation_are_mutually_exclusive(self):
        self.table(self.lines, ("1", "X"))
        self.assert_rejected(("--lines", self.lines, "--dry-run", "-o", self.output), "--dry-run")


if __name__ == "__main__":
    unittest.main()
