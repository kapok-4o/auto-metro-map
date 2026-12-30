import json
import subprocess
import sys
import unittest
from html.parser import HTMLParser
from pathlib import Path
from urllib.parse import quote

from rider_page import render_page


class PageParser(HTMLParser):
    def __init__(self):
        super().__init__(convert_charrefs=True)
        self.tags = []
        self.ids = []
        self.hrefs = []
        self.text = []
        self.paths = []
        self.stations = []
        self._path = None
        self._station = None

    def handle_starttag(self, tag, attrs):
        attributes = dict(attrs)
        self.tags.append(tag)
        if "id" in attributes:
            self.ids.append(attributes["id"])
        if tag == "a" and "href" in attributes:
            self.hrefs.append(attributes["href"])
        if tag == "section" and attributes.get("data-kind") == "path":
            self._path = {
                "line": attributes["data-line-id"],
                "index": int(attributes["data-path-index"]),
                "stations": [],
            }
        elif tag == "section" and attributes.get("data-kind") == "station":
            self._station = {
                "id": attributes["data-station-id"],
                "walks": [],
            }
        elif tag == "a" and self._path is not None and attributes.get("data-station-id"):
            self._path["stations"].append(attributes["data-station-id"])
        elif tag == "a" and self._station is not None and attributes.get("data-transfer") == "walking":
            self._station["walks"].append(attributes["data-station-id"])

    def handle_endtag(self, tag):
        if tag == "section" and self._path is not None:
            self.paths.append(self._path)
            self._path = None
        elif tag == "section" and self._station is not None:
            self.stations.append(self._station)
            self._station = None

    def handle_data(self, data):
        self.text.append(data)


class RiderPageTests(unittest.TestCase):
    network = {
        "name": 'City <Metro> "地铁"',
        "attribution": 'Source <&> "quoted"',
        "stations": [
            {"id": "a", "name": 'Alpha <&> "East"', "lon": 0, "lat": 0},
            {"id": "j", "name": '同站 <站> "Hub"', "names": {"zh-Hans": '枢纽 <一>'}, "lon": 1, "lat": 1},
            {"id": "b", "name": "Beta", "lon": 2, "lat": 2},
            {"id": "c", "name": "Branch", "lon": 3, "lat": 3},
            {"id": "w", "name": '同站 <站> "Hub"', "names": {"en": "Same Hub"}, "lon": 4, "lat": 4},
            {"id": "x", "name": "Exit", "lon": 5, "lat": 5},
        ],
        "lines": [
            {"id": "red", "name": "Red", "short": "R", "color": "#d7263d",
             "paths": [["a", "j", "b"], ["a", "j", "c"]]},
            {"id": "blue", "name": "Blue", "color": "#2463eb", "paths": [["j", "x", "j"]]},
            {"id": "green", "name": "Green", "color": "#16803c", "paths": [["w", "a"]]},
        ],
        "links": [["j", "w"], ["w", "j"]],
    }

    def parse(self, html):
        parser = PageParser()
        parser.feed(html)
        parser.close()
        return parser

    def test_page_has_reachable_unique_links_and_path_order(self):
        html = render_page(self.network)
        parser = self.parse(html)

        self.assertNotIn("<script", html.lower())
        self.assertNotRegex(html.lower(), r'<(?:link|iframe|img)\b')
        self.assertEqual(len(parser.ids), len(set(parser.ids)))
        targets = set(parser.ids)
        self.assertTrue(parser.hrefs)
        self.assertTrue(all(href.startswith("#") and href[1:] in targets for href in parser.hrefs))

        self.assertIn('City <Metro> "地铁"', "".join(parser.text))
        self.assertIn('Alpha <&> "East"', "".join(parser.text))
        self.assertIn('枢纽 <一>', "".join(parser.text))
        self.assertNotIn("metro", parser.tags)
        self.assertIn("return to the first station", "".join(parser.text).lower())

        paths = {(path["line"], path["index"]): path["stations"] for path in parser.paths}
        self.assertEqual(paths[("red", 0)], ["a", "j", "b"])
        self.assertEqual(paths[("red", 1)], ["a", "j", "c"])
        self.assertEqual(paths[("blue", 0)], ["j", "x", "j"])

        station_sections = {station["id"]: station for station in parser.stations}
        self.assertEqual(len(station_sections), len(self.network["stations"]))
        self.assertEqual(station_sections["j"]["walks"], ["w"])
        self.assertEqual(station_sections["w"]["walks"], ["j"])

        self.assertIn("#line-red", parser.hrefs)
        self.assertIn("#station-j", parser.hrefs)
        self.assertIn("#station-w", parser.hrefs)

    def test_command_rejects_unknown_station_references(self):
        invalid = json.loads(json.dumps(self.network))
        invalid["lines"][0]["paths"][0][-1] = "missing"
        command = [sys.executable, str(Path(__file__).with_name("rider_page.py"))]
        result = subprocess.run(command, input=json.dumps(invalid), text=True, capture_output=True)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("unknown station", result.stderr.lower())

    def test_command_writes_html_to_stdout(self):
        command = [sys.executable, str(Path(__file__).with_name("rider_page.py"))]
        result = subprocess.run(command, input=json.dumps(self.network, ensure_ascii=False), text=True, capture_output=True)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("<!doctype html>", result.stdout.lower())
        self.assertIn("City &lt;Metro&gt;", result.stdout)


if __name__ == "__main__":
    unittest.main()
