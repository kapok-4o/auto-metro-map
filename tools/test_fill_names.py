"""Run python3 -B tools/test_fill_names.py from the repository root."""

import csv
import json
import subprocess
import sys
import tempfile
import unittest
from copy import deepcopy
from pathlib import Path


HEADER = ["station_id", "source", "language", "translation"]


class FillNamesTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(dir=".")
        self.addCleanup(temp.cleanup)
        self.directory = Path(temp.name)
        self.network = self.directory / "network.json"
        self.table = self.directory / "names.csv"
        self.output = self.directory / "filled.json"
        self.data = {
            "name": "示例",
            "names": {"en-GB": "Demo"},
            "attribution": "Test data",
            "stations": [
                {"id": "01", "name": "东门", "lon": 1, "lat": 2,
                 "names": {"en": "East", "en-gb": "Gate", "en-GB": " \t\u3000"}, "zone": 2},
                {"id": "1", "name": "东门", "lon": 3, "lat": 4},
            ],
            "lines": [{"id": "R", "name": "红线", "color": "#cc0000", "paths": [["1", "01"]]}],
            "links": [["01", "1"]],
            "water": [{"kind": "river", "name": "河", "names": {"en": "River"}, "points": [[1, 2], [3, 4]]}],
            "extra": [None, {"preserve": True}],
        }
        self.write_network()

    def write_network(self):
        self.network.write_text(json.dumps(self.data, ensure_ascii=False), encoding="utf-8-sig")

    def write_csv(self, *rows):
        with self.table.open("w", encoding="utf-8-sig", newline="") as stream:
            csv.writer(stream).writerows([HEADER, *rows])

    def run_cli(self, *options, network=None):
        return subprocess.run(
            [sys.executable, "-B", "tools/fill_names.py", network or self.network, self.table, *options],
            capture_output=True, encoding="utf-8",
        )

    def assert_rejected(self, result, *messages):
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(result.stdout, "")
        self.assertNotIn("Traceback", result.stderr)
        for message in messages:
            self.assertIn(message, result.stderr)
        self.assertFalse(self.output.exists())

    def test_preview_counts_distinct_fills_and_skipped_rows_without_writing(self):
        row = ["01", "东门", "en-GB", "East Gate"]
        self.write_csv(row, row, ["01", "东门", "en", "East"], ["1", "东门", "en-GB", "East Door"])
        before = {path: path.read_bytes() for path in self.directory.iterdir()}
        result = self.run_cli("--dry-run")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("would fill 2, skipped 2", result.stdout)
        self.assertIn("East Gate", result.stdout)
        self.assertIn("East Door", result.stdout)
        self.assertEqual({path: path.read_bytes() for path in self.directory.iterdir()}, before)

    def test_exact_keys_quoted_text_and_second_application(self):
        original = '广场,"北"\r\n入口'
        translated = ' Square, "North"\nEntrance '
        self.data["stations"].append({"id": "x", "name": original, "lon": 5, "lat": 6})
        self.write_network()
        row = ["x", original, "en-GB", translated]
        self.write_csv(
            row, ["01", "东门", "en-GB", "East Gate"], ["1", "东门", "en-GB", "East Door"],
            ["01", "东门", "zh-Hant-TW", "東門"], ["01", "东门", "zh", "东门"], row,
            ["01", "东门", "en", "East"],
        )
        before = self.network.read_bytes(), self.table.read_bytes()
        result = self.run_cli("--output", self.output)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("filled 5, skipped 2", result.stdout)
        expected = deepcopy(self.data)
        a, b, c = expected["stations"]
        a["names"].update({"en-GB": "East Gate", "zh-Hant-TW": "東門", "zh": "东门"})
        b["names"] = {"en-GB": "East Door"}
        c["names"] = {"en-GB": translated}
        first = self.output.read_bytes()
        self.assertEqual(json.loads(first), expected)
        second = self.directory / "again.json"
        result = self.run_cli("--output", second, network=self.output)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("filled 0, skipped 7", result.stdout)
        self.assertEqual(second.read_bytes(), first)
        self.assertEqual(self.output.read_bytes(), first)
        self.assertEqual((self.network.read_bytes(), self.table.read_bytes()), before)

    def test_matching_only_table_preserves_original_json_formatting(self):
        self.table.write_text(",".join(HEADER) + "\n01,东门,en,East\n", encoding="utf-8")
        original = self.network.read_bytes()
        result = self.run_cli("-o", self.output)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("filled 0, skipped 1", result.stdout)
        self.assertEqual(self.output.read_bytes(), original)

    def test_all_conflicts_use_physical_start_lines_and_prevent_output(self):
        self.write_csv(
            ["1", "东门", "en", "East\nDoor"],
            ["01", "东门 ", "en", "East"],  # Even an existing match needs a current source.
            ["x", "东门", "en", "East"],
            ["1", "东门", "en", "Other"],
            ["01", "东门", "en", "East "],
            ["1", "旧名", "en", "East\nDoor"],
        )
        before = self.network.read_bytes(), self.table.read_bytes()
        for options in [("--output", self.output), ("--dry-run",)]:
            with self.subTest(options=options):
                self.assert_rejected(
                    self.run_cli(*options),
                    "names.csv:4: source mismatch", "names.csv:5: unknown station",
                    "names.csv:6: conflicting", "names.csv:2", "names.csv:7: existing translation",
                    "names.csv:8: source mismatch",
                )
                self.assertEqual((self.network.read_bytes(), self.table.read_bytes()), before)

    def test_refuses_to_replace_either_input_or_an_existing_file(self):
        self.write_csv(["1", "东门", "en", "East"])
        existing = self.directory / "existing.json"
        existing.write_bytes(b"keep")
        for path in [self.network, self.table, existing]:
            with self.subTest(path=path):
                before = path.read_bytes()
                self.assert_rejected(self.run_cli("--output", path), "exists")
                self.assertEqual(path.read_bytes(), before)

    def test_rejects_bad_csv_without_losing_earlier_diagnostics(self):
        self.table.write_bytes(b"id,name,lines,reason\n")
        self.assert_rejected(self.run_cli("--output", self.output), "names.csv:1: expected header")
        header = (",".join(HEADER) + "\n").encode()
        rows = "1,东门,en,East\n1,东门, ,East\n1,东门,fr,\u3000\n\n".encode()
        for bad_row, reason in [
            (b"1,x,en\n", "columns"),
            (b'1,x,en,"open\n', "invalid CSV"),
            (b"1,x,en,bad\xff\n", "invalid character in translation"),
            (b"1,x,en,bad\x00\n", "invalid character in translation"),
        ]:
            with self.subTest(bad_row=bad_row):
                self.table.write_bytes(header + rows + bad_row)
                self.assert_rejected(
                    self.run_cli("--output", self.output),
                    "names.csv:3: invalid language", "names.csv:4: blank translation",
                    "names.csv:6:", reason,
                )

    def test_rejects_ambiguous_network_or_non_string_translations(self):
        self.write_csv(["1", "东门", "en", "East"])
        station = self.data["stations"][1]
        for change, reason in [
            ({"id": "01"}, "duplicate station id"),
            ({"name": None}, "name"),
            ({"names": []}, "names"),
            ({"names": {"en": None}}, "names"),
        ]:
            with self.subTest(change=change):
                self.data["stations"][1] = {**station, **change}
                self.write_network()
                self.assert_rejected(self.run_cli("--output", self.output), "stations[1]", reason)


if __name__ == "__main__":
    unittest.main()
