"""Run from the repository root with python3 -B tools/test_gpx_in.py."""

import json
import subprocess
import sys
import unittest


def gpx(body):
    return f'<gpx xmlns="http://www.topografix.com/GPX/1/1" version="1.1" creator="test">{body}</gpx>'


def route(points, number="7", name="河岸线"):
    return f"<rte><name>{name}</name><number>{number}</number>{points}</rte>"


WEST = '<rtept lat="40.5" lon="-73.01"><name>西站</name></rtept>'
HUB = '<rtept lat="40.50" lon="-73.00"><name>中央</name></rtept>'
EAST = '<rtept lat="40.5" lon="-72.99"><name>东站</name></rtept>'


def run_import(xml, *args):
    return subprocess.run(
        [sys.executable, "-B", "tools/gpx_in.py", "-", "--name", "河谷", *args],
        input=xml, capture_output=True, encoding="utf-8")


class GpxTest(unittest.TestCase):
    def imported(self, xml, *args):
        result = run_import(xml, *args)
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

    def rejected(self, xml, location, *args):
        result = run_import(xml, *args)
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(result.stdout, "")
        self.assertNotIn("Traceback", result.stderr)
        self.assertIn(location, result.stderr)
        return result.stderr

    def test_branches_and_return_trips_keep_their_stop_order(self):
        branch = '<rtept lat="40.51" lon="-73"><name>西站</name></rtept>'
        shared = '<rtept lat="40.500" lon="-73"><name>中央</name></rtept>'
        xml = gpx(route(WEST + HUB + EAST) + route(EAST + shared + WEST)
                  + route(WEST + shared + branch))
        network = self.imported(xml, "--color", "7=#aB1234")
        self.assertEqual(network["name"], "河谷")
        stops = {(s["name"], s["lon"], s["lat"]): s["id"] for s in network["stations"]}
        self.assertEqual(len(network["stations"]), 4)
        west, hub = stops["西站", -73.01, 40.5], stops["中央", -73, 40.5]
        east, north = stops["东站", -72.99, 40.5], stops["西站", -73, 40.51]
        self.assertEqual(network["lines"], [{
            "id": "7", "name": "河岸线", "color": "#aB1234",
            "paths": [[west, hub, east], [east, hub, west], [west, hub, north]],
        }])

    def test_prefixed_gpx_ignores_waypoints_tracks_and_extensions(self):
        xml = """<g:gpx xmlns:g="http://www.topografix.com/GPX/1/1" xmlns:x="urn:other"
                        version="1.1" creator="test">
          <g:wpt lat="12" lon="30"><g:name>Waypoint</g:name></g:wpt>
          <g:rte>
            <g:name>Bay &amp; Pier</g:name><g:number>03</g:number>
            <g:extensions><x:rtept/><g:rtept/></g:extensions>
            <g:rtept lat="1" lon="-2"><g:name>Bay</g:name></g:rtept>
            <g:rtept lat="1" lon="-2"><g:name>Pier</g:name></g:rtept>
          </g:rte>
          <g:trk><g:trkseg><g:trkpt lat="1" lon="2"/></g:trkseg></g:trk>
          <g:extensions><x:rte/></g:extensions>
        </g:gpx>"""
        network = self.imported(xml)
        line, = network["lines"]
        self.assertEqual((line["id"], line["name"]), ("03", "Bay & Pier"))
        stops = {s["id"]: s["name"] for s in network["stations"]}
        self.assertCountEqual(stops.values(), ["Bay", "Pier"])
        path, = line["paths"]
        self.assertEqual([stops[s] for s in path], ["Bay", "Pier"])

    def test_loop_and_out_and_back_reuse_station_ids(self):
        end = '<rtept lon="-73.0100" lat="40.500"><name>西站</name></rtept>'
        network = self.imported(gpx(route(WEST + HUB + EAST + end)
                                    + route(WEST + HUB + EAST + HUB + end)))
        stops = {s["name"]: s["id"] for s in network["stations"]}
        west, hub, east = stops["西站"], stops["中央"], stops["东站"]
        self.assertEqual(network["lines"][0]["paths"], [
            [west, hub, east, west], [west, hub, east, hub, west],
        ])

    def test_same_name_at_different_longitudes_or_latitudes(self):
        points = WEST + WEST.replace("-73.01", "-73.02") + WEST.replace("40.5", "40.6")
        network = self.imported(gpx(route(points)))
        positions = {s["id"]: (s["lon"], s["lat"]) for s in network["stations"]}
        path, = network["lines"][0]["paths"]
        self.assertEqual([positions[s] for s in path], [
            (-73.01, 40.5), (-73.02, 40.5), (-73.01, 40.6),
        ])

    def test_line_order_does_not_change_ids_or_default_colors(self):
        first = route(WEST + HUB)
        second = route(HUB + EAST, "9", "山线")
        normal = self.imported(gpx(first + second))
        reverse = self.imported(gpx(second + first))
        self.assertEqual(normal["stations"], reverse["stations"])
        self.assertEqual(len(normal["stations"]), 3)
        a, b = normal["lines"]
        self.assertEqual(reverse["lines"], [b, a])
        self.assertEqual(a["paths"][0][-1], b["paths"][0][0])
        self.assertNotEqual(a["color"], b["color"])
        custom = self.imported(gpx(first + second), "--color", "9=#123456")
        self.assertEqual(custom["lines"], [a, dict(b, color="#123456")])
        both = self.imported(gpx(first + second), "--color", "9=#123456", "--color", "7=#aabbcc")
        self.assertEqual(both["lines"], [dict(a, color="#aabbcc"), dict(b, color="#123456")])

    def test_no_routes_or_wrong_namespace(self):
        tracks = '<trk><trkseg><trkpt lat="1" lon="-2"><name>A</name></trkpt></trkseg></trk>'
        self.assertIn("trk", self.rejected(gpx(tracks), "gpx: no rte"))
        self.rejected(gpx('<wpt lon="1" lat="2"><name>A</name></wpt>'), "gpx: no rte")
        valid = gpx(route(WEST + HUB))
        self.rejected(valid.replace("/GPX/1/1", "/GPX/1/0"), "GPX 1.1")
        self.rejected(valid.replace('version="1.1"', 'version="1.0"'), "GPX 1.1")
        self.rejected(valid[:-1], "line 1")

    def test_bad_second_route_discards_the_valid_first_route(self):
        valid = route(WEST + HUB)
        for bad, field in [
            (route(HUB + EAST, name="另一条线"), "/name"),
            (route(HUB + EAST, name="  "), "/name"),
            (valid.replace("<number>7</number>", ""), "/number"),
            (route(HUB), "/rtept"),
            (route(HUB + HUB), "/rtept"),
            (route(HUB + '<rtept lat="1" lon="2"/>'), "/rtept[2]/name"),
            (route(HUB + EAST.replace("东站", "  ")), "/rtept[2]/name"),
        ]:
            with self.subTest(bad=bad):
                self.rejected(gpx(valid + bad), "gpx/rte[2]" + field)

    def test_invalid_coordinates_identify_route_point_and_attribute(self):
        for attrs, field in [
            ('lon="-180.000000000000001" lat="0"', "lon"),
            ('lon="181" lat="0"', "lon"),
            ('lon="1" lat="90.1"', "lat"),
            ('lon="1" lat="-91"', "lat"),
            ('lon="NaN" lat="0"', "lon"),
            ('lon="1" lat="inf"', "lat"),
            ('lon="1_0" lat="5"', "lon"),
            ('lat="0"', "lon"),
        ]:
            with self.subTest(attrs=attrs):
                point = f"<rtept {attrs}><name>South</name></rtept>"
                self.rejected(gpx(route(WEST + HUB) + route(EAST + point)),
                              "gpx/rte[2]/rtept[2]/@" + field)

    def test_invalid_overrides_are_reported_before_output(self):
        xml = gpx(route(WEST + HUB))
        self.rejected(xml, "--color", "--color", "7=#abc")
        self.rejected(xml, "unknown line", "--color", "8=#abcdef")
        self.rejected(xml, "duplicate line", "--color", "7=#111111", "--color", "7=#222222")
        self.rejected(xml, "--name", "--name", "  ")


if __name__ == "__main__":
    unittest.main()
