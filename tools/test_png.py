"""Exercise the command-line PNG exporter with the local draw and Chromium."""

import math
import os
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import unittest
import xml.etree.ElementTree as ET
import zlib

import export_map

ROOT = Path(__file__).resolve().parents[1]
DRAW = ROOT / "target/debug/examples/draw"
TINY = ROOT / "examples/tiny.json"
EXPORT = ROOT / "tools/export_map.py"


def has_foreground(png, width, height):
    """Undo PNG row filters until an opaque pixel differs from the paper."""
    depth, color, compression, filtering, interlace = png[24:29]
    if (depth, color, compression, filtering, interlace) != (8, 6, 0, 0, 0):
        raise AssertionError("Expected an 8-bit RGBA canvas PNG")
    data = bytearray()
    pos = 8
    while pos < len(png):
        size, kind = struct.unpack_from(">I4s", png, pos)
        if kind == b"IDAT":
            data.extend(png[pos + 8:pos + 8 + size])
        pos += 12 + size
    pixels = zlib.decompress(data)
    stride = width * 4
    if len(pixels) != (stride + 1) * height:
        raise AssertionError("Wrong PNG scanline length")
    prev = bytearray(stride)
    for start in range(0, len(pixels), stride + 1):
        mode = pixels[start]
        row = bytearray(pixels[start + 1:start + 1 + stride])
        for i in range(stride):
            left = row[i - 4] if i >= 4 else 0
            up = prev[i]
            if mode == 4:
                corner = prev[i - 4] if i >= 4 else 0
                p = left + up - corner
                predictor = min((left, up, corner), key=lambda n: abs(p - n))
            else:
                predictor = (0, left, up, (left + up) // 2)[mode]
            row[i] = (row[i] + predictor) % 256
        if start == 0:
            paper = row[:3]
        if any(row[i + 3] and row[i:i + 3] != paper for i in range(0, stride, 4)):
            return True
        prev = row
    return False


class ExportTests(unittest.TestCase):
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

    def run_export(self, *options, browser=None):
        return subprocess.run(
            [sys.executable, EXPORT, self.source, self.work / "map.png", "--draw", DRAW, *options],
            cwd=ROOT, capture_output=True, text=True, timeout=90,
            env=dict(os.environ, CHROMIUM=str(browser)) if browser else None,
        )

    def check_map(self, scale, *options):
        reference = self.work / "reference.svg"
        subprocess.run([DRAW, self.source, reference, *options], check=True, capture_output=True)
        result = self.run_export("--scale", str(scale), *options)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.source.read_bytes(), TINY.read_bytes())
        self.assertEqual((self.work / "map.svg").read_bytes(), reference.read_bytes())
        image = ET.parse(reference).getroot()
        factor = 1 if scale == "fit" else scale
        size = tuple(math.floor(float(image.get(axis)) + 0.5) * factor for axis in ("width", "height"))
        if "--aspect" in options:
            self.assertLess(*size)
        png = (self.work / "map.png").read_bytes()
        self.assertEqual(png[:8], b"\x89PNG\r\n\x1a\n")
        self.assertEqual(struct.unpack_from(">II", png, 16), size)
        self.assertTrue(has_foreground(png, *size))

    def test_tiny(self):
        for scale in (1, 2, 3, "fit"):
            with self.subTest(scale=scale):
                self.check_map(scale)

    def test_portrait(self):
        self.check_map(2, "--aspect", "0.72")

    def test_limits(self):
        browser = export_map.chromium()
        svg = self.work / "large.svg"
        for w, h, scale in [(5000, 5000, "2"), (6000, 30, "3"), (32768, 20, "1")]:
            svg.write_text(f'<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}"/>')
            with self.assertRaisesRegex(ValueError, "Unsupported PNG dimensions"):
                export_map.rasterize(browser, svg, scale, 30)
        fitted = export_map.rasterize(browser, svg, "fit", 30)
        self.assertEqual(struct.unpack_from(">II", fitted, 16), (16384, 10))

    def test_missing_browser_and_bad_scale(self):
        missing = self.work / "no-browser"
        result = self.run_export(browser=missing)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("CHROMIUM", result.stderr)
        for scale in ("0", "4", "1.5", "NaN"):
            result = self.run_export("--scale", scale, browser=missing)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("invalid choice", result.stderr)
        self.assertEqual(list(self.work.iterdir()), [self.source])

    def test_timeout_preserves_outputs(self):
        slow = self.work / "slow"
        slow.write_text("#!/bin/sh\nexec sleep 10\n")
        slow.chmod(0o700)
        for name in ("map.png", "map.svg"):
            (self.work / name).write_bytes(b"previous")
        before = {p.name: p.read_bytes() for p in self.work.iterdir()}
        result = self.run_export("--timeout", "1", browser=slow)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("slow timed out", result.stderr)
        self.assertEqual({p.name: p.read_bytes() for p in self.work.iterdir()}, before)


if __name__ == "__main__":
    unittest.main()
