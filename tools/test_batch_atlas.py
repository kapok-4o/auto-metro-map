"""Command-line tests for batch_atlas.py. Never build draw."""

from html.parser import HTMLParser
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
import xml.etree.ElementTree as ET


ROOT = Path(__file__).resolve().parents[1]
ATLAS = ROOT / "tools/batch_atlas.py"
FAKE = """#!/usr/bin/env python3
import json
from pathlib import Path
import sys
import time

source, svg = map(Path, sys.argv[1:])
city = json.loads(source.read_text(encoding="utf-8"))
mode = city.get("mode")
with Path(__file__).with_name("calls").open("a", encoding="utf-8") as log:
    print(city["id"], file=log)
if mode != "missing":
    svg.write_text('<svg><title>' + city["id"] + '</title></svg>', encoding="utf-8")
if mode == "sleep":
    time.sleep(60)
if mode == "error":
    print("invalid <script> & path", file=sys.stderr)
    sys.exit(7)
if mode == "broken":
    print("not JSON")
    sys.exit()
if mode == "empty":
    svg.write_bytes(b"")
print(json.dumps(city["report"], indent=2))
"""


class Page(HTMLParser):
    def __init__(self, html):
        super().__init__()
        self.links = []
        self.tags = []
        self.text = []
        self.rows = []
        self.cell = None
        self.feed(html)
        self.close()

    def handle_starttag(self, tag, attrs):
        self.tags.append(tag)
        if tag == "tr":
            self.rows.append([])
        # The first row contains the column headings, so the first network is row 1.
        for key, value in attrs:
            if key in ("href", "src"):
                self.links.append((len(self.rows) - 1, value))
        if tag in ("th", "td"):
            self.cell = []

    def handle_data(self, data):
        self.text.append(data)
        if self.cell is not None:
            self.cell.append(data)

    def handle_endtag(self, tag):
        if tag in ("th", "td"):
            self.rows[-1].append("".join(self.cell).strip())
            self.cell = None


