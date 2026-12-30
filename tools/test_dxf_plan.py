"""Read back the ASCII DXF emitted by the command line exporter."""

import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


SCRIPT = Path(__file__).with_name("dxf_plan.py")


def small_map():
    return {
        "name": "Test",
        "attribution": "",
        "lines": [
            {"id": "东/西", "name": "Same", "short": "1", "color": "#ff0000", "mode": "metro"},
            {"id": "B:*?", "name": "Same", "short": "1", "color": "#0000ff", "mode": "rail"},
        ],
        "tracks": [
            {"lines": [1, 0], "points": [[-2, 1], [-1, 0], [-1, 0], [1.5, 0]]},
            {"lines": [1], "points": [[1.5, 0], [1.5, -2]]},
        ],
        "stations": [
            {"id": "a", "lines": [0, 1], "at": [-2, 1]},
            {"id": "b", "lines": [0, 1], "at": [1.5, 0]},
            {"id": "c", "lines": [1], "at": [1.5, -2]},
        ],
        "labels": [{"station": "a", "at": [-3, 1], "text": ["A"], "angle": 0, "anchor": "end"}],
    }


def export(drawing, *args):
    return subprocess.run(
        [sys.executable, "-B", SCRIPT, "-", *args],
        input=json.dumps(drawing).encode(), capture_output=True,
    )


def read_records(data):
    """Group code/value pairs into records, each starting with group 0."""
    rows = data.decode("ascii").splitlines()
    if len(rows) % 2:
        raise ValueError("unpaired group code")
    records = []
    for i in range(0, len(rows), 2):
        code, value = int(rows[i]), rows[i + 1].strip()
        if code == 0:
            records.append((value, {}))
        else:
            fields = records[-1][1]
            if code in fields:
                raise ValueError(f"duplicate code {code} in {records[-1][0]}")
            fields[code] = value
    return records


class DxfPlanTests(unittest.TestCase):
    def test_r12_layers_and_line_ids(self):
        drawing = small_map()
        # A line with no track still has its own layer. An ID cannot add a row.
        drawing["lines"].append(dict(drawing["lines"][0], id="C\t3\nX"))
        result = export(drawing)
        self.assertEqual(result.returncode, 0, result.stderr)
        records = read_records(result.stdout)
        self.assertEqual(records[0], ("SECTION", {2: "HEADER", 9: "$ACADVER", 1: "AC1009"}))
        start = records.index(("SECTION", {2: "TABLES"}))
        end = records.index(("ENDSEC", {}), start)
        tables = records[start + 1:end]
        header = tables.index(("TABLE", {2: "LAYER", 70: "5"}))
        layers = tables[header + 1:tables.index(("ENDTAB", {}), header)]
        self.assertCountEqual([fields[2] for kind, fields in layers if kind == "LAYER"],
                              ["0", "STATIONS", "LINE_001", "LINE_002", "LINE_003"])
        legend = []
        for row in result.stderr.decode().splitlines():
            layer, line_id = row.split("\t")
            legend.append((layer, json.loads(line_id)))
        self.assertEqual(legend, [("LINE_001", "东/西"), ("LINE_002", "B:*?"), ("LINE_003", "C\t3\nX")])

    def test_shared_track_and_station_centres(self):
        result = export(small_map(), "--units-per-cell", "2.5")
        self.assertEqual(result.returncode, 0, result.stderr)
        records = read_records(result.stdout)
        self.assertEqual(records[-2:], [("ENDSEC", {}), ("EOF", {})])
        start = records.index(("SECTION", {2: "ENTITIES"}))
        segments, circles = [], []
        for kind, fields in records[start + 1:-2]:
            origin = float(fields[10]), float(fields[20])
            self.assertEqual(float(fields[30]), 0)
            if kind == "LINE":
                self.assertEqual(float(fields[31]), 0)
                segments.append((fields[8], origin, (float(fields[11]), float(fields[21]))))
            elif kind == "CIRCLE":
                circles.append((fields[8], origin, float(fields[40])))
            else:
                self.fail(f"unexpected entity {kind}")
        self.assertCountEqual(segments, [
            ("LINE_001", (-5, -2.5), (-2.5, 0)),
            ("LINE_001", (-2.5, 0), (3.75, 0)),
            ("LINE_002", (-5, -2.5), (-2.5, 0)),
            ("LINE_002", (-2.5, 0), (3.75, 0)),
            ("LINE_002", (3.75, 0), (3.75, 5)),
        ])
        self.assertCountEqual(circles, [
            ("STATIONS", (-5, -2.5), 0.25),
            ("STATIONS", (3.75, 0), 0.25),
            ("STATIONS", (3.75, 5), 0.25),
        ])

    def assert_rejected(self, result, message):
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(result.stdout, b"")
        self.assertIn(message, result.stderr.decode())
        self.assertNotIn(b"Traceback", result.stderr)
        self.assertNotIn(b"LINE_001", result.stderr)

    def test_invalid_scale(self):
        for scale in ("0", "-0.5", "nan", "inf"):
            with self.subTest(scale=scale):
                self.assert_rejected(export(small_map(), "--units-per-cell", scale), "units per cell")

    def test_bad_indices_in_late_records(self):
        for key in ("tracks", "stations"):
            for bad in (-1, 2, True, 1.0, "0"):
                with self.subTest(key=key, index=bad):
                    drawing = small_map()
                    drawing[key][-1]["lines"].append(bad)
                    self.assert_rejected(export(drawing), "line index")

    def test_nonfinite_coordinates_and_scaling_overflow(self):
        for bad in (float("nan"), float("inf"), -float("inf"), 1e308):
            with self.subTest(coordinate=bad):
                drawing = small_map()
                drawing["tracks"][-1]["points"][-1][0] = bad
                self.assert_rejected(export(drawing, "--scale", "2"), "tracks[1].points[1]")
                drawing = small_map()
                drawing["stations"][-1]["at"][1] = bad
                self.assert_rejected(export(drawing, "--scale", "2"), "stations[2].at")

    def test_input_cannot_be_overwritten(self):
        with tempfile.TemporaryDirectory(dir=SCRIPT.parent) as folder:
            source = Path(folder) / "drawing.json"
            original = json.dumps(small_map()).encode()
            source.write_bytes(original)
            result = subprocess.run([sys.executable, "-B", SCRIPT, source, source], capture_output=True)
            self.assert_rejected(result, "different output")
            self.assertEqual(source.read_bytes(), original)

    def test_file_output_only_replaces_a_drawing_on_success(self):
        with tempfile.TemporaryDirectory(dir=SCRIPT.parent) as folder:
            source = Path(folder) / "drawing.json"
            target = Path(folder) / "plan.dxf"
            drawing = small_map()
            source.write_text(json.dumps(drawing), encoding="utf-8")
            result = subprocess.run([sys.executable, "-B", SCRIPT, source, target], capture_output=True)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(result.stdout, b"")
            original = target.read_bytes()
            circles = [fields for kind, fields in read_records(original) if kind == "CIRCLE"]
            self.assertEqual((float(circles[0][10]), float(circles[0][20])), (-2, -1))

            drawing["stations"][-1]["at"] = [0, float("nan")]
            self.assert_rejected(export(drawing, target), "stations[2].at")
            self.assertEqual(target.read_bytes(), original)
            self.assert_rejected(export(drawing, Path(folder) / "bad.dxf"), "stations[2].at")
            self.assertCountEqual(Path(folder).iterdir(), [source, target])


if __name__ == "__main__":
    unittest.main()
