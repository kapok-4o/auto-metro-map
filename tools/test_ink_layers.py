"""Check the Inkscape layer filter against small, hand-written map SVGs."""

from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
import xml.etree.ElementTree as ET


ROOT = Path(__file__).resolve().parents[1]
SVG = "{http://www.w3.org/2000/svg}"
INK = "{http://www.inkscape.org/namespaces/inkscape}"

MAP = """<svg xmlns="http://www.w3.org/2000/svg" viewBox="-50 -30 120 85"
    width="120" height="85" data-origin="-10 20" data-cell="12" role="img">
  <title>East &amp; West</title><desc>Two lines</desc>
  <rect x="-50" y="-30" width="120" height="85" fill="#fff"/>
  <g id="water" clip-path="url(#water-clip)">
    <clipPath id="water-clip"><rect x="-45" y="-24" width="95" height="60"/></clipPath>
    <path d="M-50 -20L70 0"/>
  </g>
  <g id="walks"><path stroke="#fff" d="M0 0L5 5"/><path stroke="#222" d="M0 0L5 5"/></g>
  <g id="tracks" fill="none" stroke-linecap="round">
    <path stroke-linecap="butt" stroke="#fff" d="M-20 0L0 0L20 0"/>
    <path stroke="#222" d="M-20 -2L20 -2"/>
    <path data-line="A" stroke="#f00" d="M-20 -2L20 -2"/>
    <path data-line="B" stroke="#00f" d="M-20 2L20 2"/>
  </g>
  <g id="stations"><g data-station="a&amp;b"><circle cx="0" cy="0" r="4"/></g></g>
  <g id="labels" xml:space="preserve"><text x="-1" y="8"> 西 &amp; 东 <tspan
      x="-1" y="12">&lt;Central&gt; &#x7AD9;</tspan> &quot;A&quot; </text></g>
  <g id="continuations"><g data-toward="a"><path d="M20 0L30 0"/></g></g>
  <g id="termini"><rect data-badge="B"/><text>B</text></g>
  <g id="legend"><text>© A &amp; B</text></g>
  <g id="wayfinding"><g data-route="B"><text>B</text></g></g>
</svg>""".encode()


EMPTY = b"""<svg xmlns="http://www.w3.org/2000/svg" viewBox="-8 -8 16 16">
  <rect x="-8" y="-8" width="16" height="16" fill="#fff"/>
  <g id="tracks"/><g id="stations"/><g id="labels"></g><g id="termini"/>
</svg>"""


def run_filter(source, *args):
    return subprocess.run(
        [sys.executable, "-B", "tools/ink_layers.py", *args],
        cwd=ROOT, input=source, capture_output=True,
    )


class InkLayersTests(unittest.TestCase):
    def assert_same_tree(self, before, after):
        self.assertEqual(before.tag, after.tag)
        self.assertEqual(before.attrib, after.attrib)
        self.assertEqual(before.text, after.text)
        self.assertEqual(before.tail, after.tail)
        self.assertEqual(len(before), len(after))
        for left, right in zip(before, after):
            self.assert_same_tree(left, right)

    def assert_layers(self, source, result):
        self.assertEqual(result.returncode, 0, result.stderr)
        output = ET.fromstring(result.stdout)
        names = set()
        for group in output.findall(SVG + "g"):
            self.assertEqual(group.attrib.pop(INK + "groupmode"), "layer")
            name = group.attrib.pop(INK + "label").strip()
            self.assertTrue(name)
            self.assertNotIn(name, names)
            names.add(name)
        self.assert_same_tree(ET.fromstring(source), output)

    def test_only_top_level_layer_attributes_change(self):
        first = run_filter(MAP)
        self.assert_layers(MAP, first)
        second = run_filter(first.stdout, "-")
        self.assert_layers(MAP, second)
        self.assertEqual(first.stdout, second.stdout)

    def test_empty_groups_and_absent_optional_layers(self):
        self.assert_layers(EMPTY, run_filter(EMPTY))

    def assert_rejected(self, result):
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(result.stdout, b"")
        self.assertTrue(result.stderr)
        self.assertNotIn(b"Traceback", result.stderr)

    def test_rejects_other_documents(self):
        for source in (
            b"broken XML",
            b'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 1"><rect/></svg>',
            EMPTY.replace(b"http://www.w3.org/2000/svg", b"urn:other"),
            EMPTY.replace(b"-8 -8 16 16", b"0 0 0 0"),
            EMPTY.replace(b'<g id="labels"></g>', b'<g id="others"/>'),
            EMPTY.replace(b'<g id="tracks"/>', b'<g id="tracks"><g id="tracks"/></g>'),
        ):
            with self.subTest(source=source):
                self.assert_rejected(run_filter(source))

    def test_file_input_unchanged_on_success_and_duplicate_id(self):
        duplicate = MAP.replace(b"</svg>", b'<g id="legend"/></svg>')
        for source in (MAP, duplicate):
            with tempfile.NamedTemporaryFile(dir=ROOT, suffix=".svg") as svg:
                svg.write(source)
                svg.flush()
                path = Path(svg.name)
                result = run_filter(b"", path.name)
                self.assertEqual(path.read_bytes(), source)
                if source == MAP:
                    self.assert_layers(source, result)
                else:
                    self.assert_rejected(result)


if __name__ == "__main__":
    unittest.main()
