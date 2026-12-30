"""Check both export paths without running draw or Chromium."""

from argparse import Namespace
from contextlib import contextmanager
from itertools import product
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import export_map


NETWORK = b'{"stations": [], "lines": []}\n'
DRAWN = b'<svg xmlns="http://www.w3.org/2000/svg"><path d="M0 0L4 2"/></svg>\n'
PNG = b"\x89PNG\r\n\x1a\nrendered"
PDF = b"%PDF-1.4\nrendered\n%%EOF\n"
PAIRS = (
    ("map.png", "map.svg"),
    ("map.pdf", "map.svg"),
    ("metro.v2.PNG", "metro.v2.svg"),
    ("metro.v2.PDF", "metro.v2.svg"),
)


def arguments(network, output):
    return Namespace(network=network, output=output, draw=None, timeout=10, scale=None,
                     paper=None, orientation=None, width_mm=None, height_mm=None, bleed_mm=None)


def snapshot(root):
    return {path.relative_to(root): None if path.is_dir() else path.read_bytes()
            for path in root.rglob("*")}


class ExportPairTests(unittest.TestCase):
    def workspace(self):
        directory = tempfile.TemporaryDirectory(dir=export_map.ROOT)
        self.addCleanup(directory.cleanup)
        return Path(directory.name)

    def check_rejected(self, network, output):
        before = snapshot(output.parent)
        with patch.object(export_map, "chromium", side_effect=AssertionError("browser lookup")) as browser, \
                patch.object(export_map.subprocess, "run", side_effect=AssertionError("draw")) as draw:
            with self.assertRaisesRegex(ValueError, r"\.png or \.pdf output and a separate \.svg path"):
                export_map.export(arguments(network, output), [])
            browser.assert_not_called()
            draw.assert_not_called()
        self.assertEqual(snapshot(output.parent), before)

    def test_input_matches_either_output(self):
        for image, svg in PAIRS:
            for conflict, other in ((image, svg), (svg, image)):
                with self.subTest(output=image, network=conflict):
                    work = self.workspace()
                    network = work / conflict
                    network.write_bytes(NETWORK)
                    (work / other).write_bytes(b"previous output\x00")
                    self.check_rejected(network, work / image)

    def test_input_matches_after_resolving_parent(self):
        work = self.workspace()
        (work / "subdir").mkdir()
        alias = work / "subdir" / ".."
        (work / "map.svg").write_bytes(NETWORK)
        self.check_rejected(alias / "map.svg", work / "map.pdf")
        self.check_rejected(work / "map.svg", alias / "map.pdf")

    def test_either_output_is_a_directory(self):
        for image, svg in PAIRS:
            for directory, other in ((image, svg), (svg, image)):
                with self.subTest(output=image, directory=directory):
                    work = self.workspace()
                    network = work / "network.json"
                    network.write_bytes(NETWORK)
                    (work / directory).mkdir()
                    (work / directory / "keep").write_bytes(b"keep\xff")
                    (work / other).write_bytes(b"previous output\x00")
                    self.check_rejected(network, work / image)

    @contextmanager
    def fake_tools(self, network, image):
        def draw(command, **kwargs):
            self.assertEqual(Path(command[-2]), network.resolve())
            Path(command[-1]).write_bytes(DRAWN)
            return subprocess.CompletedProcess(command, 0, stdout=b"")

        with patch.object(export_map, "chromium", return_value="browser") as browser, \
                patch.object(export_map.subprocess, "run", side_effect=draw) as run, \
                patch.object(export_map, "rasterize", return_value=PNG) as png, \
                patch.object(export_map, "print_pdf", return_value=PDF) as pdf:
            render, unused = (png, pdf) if image.lower().endswith(".png") else (pdf, png)
            yield run, render
            browser.assert_called_once_with()
            run.assert_called_once()
            unused.assert_not_called()

    def test_same_name_in_different_directories(self):
        for image, svg in PAIRS:
            for name in (image, svg):
                with self.subTest(output=image, network=name):
                    work = self.workspace()
                    network = work / name
                    network.write_bytes(NETWORK)
                    out = work / "out"
                    out.mkdir()
                    with self.fake_tools(network, image) as (_, render):
                        export_map.export(arguments(network, out / image), [])
                        render.assert_called_once()
                    self.assertEqual(network.read_bytes(), NETWORK)
                    self.assertEqual(snapshot(out), {Path(image): render.return_value, Path(svg): DRAWN})

    def test_draw_or_render_failure_leaves_no_partial_pair(self):
        for (image, svg), stage, existing in product(PAIRS, ("draw", "render"), (False, True)):
            with self.subTest(output=image, stage=stage, existing=existing):
                work = self.workspace()
                network = work / "network.json"
                network.write_bytes(NETWORK)
                if existing:
                    (work / image).write_bytes(b"old image")
                    (work / svg).write_bytes(b"old svg")
                before = snapshot(work)
                args = arguments(network, work / image)
                with self.fake_tools(network, image) as (run, render):
                    if stage == "draw":
                        run.side_effect = subprocess.CalledProcessError(1, "draw")
                        with self.assertRaises(subprocess.CalledProcessError):
                            export_map.export(args, [])
                        render.assert_not_called()
                    else:
                        render.side_effect = ValueError("render failed")
                        with self.assertRaisesRegex(ValueError, "render failed"):
                            export_map.export(args, [])
                        render.assert_called_once()
                self.assertEqual(snapshot(work), before)


if __name__ == "__main__":
    unittest.main()
