"""Run from the repository root with python3 -B tools/test_operator_cut.py."""

import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

if __package__:
    from . import check, shrink_case
else:
    import check
    import shrink_case


def network():
    stops = [
        ("a", "Park"), ("b", "Park"), ("hub", "Junction"), ("spur", "Pier"),
        ("x", "Oak"), ("y", "Elm"), ("z", "Lake"), ("unused", "Depot"),
    ]
    return {
        "name": "Bay",
        "names": {"zh-Hans": "海湾"},
        "attribution": "Bay open data",
        "water": [{"kind": "river", "name": "Brook", "points": [[0, 0], [1, 2]]}],
        "source": {"edition": 3},
        "stations": [
            {"id": key, "name": name, "names": {"local": key}, "lon": i, "lat": 1}
            for i, (key, name) in enumerate(stops)
        ],
        "lines": [
            {"id": "01", "name": "Rapid", "color": "#112233", "paths": [["a", "hub"], ["a", "spur"]]},
            {"id": "1", "name": "Rapid", "color": "#112233", "paths": [["hub", "b"]]},
            {"id": "R", "name": "Ring", "names": {"zh-Hans": "环线"}, "short": "O", "mode": "rail",
             "color": "#abcdef", "paths": [["x", "y", "z", "x"]]},
        ],
        "links": [["a", "b"], ["a", "hub"], ["x", "y"], ["unused", "b"], ["spur", "a"]],
    }


CSV = 'line_id,operator\nR,"东,线"\n01,West\n1,"东,线"\nR,West\n'
COMMAND = [sys.executable, "-B", "tools/operator_cut.py"]


def read(path):
    return json.loads(path.read_text(encoding="utf-8"))


class OperatorCutTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(dir=".")
        self.addCleanup(temp.cleanup)
        root = Path(temp.name)
        self.source = root / "network.json"
        self.table = root / "operators.csv"
        self.output = root / "out"
        self.source.write_text(json.dumps(network()), encoding="utf-8")
        self.table.write_text(CSV, encoding="utf-8")

    def run_cut(self, output=None):
        before = self.source.read_bytes(), self.table.read_bytes()
        result = subprocess.run([*COMMAND, self.source, self.table, output or self.output],
                                capture_output=True, text=True)
        self.assertEqual((self.source.read_bytes(), self.table.read_bytes()), before)
        self.assertNotIn("Traceback", result.stderr)
        return result

    def cut(self):
        result = self.run_cut()
        self.assertEqual(result.returncode, 0, result.stderr)
        manifest = read(self.output / "manifest.json")
        union = set()
        for row in manifest["operators"]:
            part = read(self.output / row["file"])
            shrink_case.check_network(part)  # Includes all path and walking references.
            self.assertEqual(row["line_ids"], [line["id"] for line in part["lines"]])
            self.assertEqual(row["station_count"], len(part["stations"]))
            self.assertEqual(row["link_count"], len(part["links"]))
            union.update(row["line_ids"])
        self.assertEqual(union, {line["id"] for line in read(self.source)["lines"]})
        return manifest

    def reject(self, message):
        result = self.run_cut()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(message, result.stderr)
        self.assertFalse(self.output.exists())

    def test_joint_ring_and_namesakes(self):
        manifest = self.cut()
        self.assertEqual([row["operator"] for row in manifest["operators"]], ["West", "东,线"])
        original = network()
        for key in ("name", "names", "attribution"):
            self.assertEqual(manifest[key], original[key])
        for index, row in enumerate(manifest["operators"]):
            part = read(self.output / row["file"])
            self.assertEqual(part["lines"], [original["lines"][index], original["lines"][2]])
            served = {s for line in part["lines"] for path in line["paths"] for s in path}
            self.assertEqual(part["stations"], [s for s in original["stations"] if s["id"] in served])
            self.assertIn("hub", served)
            for key in ("name", "names", "attribution", "water", "source"):
                self.assertEqual(part[key], original[key])
            report = check.check_network(part, {"lines": 2, "stations": len(served)})
            self.assertEqual(report["errors"], [])
            self.assertEqual(report["summaries"][1]["kind"], "single_ring")

    def test_internal_crossing_and_unserved_walks(self):
        data = network()
        data["links"].extend([["b", "a"], ["x", "x"]])
        self.source.write_text(json.dumps(data), encoding="utf-8")
        manifest = self.cut()
        self.assertEqual(read(self.output / "001.json")["links"],
                         [["a", "hub"], ["x", "y"], ["spur", "a"], ["x", "x"]])
        self.assertEqual(read(self.output / "002.json")["links"], [["x", "y"], ["x", "x"]])
        self.assertEqual(manifest["cross_operator_links"], [
            {"stations": ["a", "b"], "operators": [[1], [2]], "retained_by": []},
            {"stations": ["a", "hub"], "operators": [[1], [1, 2]], "retained_by": [1]},
            {"stations": ["x", "y"], "operators": [[1, 2], [1, 2]], "retained_by": [1, 2]},
        ])

    def test_operator_names_are_data_and_csv_order_is_irrelevant(self):
        table = CSV.replace("West", "../west") + "01,../west\n"
        self.table.write_text(table, encoding="utf-8-sig")
        manifest = self.cut()
        self.assertEqual([(row["id"], row["operator"], row["file"]) for row in manifest["operators"]],
                         [(1, "../west", "001.json"), (2, "东,线", "002.json")])
        self.assertEqual(manifest["operators"][0]["line_ids"], ["01", "R"])
        self.assertEqual({p.name for p in self.output.iterdir()}, {"001.json", "002.json", "manifest.json"})
        first = self.output
        self.output = first.with_name("again")
        header, *rows = table.splitlines()
        self.table.write_text("\n".join([header, *reversed(rows)]), encoding="utf-8")
        self.cut()
        for path in first.iterdir():
            self.assertEqual(path.read_bytes(), (self.output / path.name).read_bytes())

    def test_same_name_in_one_network_without_walks(self):
        data = network()
        del data["links"]
        self.source.write_text(json.dumps(data), encoding="utf-8")
        self.table.write_text(CSV + "1,West\n", encoding="utf-8")
        manifest = self.cut()
        self.assertEqual(manifest["cross_operator_links"], [])
        west = read(self.output / "001.json")
        self.assertEqual([s["id"] for s in west["stations"] if s["name"] == "Park"], ["a", "b"])

    def test_missing_unknown_and_malformed_assignments(self):
        for text, message in [
            (CSV.replace("01,West\n", ""), "unassigned line IDs: '01'"),
            (CSV + "Rapid,West\n", "operators.csv:6: unknown line ID 'Rapid'"),
            (CSV + "1,  \n", "blank operator"),
            (CSV + "1,West,East\n", "expected 2 columns"),
            (CSV + '1,"West', "invalid CSV"),
            ("line,operator\n", "expected header line_id,operator"),
        ]:
            with self.subTest(message=message):
                self.table.write_text(text, encoding="utf-8")
                self.reject(message)

    def test_bad_network_never_leaves_a_partial_cut(self):
        for table, index, change, message in [
            ("lines", 1, {"id": "01"}, "duplicate ID"),
            ("stations", 1, {"id": "a"}, "duplicate ID"),
            ("lines", 2, {"paths": [["x", "unknown"]]}, "unknown station"),
            ("links", 3, ["unused", "unknown"], "unknown station"),
            ("links", 3, ["unused"], "two station IDs"),
        ]:
            with self.subTest(table=table, change=change):
                data = network()
                if table == "links":
                    data[table][index] = change
                else:
                    data[table][index].update(change)
                self.source.write_text(json.dumps(data), encoding="utf-8")
                self.reject(message)

    def test_every_operator_needs_a_drawable_path(self):
        data = network()
        data["lines"][2]["paths"] = [["x"], ["y", "y"]]
        self.source.write_text(json.dumps(data), encoding="utf-8")
        self.table.write_text(CSV + "R,Local\n", encoding="utf-8")
        self.reject("operator 'Local': no path connects two distinct stations")

    def test_serialization_failure_in_second_network_leaves_no_files(self):
        data = network()
        # Only the second operator has this out-of-range number in extra metadata.
        data["lines"][1]["extra"] = "overflow"
        raw = json.dumps(data).replace('"overflow"', '1e999')
        self.source.write_text(raw, encoding="utf-8")
        before = set(self.output.parent.iterdir())
        self.reject("error:")
        self.assertEqual(set(self.output.parent.iterdir()), before)

    def test_no_overwrite_of_either_input_or_previous_output(self):
        self.cut()
        before = {p.name: p.read_bytes() for p in self.output.iterdir()}
        for target in (self.source, self.table, self.output):
            with self.subTest(target=target.name):
                result = self.run_cut(target)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("new directory", result.stderr)
        self.assertEqual({p.name: p.read_bytes() for p in self.output.iterdir()}, before)

    def test_help_includes_example(self):
        result = subprocess.run([*COMMAND, "--help"], capture_output=True, text=True)
        self.assertEqual(result.returncode, 0)
        self.assertIn("examples/tiny.json operators.csv by-operator", result.stdout)
        self.assertIn("line_id,operator", result.stdout)
        self.assertIn("manifest.json", result.stdout)


if __name__ == "__main__":
    unittest.main()
