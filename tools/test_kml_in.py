"""Run python3 -B tools/test_kml_in.py from the repository root with Node 22."""

import json
import subprocess
import sys
import unittest
import xml.etree.ElementTree as ET


def document(contents):
    return f"""<kml xmlns="http://www.opengis.net/kml/2.2">
      <Document><name>试验线网</name>{contents}</Document>
    </kml>"""


def folder(name, contents):
    return f"<Folder><name>{name}</name>{contents}</Folder>"


def point(sid, name, coordinates):
    return f"""<Placemark><name>{name}</name>
      <ExtendedData><Data name="station_id"><value>{sid}</value></Data></ExtendedData>
      <Point><coordinates>{coordinates}</coordinates></Point>
    </Placemark>"""


WEST = point("W", "West", "-180,90")
EAST = point("E", "East", "180,-90,10")
MAIN = folder("main", WEST + EAST)


def run_import(kml, *args):
    return subprocess.run(
        [sys.executable, "-B", "tools/kml_in.py", "-", *args],
        input=kml, capture_output=True, encoding="utf-8")


class KmlTest(unittest.TestCase):
    def imported(self, kml, *args):
        result = run_import(kml, *args)
        self.assertEqual(result.returncode, 0, result.stderr)
        check = subprocess.run(
            ["node", "--experimental-strip-types", "--input-type=module", "-e", """
                import { readFileSync } from 'node:fs'
                import { parseNetwork } from './web/src/network.ts'
                const network = parseNetwork(readFileSync(0, 'utf8'))
                console.log(JSON.stringify(network))
            """], input=result.stdout, capture_output=True, encoding="utf-8")
        self.assertEqual(check.returncode, 0, check.stderr)
        return json.loads(check.stdout)

    def rejected(self, kml, *messages):
        result = run_import(kml)
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(result.stdout, "")
        self.assertNotIn("Traceback", result.stderr)
        for message in messages:
            self.assertIn(message, result.stderr)

    def test_help_example_is_importable(self):
        help_text = subprocess.check_output(
            [sys.executable, "-B", "tools/kml_in.py", "--help"], encoding="utf-8")
        example = help_text[help_text.index("<kml "):help_text.index("</kml>") + len("</kml>")]
        network = self.imported(example)
        self.assertEqual(network["lines"], [
            {"id": "R", "name": "R", "color": "#cc3020", "paths": [["W", "E"]]},
        ])

    def test_prefixed_namespace_and_style_without_color(self):
        line = folder("2", "<styleUrl>#plain</styleUrl>" + MAIN)
        xml = document(line + '<Style id="plain"><LineStyle><width>4</width></LineStyle></Style>')
        # Serializing a default namespace gives it an explicit prefix.
        prefixed = ET.tostring(ET.fromstring(xml), encoding="unicode")
        self.assertIn(":Placemark", prefixed)
        network = self.imported(prefixed, "--name", "Metro")
        self.assertEqual(network["name"], "Metro")
        self.assertEqual(network["lines"], [
            {"id": "2", "name": "2", "color": "#808080", "paths": [["W", "E"]]},
        ])
        self.rejected(xml.replace("kml/2.2", "other"), "KML 2.2")

    def test_id_and_station_id_share_the_same_station_table(self):
        other = folder("back", (EAST + WEST).replace('name="station_id"', 'name="id"'))
        network = self.imported(document(folder("R", MAIN + other)))
        self.assertEqual([s["id"] for s in network["stations"]], ["W", "E"])
        self.assertEqual(network["lines"][0]["paths"], [["W", "E"], ["E", "W"]])

    def test_branches_loop_and_interchange_in_document_order(self):
        west = point("09", "公园", "121.4,31,8")
        hub = point("01", "中心", "121.5,31")
        east = point("03", "公园", "121.6,31")
        south = point("S", "南", "121.5,30.9,-2")
        style = '<Style id="ink"><LineStyle><color>7fAb3401</color></LineStyle></Style>'
        red = folder("R", "<styleUrl>#ink</styleUrl>"
                     + folder("west", west + hub + point("09", "公园", "121.40,31.0"))
                     + folder("east", hub + east))
        blue = folder("B", folder("east", south + hub))
        network = self.imported(document(style + red + blue))
        self.assertEqual(network["name"], "试验线网")
        self.assertEqual(network["stations"], [
            {"id": "09", "name": "公园", "lon": 121.4, "lat": 31},
            {"id": "01", "name": "中心", "lon": 121.5, "lat": 31},
            {"id": "03", "name": "公园", "lon": 121.6, "lat": 31},
            {"id": "S", "name": "南", "lon": 121.5, "lat": 30.9},
        ])
        self.assertEqual(network["lines"], [
            {"id": "R", "name": "R", "color": "#0134ab", "paths": [["09", "01", "09"], ["01", "03"]]},
            {"id": "B", "name": "B", "color": "#808080", "paths": [["S", "01"]]},
        ])

    def test_conflicts_identify_both_folders_and_placemark_numbers(self):
        for name, coords, field in (("Changed", "-180,90", "name"),
                                    ("West", "-179,90", "coordinates"),
                                    ("West", "-180,89", "coordinates")):
            with self.subTest(name=name, coords=coords):
                branch = folder("south", EAST + point("W", name, coords))
                self.rejected(document(folder("R", MAIN) + folder("B", branch)),
                              "conflicting " + field, "'W'",
                              "line Folder 'R', path Folder 'main', Placemark 1",
                              "line Folder 'B', path Folder 'south', Placemark 2")

    def test_bad_coordinates(self):
        for raw in ("", "12", "1,2,", "12,34,0,0", "12,34 13,35", "1_2,34",
                    "west,0", "0,NaN", "Inf,1", "1,2,1e999", "2,3,z", "180.01,0", "0,-91"):
            with self.subTest(raw=raw):
                bad = folder("north", WEST + point("N", "North", raw))
                self.rejected(document(folder("R", bad)), "'R'", "'north'", "Placemark 2", "coordinates")

    def test_requires_named_folders_identified_points_and_a_track(self):
        self.rejected(document(folder(" ", MAIN)), "line Folder", "name")
        self.rejected(document(folder("R", MAIN + MAIN)), "duplicate path", "main")
        self.rejected(document(folder("R", MAIN) * 2), "duplicate line", "R")
        self.rejected(document(folder("R", WEST + EAST)), "path Folder")
        self.rejected(document(folder("R", folder("single", WEST + WEST))), "two distinct")
        for bad, message in ((EAST.replace("station_id", "other"), "station_id"),
                             (point(" \ufeff", "East", "0,0"), "station_id"),
                             (point("E", "", "0,0"), "name"),
                             (EAST.replace("Point", "LineString"), "Point")):
            with self.subTest(bad=bad):
                self.rejected(document(folder("R", folder("abc", WEST + bad))),
                              "'R'", "'abc'", "Placemark 2", message)

    def test_bad_line_styles(self):
        line = folder("L", "<styleUrl>#ink</styleUrl>" + MAIN)
        for color in ("", "112233", "#ff112233", "gg112233", "ffeeabcx", "123456789"):
            with self.subTest(color=color):
                style = f'<Style id="ink"><LineStyle><color>{color}</color></LineStyle></Style>'
                self.rejected(document(style + line), "ink", "color")
        self.rejected(document(line), "styleUrl", "ink")
        self.rejected(document('<Style id="ink"/>' * 2 + line), "duplicate", "ink")
        bad = "<Style><LineStyle><color>oops</color></LineStyle></Style>"
        self.rejected(document(folder("L", bad + MAIN)), "color")
        repeated = '<Style id="ink"><LineStyle><color>ff000000</color><color>oops</color></LineStyle></Style>'
        self.rejected(document(repeated + line), "ink", "color")

    def test_external_references_are_rejected(self):
        for url in ("https://example.invalid/colors.kml#ink", "file:///style.kml#ink", "other.kml#ink"):
            with self.subTest(url=url):
                ref = f"<styleUrl>{url}</styleUrl>"
                self.rejected(document(folder("L", ref + MAIN)), "styleUrl", "local")
                self.rejected(document(folder("L", MAIN.replace("<Point>", ref + "<Point>"))), "styleUrl")
        line = folder("L", MAIN)
        self.rejected(document(line + "<NetworkLink/>"), "external")
        self.rejected('<!DOCTYPE kml SYSTEM "other.dtd">' + document(line), "DOCTYPE")


if __name__ == "__main__":
    unittest.main()