class AtlasTests(unittest.TestCase):
    def setUp(self):
        work = tempfile.TemporaryDirectory(dir=ROOT)
        self.addCleanup(work.cleanup)
        self.work = Path(work.name)
        self.draw = self.work / "fake draw"
        self.draw.write_text(FAKE, encoding="utf-8")
        self.draw.chmod(0o755)
        self.output = self.work / "my atlas"

    def run_atlas(self, *args):
        return subprocess.run(
            [sys.executable, "-B", ATLAS, "--draw", self.draw, "--out", self.output, *args],
            cwd=self.work, text=True, capture_output=True, timeout=30,
        )

    def city(self, folder, **changes):
        path = self.work / folder / "network.json"
        path.parent.mkdir()
        data = dict(id=folder, name='地铁 <script> & "Bay"', attribution=f"© {folder} <source>",
                    report=dict(stations=4, labelled=3, hard_violations=2, extra=folder))
        data.update(changes)
        path.write_text(json.dumps(data), encoding="utf-8")
        return path

    def check_page(self, *numbers):
        html = (self.output / "index.html").read_text(encoding="utf-8")
        page = Page(html)
        self.rows = page.rows[1:]
        expected = [(n, f"{n:03d}.{suffix}") for n in numbers for suffix in ("svg", "json")]
        self.assertEqual(page.links, expected)
        files = ["index.html"] + [link for _, link in page.links]
        self.assertCountEqual([entry.name for entry in self.output.iterdir()], files)
        for _, link in page.links:
            file = self.output / link
            self.assertTrue(file.is_file() and not file.is_symlink(), link)
            if file.suffix == ".svg":
                self.assertIn(ET.parse(file).getroot().tag, ("svg", "{http://www.w3.org/2000/svg}svg"))
            else:
                self.assertIsInstance(json.loads(file.read_bytes()), dict)
        self.assertNotIn("script", page.tags)
        self.assertNotIn("source", page.tags)
        return "".join(page.text)

    def test_same_name_keeps_both_maps_reports_and_credits(self):
        first = self.city("west side")
        second = self.city("east", report=dict(stations=7, labelled=2, hard_violations=0))
        listing = self.work / "lists" / "cities.txt"
        listing.parent.mkdir()
        listing.write_text("../west side/network.json\n\n../east/network.json\n", encoding="utf-8")
        originals = {path: path.read_bytes() for path in (first, second, listing)}
        result = self.run_atlas("--list", listing, "--title", "Maps <script> & routes")
        self.assertEqual(result.returncode, 0, result.stderr)
        text = self.check_page(1, 2)
        self.assertIn("Maps <script> & routes", text)
        self.assertEqual(text.count('地铁 <script> & "Bay"'), 2)
        self.assertEqual(len(self.rows), 2)
        self.assertEqual(self.rows[0][2:5], ["4", "2", "3/4 (75.0%)"])
        self.assertEqual(self.rows[1][2:5], ["7", "0", "2/7 (28.6%)"])
        for number, path in enumerate((first, second), 1):
            city = json.loads(originals[path])
            row = self.rows[number - 1]
            self.assertIn(city["attribution"], " ".join(row))
            self.assertIn(city["id"], (self.output / f"{number:03d}.svg").read_text(encoding="utf-8"))
            report = (self.output / f"{number:03d}.json").read_bytes()
            self.assertEqual(report, (json.dumps(city["report"], indent=2) + "\n").encode())
        for path, original in originals.items():
            self.assertEqual(path.read_bytes(), original)

    def test_failures_leave_no_partial_maps_and_keep_the_next_number(self):
        modes = ["sleep", "error", "broken", "missing", "empty", "ok"]
        paths = [self.city(mode, mode=mode) for mode in modes]
        result = self.run_atlas("--timeout", "3", *paths)
        self.assertEqual(result.returncode, 1, result.stderr)
        text = self.check_page(6)
        self.assertIn("invalid <script> & path", text)
        self.assertEqual((self.work / "calls").read_text(encoding="utf-8").splitlines(), modes)
        self.assertEqual(len(self.rows), len(paths))
        for row, reason in zip(self.rows, ["timed out", "status 7", "report", "SVG", "SVG"]):
            self.assertIn(reason, row[-1])
        self.assertIn("© ok", " ".join(self.rows[-1]))

    def test_rejects_invalid_counts_and_non_object_reports(self):
        bad = [[], {}, {"labelled": 1, "stations": 2, "hard_violations": True},
               {"labelled": 1, "stations": 2, "hard_violations": 0, "score": float("nan")},
               {"labelled": 4, "stations": 3, "hard_violations": 0},
               {"labelled": -1, "stations": 3, "hard_violations": 0},
               {"labelled": 2, "stations": "3", "hard_violations": 0}]
        paths = [self.city(str(i), report=report) for i, report in enumerate(bad)]
        result = self.run_atlas(*paths)
        self.assertEqual(result.returncode, 1, result.stderr)
        self.check_page()
        self.assertEqual(len(self.rows), len(bad))
        for row in self.rows:
            self.assertIn("report", row[-1])

    def test_bad_inputs_and_repeated_path(self):
        city = self.city("ok")
        broken = self.work / "bad <script>.json"
        broken.write_bytes(b"{")
        result = self.run_atlas(city, "missing.json", broken, city)
        self.assertEqual(result.returncode, 1, result.stderr)
        text = self.check_page(1, 4)
        self.assertIn("bad <script>.json", text)
        self.assertIn("missing.json", text)
        self.assertEqual(broken.read_bytes(), b"{")

    def test_refuses_existing_destination_and_invalid_arguments_before_drawing(self):
        city = self.city("ok")
        original = city.read_bytes()
        listing = self.work / "empty.txt"
        listing.write_bytes(b"\n")
        for args in [(), ("--list", listing), ("--timeout", "nan", city),
                     ("--timeout", "0", city), ("--list", listing, city)]:
            with self.subTest(args=args):
                self.assertEqual(self.run_atlas(*args).returncode, 2)
                self.assertFalse(self.output.exists())
        self.output.mkdir()
        for target in (self.output, city, city.parent):
            self.output = target
            self.assertEqual(self.run_atlas(city).returncode, 2)
        self.assertEqual(city.read_bytes(), original)
        self.assertFalse((self.work / "calls").exists())

    def test_missing_draw_does_not_create_an_atlas(self):
        self.draw = self.work / "missing"
        result = self.run_atlas(self.city("ok"))
        self.assertEqual(result.returncode, 2)
        self.assertIn("--draw", result.stderr)
        self.assertFalse(self.output.exists())

    def test_tiny_with_existing_draw(self):
        binaries = [ROOT / "target" / profile / "examples/draw" for profile in ("release", "debug")]
        self.draw = next((p for p in binaries if p.is_file() and os.access(p, os.X_OK)), None)
        if self.draw is None:
            self.skipTest("No prebuilt draw")
        tiny = ROOT / "examples/tiny.json"
        original = tiny.read_bytes()
        result = self.run_atlas(tiny)
        self.assertEqual(result.returncode, 0, result.stderr)
        text = self.check_page(1)
        network = json.loads(original)
        self.assertIn(network["name"], text)
        self.assertIn(network["attribution"], text)
        report = json.loads((self.output / "001.json").read_bytes())
        self.assertEqual(report["stations"], len(network["stations"]))
        self.assertEqual(self.rows[0][2:4], [str(report["stations"]), str(report["hard_violations"])])
        self.assertIn(f'{report["labelled"]}/{report["stations"]}', self.rows[0][4])
        self.assertIn(network["attribution"], (self.output / "001.svg").read_text(encoding="utf-8"))
        self.assertEqual(tiny.read_bytes(), original)


if __name__ == "__main__":
    unittest.main()
