"""Check print exports from the local draw and headless Chromium."""

import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import unittest
import xml.etree.ElementTree as ET
import zlib


ROOT = Path(__file__).resolve().parents[1]
DRAW = ROOT / "target/debug/examples/draw"
EXPORT = ROOT / "tools/export_map.py"
TINY = ROOT / "examples/tiny.json"


def stream(obj):
    header, raw = obj.split(b"stream\n", 1)
    data = raw[:int(re.search(rb"/Length\s+(\d+)", header)[1])]
    return zlib.decompress(data) if b"/FlateDecode" in header else data


def text_runs(page, content, objects):
    """Decode Skia's hex strings through each font's ToUnicode map."""
    fonts = {}
    for name, ref in re.findall(rb"/(F\d+) (\d+) 0 R", page):
        cmap = stream(objects[re.search(rb"/ToUnicode (\d+) 0 R", objects[ref])[1]])
        codes = {}
        for block in re.findall(rb"beginbfchar(.*?)endbfchar", cmap, re.S):
            for code, char in re.findall(rb"<(\w+)>\s*<(\w+)>", block):
                codes[int(code, 16)] = bytes.fromhex(char.decode()).decode("utf-16-be")
        for block in re.findall(rb"beginbfrange(.*?)endbfrange", cmap, re.S):
            for first, last, base in re.findall(rb"<(\w+)>\s*<(\w+)>\s*<(\w+)>", block):
                for n in range(int(first, 16), int(last, 16) + 1):
                    codes[n] = chr(int(base, 16) + n - int(first, 16))
        fonts[name] = len(re.search(rb"begincodespacerange\s*<(\w+)>", cmap)[1]), codes
    for run in re.findall(rb"\bBT\b(.*?)\bET\b", content, re.S):
        size, codes = fonts[re.search(rb"/(F\d+) [\d.]+ Tf", run)[1]]
        yield "".join(codes[int(s[i:i + size], 16)] for s in re.findall(rb"<(\w+)>", run)
                      for i in range(0, len(s), size))


def painted_rectangles(content):
    """Follow axis-aligned transforms up to the paper and SVG backgrounds."""
    sx, sy, tx, ty = 1, 1, 0, 0
    stack = []
    for line in content.splitlines():
        parts = line.split()
        if not parts:
            continue
        op = parts[-1]
        if op == b"q":
            stack.append((sx, sy, tx, ty))
        elif op == b"Q":
            sx, sy, tx, ty = stack.pop()
        elif op == b"cm":
            a, _, _, d, x, y = map(float, parts[:-1])
            sx, sy, tx, ty = sx * a, sy * d, tx + sx * x, ty + sy * y
        elif op == b"rg":
            color = bytes(round(float(v) * 255) for v in parts[-4:-1])
        elif op == b"re":
            x, y, w, h = map(float, parts[:-1])
            rect = tx + sx * x, ty + sy * (y + h), sx * w, -sy * h
        elif op == b"f":
            yield color, rect


class PrintTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        if not DRAW.is_file():
            subprocess.run(["cargo", "build", "--locked", "--example", "draw"], cwd=ROOT, check=True)

    def setUp(self):
        directory = tempfile.TemporaryDirectory(dir=ROOT / "target")
        self.addCleanup(directory.cleanup)
        self.work = Path(directory.name)
        self.source = self.work / "tiny.json"
        self.source.write_bytes(TINY.read_bytes())
        self.pdf = self.work / "map.pdf"

    def run_export(self, *options, browser=None):
        return subprocess.run(
            [sys.executable, EXPORT, self.source, self.pdf, "--draw", DRAW, *options],
            cwd=ROOT, capture_output=True, timeout=150,
            env=dict(os.environ, CHROMIUM=str(browser)) if browser else None,
        )

    def read_page(self, raw):
        self.assertTrue(raw.startswith(b"%PDF-"))
        start = int(re.search(rb"startxref\s+(\d+)\s+%%EOF\s*$", raw)[1])
        self.assertEqual(raw[start:start + 4], b"xref")
        objects = {}
        for n, offset in enumerate(re.findall(rb"(?m)^(\d{10}) 00000 n", raw[start:]), 1):
            key = str(n).encode()
            self.assertTrue(raw.startswith(key + b" 0 obj", int(offset)))
            objects[key] = raw[int(offset):raw.index(b"endobj", int(offset))]
        catalog = objects[re.search(rb"/Root (\d+) 0 R", raw[start:])[1]]
        tree = objects[re.search(rb"/Pages (\d+) 0 R", catalog)[1]]
        self.assertRegex(tree, rb"/Count 1\b")
        page = objects[re.search(rb"/Kids \[(\d+) 0 R\]", tree)[1]]
        self.assertRegex(page, rb"/Type /Page\b")
        return page, stream(objects[re.search(rb"/Contents (\d+) 0 R", page)[1]]), objects

    def check_map(self, width, height, bleed, options=(), draw=()):
        reference = self.work / "reference.svg"
        report = subprocess.run([DRAW, self.source, reference, *draw], check=True, capture_output=True)
        result = self.run_export(*options, *draw)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout, report.stdout)
        self.assertEqual(self.source.read_bytes(), TINY.read_bytes())
        self.assertEqual(self.pdf.with_suffix(".svg").read_bytes(), reference.read_bytes())
        raw = self.pdf.read_bytes()
        page, content, objects = self.read_page(raw)
        w, h = width + 2 * bleed, height + 2 * bleed
        for name, inset in ((b"MediaBox", 0), (b"BleedBox", 0), (b"TrimBox", bleed)):
            coords = re.search(rb"/" + name + rb"\s*\[([^]]+)\]", page)[1].split()
            self.assertEqual(len(coords), 4)
            for pt, mm in zip(coords, (inset, inset, w - inset, h - inset)):
                self.assertAlmostEqual(float(pt) * 25.4 / 72, mm, places=5)

        self.assertRegex(content, rb" m\s+[\d. -]+ l\s+S\b")
        self.assertNotRegex(raw, rb"/Subtype\s*/Image\b")
        art = ET.parse(reference).getroot()
        runs = list(text_runs(page, content, objects))
        labels = "".join(runs).replace(" ", "")
        for station in ("NorthGate", "Airport", "Harbour", "University"):
            self.assertIn(station, labels)
        # Page headers, URLs, dates and page numbers would add non-map text.
        expected = "".join(art.itertext()).replace(" ", "")
        for run in runs:
            self.assertIn(run.replace(" ", ""), expected)
        for path in ("file:", "print.html", str(self.work)):
            for encoding in ("utf-8", "utf-16-be"):
                self.assertNotIn(path.encode(encoding), raw)

        iter_rects = painted_rectangles(content)
        color, bounds = next(iter_rects)
        self.assertEqual(color, bytes.fromhex(art.find("{*}rect").get("fill")[1:]))
        x, y, pw, ph = (v * 25.4 / 72 for v in bounds)
        self.assertLessEqual(max(x, y, w - x - pw, h - y - ph), 0.001)
        _, image = next(iter_rects)
        sw, sh = (float(art.get(axis)) for axis in ("width", "height"))
        scale = min(width / sw, height / sh)
        iw, ih = sw * scale, sh * scale
        for pt, mm in zip(image, ((w - iw) / 2, (h - ih) / 2, iw, ih)):
            self.assertAlmostEqual(pt * 25.4 / 72, mm, delta=0.001)

    def test_a4_landscape(self):
        self.check_map(297, 210, 3, ("--paper", "A4", "--landscape", "--bleed-mm", "3"), ("--dark",))

    def test_default_a4(self):
        self.check_map(210, 297, 0)

    def test_custom(self):
        size = ("--width-mm", "215.5", "--height-mm", "120.25")
        self.check_map(215.5, 120.25, 0, size, ("--aspect", "0.72"))
        self.check_map(120.25, 215.5, 2.75, (*size, "--portrait", "--bleed-mm", "2.75"), ("--dark",))

    def test_invalid_dimensions_preserve_outputs(self):
        svg = self.pdf.with_suffix(".svg")
        self.pdf.write_bytes(b"previous PDF")
        svg.write_bytes(b"previous SVG")
        for options in [
            ("--width-mm", "100"), ("--height-mm", "100"), ("--paper", "A0"),
            ("--width-mm", "0", "--height-mm", "100"), ("--width-mm", "100", "--height-mm", "-1"),
            ("--width-mm", "1e-90", "--height-mm", "100"),
            ("--width-mm", "nan", "--height-mm", "1"), ("--width-mm", "1", "--height-mm", "inf"),
            ("--bleed-mm", "-1"), ("--bleed-mm", "nan"), ("--bleed-mm", "inf"), ("--bleed-mm", "1e308"),
            ("--paper", "A4", "--width-mm", "10", "--height-mm", "10"), ("--portrait", "--landscape"),
            ("--scale", "2"),
        ]:
            with self.subTest(options=options):
                result = self.run_export(*options)
                self.assertEqual(result.returncode, 2)
                self.assertIn(b"error:", result.stderr)
                self.assertEqual(self.pdf.read_bytes(), b"previous PDF")
                self.assertEqual(svg.read_bytes(), b"previous SVG")
                self.assertEqual(self.source.read_bytes(), TINY.read_bytes())

    def test_incomplete_print_preserves_outputs(self):
        browser = self.work / "incomplete"
        browser.write_text("""#!/bin/sh
for arg do
    case "$arg" in
        --print-to-pdf=*) printf '%%PDF-1.4' > "${arg#*=}" ;;
    esac
done
""")
        browser.chmod(0o700)
        svg = self.pdf.with_suffix(".svg")
        self.pdf.write_bytes(b"old PDF")
        svg.write_bytes(b"old SVG")
        result = self.run_export(browser=browser)
        self.assertEqual(result.returncode, 2)
        self.assertIn(b"incomplete PDF", result.stderr)
        self.assertEqual(self.pdf.read_bytes(), b"old PDF")
        self.assertEqual(svg.read_bytes(), b"old SVG")


if __name__ == "__main__":
    unittest.main()
