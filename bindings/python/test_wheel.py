"""Check the distribution, then exercise the installed package in isolation."""

import base64
import csv
from email.parser import BytesParser
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import tomllib
import unittest
import venv
from zipfile import ZipFile


HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
DIST = HERE / "dist"
PROJECT = tomllib.loads((HERE / "pyproject.toml").read_text(encoding="utf-8"))["project"]


class WheelTest(unittest.TestCase):
    def setUp(self):
        wheels = list(DIST.glob("auto_metro_map-*-py3-none-any.whl"))
        self.assertEqual(len(wheels), 1, "expected one built auto-metro-map wheel")
        self.wheel = wheels[0]

    def test_contents(self):
        info = self.wheel.name.removesuffix("-py3-none-any.whl") + ".dist-info"
        with ZipFile(self.wheel) as wheel:
            self.assertCountEqual(wheel.namelist(), [
                "metro_map/__init__.py",
                "metro_map/metro.wasm",
                f"{info}/METADATA",
                f"{info}/WHEEL",
                f"{info}/licenses/LICENSE",
                f"{info}/RECORD",
            ])
            self.assertTrue(wheel.read("metro_map/metro.wasm").startswith(b"\0asm"))
            metadata = BytesParser().parsebytes(wheel.read(f"{info}/METADATA"))
            self.assertEqual(metadata["Name"], PROJECT["name"])
            self.assertEqual(metadata["Version"], PROJECT["version"])
            self.assertEqual(metadata.get_all("Requires-Dist"), PROJECT["dependencies"])
            self.assertEqual(wheel.read(f"{info}/licenses/LICENSE"), (ROOT / "LICENSE").read_bytes())
            rows = list(csv.reader(wheel.read(f"{info}/RECORD").decode().splitlines()))
            self.assertCountEqual([row[0] for row in rows], wheel.namelist())
            for name, digest, size in rows:
                data = wheel.read(name)
                for path in (os.fsencode(ROOT), os.fsencode(Path.home()), b"registry/src/",
                             b"__pycache__", b"examples/", b"node_modules/"):
                    self.assertNotIn(path, data, msg=f"unexpected build data in {name}")
                if name == f"{info}/RECORD":
                    self.assertEqual((digest, size), ("", ""))
                else:
                    sha = base64.urlsafe_b64encode(hashlib.sha256(data).digest())
                    self.assertEqual(digest, "sha256=" + sha.rstrip(b"=").decode())
                    self.assertEqual(size, str(len(data)))

    def test_offline_install(self):
        from build_wheel import dependency_wheel

        dependency = dependency_wheel()
        with tempfile.TemporaryDirectory(dir=DIST) as tmp:
            env = Path(tmp) / "venv"
            venv.create(env, with_pip=False)
            python = env / ("Scripts/python.exe" if os.name == "nt" else "bin/python")
            subprocess.run([
                sys.executable, "-I", "-m", "pip", "--isolated", "--python", python,
                "--disable-pip-version-check", "--no-cache-dir", "install",
                "--no-index", "--only-binary=:all:", "--no-compile", self.wheel, dependency,
            ], cwd=tmp, check=True)
            subprocess.run([
                python, "-I", "-B", Path(__file__).resolve(), "InstalledTest", "-v",
            ], cwd=tmp, check=True)


def checksum(data):
    # FNV-1a, shared with the native and browser regression tests.
    value = 0xcbf29ce484222325
    for byte in data:
        value = ((value ^ byte) * 0x100000001b3) & 0xffff_ffff_ffff_ffff
    return f"{value:016x}"


class InstalledTest(unittest.TestCase):
    def setUp(self):
        import metro_map

        self.assertNotEqual(sys.prefix, sys.base_prefix)
        self.assertTrue(Path(metro_map.__file__).resolve().is_relative_to(sys.prefix))
        self.assertNotEqual(Path.cwd(), HERE)
        self.api = metro_map
        self.network = json.loads((ROOT / "examples/tiny.json").read_bytes())

    def test_split_station(self):
        import math

        stations = [dict(id="hub", name="Central", lon=0, lat=0)]
        lines = []
        for i in range(9):
            angle = math.tau * i / 9
            key = f"s{i}"
            stations.append(dict(id=key, name=key, lon=math.cos(angle) / 100, lat=math.sin(angle) / 100))
            lines.append(dict(id=key, name=key, color="#cc4433", paths=[["hub", key]]))
        network = dict(name="Star", stations=stations, lines=lines)
        drawing = self.api.layout(network)
        [group] = drawing["station_groups"]
        self.assertEqual([drawing["stations"][i]["id"] for i in group], ["hub", "hub"])
        self.assertEqual(drawing["links"], [group])
        self.assertEqual(json.loads(self.api.layout_bytes(network)), drawing)
        svg = self.api.render(drawing)
        self.assertEqual(svg.split("<desc>")[1].split("</desc>")[0].count("Central"), 1)

    def test_unicode_and_options(self):
        self.network["name"] = "地铁线网"
        self.network["stations"][0]["name"] = "北门站"
        drawing = self.api.layout(self.network, {"style": "transit"})
        self.assertEqual(drawing["name"], "地铁线网")
        self.assertEqual(drawing["style"], "transit")
        before = json.dumps(drawing)
        svg = self.api.render(drawing, dark=True, text_size=0.5)
        self.assertIn("北门站", svg)
        self.assertIn('fill="#141a24"', svg)
        self.assertIn('font-size="20"', svg)
        self.assertEqual(json.dumps(drawing), before)

    def test_recovery(self):
        api = self.api
        original = api.layout_bytes(self.network)
        svg = api.render(json.loads(original))
        stations = self.network["stations"]
        with self.assertRaises(api.LayoutError) as duplicate:
            api.layout({**self.network, "stations": stations + [stations[0]]})
        self.assertEqual(duplicate.exception.code, "duplicate_id")
        self.assertEqual(str(duplicate.exception), "the id a is used twice")
        self.assertEqual(duplicate.exception.hard_errors, {})
        with self.assertRaises(api.LayoutError) as invalid:
            extra = {**stations[0], "id": "孤站"}
            api.layout({**self.network, "stations": stations + [extra]})
        self.assertEqual(invalid.exception.code, "invalid_layout")
        self.assertEqual(invalid.exception.hard_errors, {"missing_stations": 1})
        with self.assertRaises(api.LayoutError) as malformed:
            api.layout({})
        self.assertIsNone(malformed.exception.code)
        with self.assertRaises(api.RenderError):
            api.render({})
        with self.assertRaises(api.RenderError):
            api.render(json.loads(original), text_size=float("nan"))
        self.assertEqual(api.layout_bytes(self.network), original)
        self.assertEqual(api.render(api.layout(self.network)), svg)

    def test_default_bytes(self):
        references = json.loads((ROOT / "web/tests/layout-checksums.json").read_bytes())
        self.assertEqual(set(references), {"chengdu", "london", "tiny", "vienna"})
        for city, expected in references.items():
            path = ROOT / "examples" / f"{city}.json"
            with self.subTest(city=city):
                raw = self.api.layout_bytes(json.loads(path.read_bytes()))
                self.assertEqual(checksum(raw), expected["schematic"]["map"])
                svg = self.api.render(json.loads(raw)).encode("utf-8")
                self.assertEqual(checksum(svg), expected["schematic"]["svg"])
                print(f"{city} default map and SVG match", flush=True)


if __name__ == "__main__":
    unittest.main(defaultTest="WheelTest")
