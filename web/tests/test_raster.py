"""Exercise the raster checker with both themes of the same small network."""

import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
import xml.etree.ElementTree as ET


HERE = Path(__file__).resolve().parent
WEB = HERE.parent
ET.register_namespace("", "http://www.w3.org/2000/svg")

# Lay out the network once so only the theme changes between renders.
DRAW = """
import { readFileSync } from 'node:fs'
import { defaults, wrap } from './src/engine.ts'
const { instance } = await WebAssembly.instantiate(readFileSync('src/metro.wasm'))
const engine = wrap(instance)
const network = JSON.parse(readFileSync('../examples/tiny.json'))
const north = network.stations.find(s => s.id === 'a')
north.names = { en: north.name }
north.name = '北门'
const map = engine.layout(network, { ...defaults, style: 'classic', bilingual: true })
console.log(JSON.stringify({
  light: engine.render(map, defaults),
  dark: engine.render(map, { ...defaults, dark: true }),
}))
"""


class RasterTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        temp = tempfile.TemporaryDirectory(dir=HERE)
        cls.addClassCleanup(temp.cleanup)
        cls.work = Path(temp.name)
        if not (WEB / "src/metro.wasm").exists():
            subprocess.run(["npm", "run", "wasm"], cwd=WEB, check=True)
        output = subprocess.check_output(
            ["node", "--experimental-strip-types", "--input-type=module", "-e", DRAW], cwd=WEB,
        )
        cls.maps = {name: svg.encode() for name, svg in json.loads(output).items()}

    def check(self, images, missing):
        paths = []
        for name, svg in images.items():
            path = self.work / f"{name}.svg"
            path.write_bytes(svg)
            paths.append(path)
        result = subprocess.run([sys.executable, HERE / "raster.py", *paths], capture_output=True, text=True)
        print(result.stdout, end="")
        self.assertEqual(result.returncode, int(bool(missing)), result.stderr)
        *lines, summary = result.stdout.splitlines()
        records = [json.loads(line) for line in lines]
        self.assertEqual(records, [
            {"name": path.name, "count": 9, "missing": missing} for path in paths
        ])
        self.assertEqual(summary, f"{len(paths)} SVGs, {9 * len(paths)} name rows, {len(missing) * len(paths)} failures")
        for path, svg in zip(paths, images.values()):
            self.assertEqual(path.read_bytes(), svg)

    def test_both_themes(self):
        for theme, data in self.maps.items():
            root = ET.fromstring(data)
            self.assertEqual(root.get("fill"), "#f3f5fa" if theme == "dark" else "#1c1c1e")
            labels = root.find(".//*[@id='labels']")
            self.assertEqual({s.get("text-anchor") for s in labels}, {"start", "middle", "end"})
            self.assertEqual([s.text for s in labels[0]], ["北门", "North Gate"])
            self.assertIn("rotate(", labels[1].get("transform", ""))
        self.check(self.maps, [])

    def test_light_letters_without_outline(self):
        root = ET.fromstring(self.maps["dark"])
        root.find(".//*[@id='labels']").set("stroke", "none")
        self.check({"bright": ET.tostring(root)}, [])

    def test_empty_row(self):
        root = ET.fromstring(self.maps["light"])
        labels = root.find(".//*[@id='labels']")
        labels[0][1].text = ""
        self.check({"empty": ET.tostring(root)}, [[2, ""]])

    def test_stroke_only(self):
        root = ET.fromstring(self.maps["dark"])
        labels = root.find(".//*[@id='labels']")
        labels[1].set("fill", "none")
        self.check({"outline": ET.tostring(root)}, [[3, "Market"]])

    def test_outside_viewbox(self):
        root = ET.fromstring(self.maps["dark"])
        labels = root.find(".//*[@id='labels']")
        labels[2].set("x", "-10000")
        self.check({"outside": ET.tostring(root)}, [[4, "Mill Lane"]])

    def test_shifted_diagonal(self):
        root = ET.fromstring(self.maps["light"])
        labels = root.find(".//*[@id='labels']")
        # Still inside the axis-aligned bounds, outside the rotated row.
        labels[1].set("dy", "16")
        self.check({"shifted": ET.tostring(root)}, [[3, "Market"]])


if __name__ == "__main__":
    unittest.main()
