"""Offline water import checks. Run python3 -B tools/test_water_in.py."""

import io
import json
import subprocess
import sys
import unittest
from contextlib import redirect_stderr, redirect_stdout
from copy import deepcopy
from pathlib import Path
from unittest.mock import patch

if __package__:
    from . import water_in
else:
    import water_in


def network():
    return {
        "name": "港城", "names": {"en": "Port"}, "attribution": "Transit survey",
        "stations": [{"id": "a", "name": "西", "lon": 121, "lat": 31},
                     {"id": "b", "name": "东", "lon": 121.06, "lat": 31}],
        "lines": [{"id": "1", "name": "Red", "color": "#aa2222", "mode": "rail",
                   "short": "R", "paths": [["a", "b"], ["b", "a"]]}],
        "links": [["a", "b"]],
        "water": [{"kind": "river", "name": "溪", "points": [[121, 31], [121, 31.01]]}],
    }


def feature(kind, coordinates, **properties):
    return {"type": "Feature", "properties": properties,
            "geometry": {"type": kind, "coordinates": coordinates}}


def collection(*features, **metadata):
    return {"type": "FeatureCollection", "features": list(features), **metadata}


def run_import(base, layer, *args):
    return subprocess.run([sys.executable, "-B", "tools/water_in.py", "-", "-", *args],
                          input=json.dumps(base) + "\n" + json.dumps(layer) + "\n",
                          capture_output=True, encoding="utf-8")


def in_water(rings, x, y):
    """Count crossings of a ray to the east, including each implicit closing edge."""
    inside = False
    for ring in rings:
        a, b = ring[-1]
        for c, d in ring:
            if (b > y) != (d > y) and x < a + (c - a) * (y - b) / (d - b):
                inside = not inside
            a, b = c, d
    return inside


class WaterTest(unittest.TestCase):
    def imported(self, base, layer, *args):
        result = run_import(base, layer, *args)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stderr, "")
        output = json.loads(result.stdout)
        check = subprocess.run(
            ["node", "--experimental-strip-types", "--input-type=module", "-e", """
                import {readFileSync} from 'node:fs'
                import {parseNetwork} from './web/src/network.ts'
                console.log(JSON.stringify(parseNetwork(readFileSync(0, 'utf8'))))
            """], input=result.stdout, encoding="utf-8", capture_output=True)
        self.assertEqual(check.returncode, 0, check.stderr)
        self.assertEqual(json.loads(check.stdout), {"links": [], **output})
        return output

    def test_append_river_parts_without_changing_transit(self):
        base = network()
        reaches = [[[121, 31], [121.01, 31.02]], [[121.03, 31], [121.04, 31.01]]]
        props = {"name": "双河", "names": {"en": "Twin River"}, "width_m": 23.5}
        layer = collection(feature("MultiLineString", reaches, **props), attribution="Lake survey")
        result = self.imported(base, layer)
        rivers = [dict(kind="river", points=points, **props) for points in reaches]
        self.assertEqual(result, {
            **base, "attribution": "Transit survey | Lake survey", "water": base["water"] + rivers,
        })

    def test_same_winding_island_stays_dry_after_splitting_polygons(self):
        shore = [[121, 31], [121.04, 31], [121.04, 31.04], [121, 31.04]]
        island = [[121.01, 31.01], [121.03, 31.01], [121.03, 31.03], [121.01, 31.03]]
        pond = [[121.05, 31], [121.06, 31], [121.05, 31.01]]
        lake = [[shore[0], *shore, shore[0], shore[0]], [*island, island[0]]]
        props = {"name": "湖群", "names": {"en": "Lakes", "local": "湖群"}}
        layer = collection(feature("MultiPolygon", [lake, [[*pond, pond[0]]]], **props))
        base = network()
        del base["water"], base["links"], base["attribution"]
        result = self.imported(base, layer, "--attribution", "湖岸测绘")
        self.assertEqual(result, {**base, "attribution": "湖岸测绘", "water": [
            dict(kind="area", rings=[shore, island], **props),
            dict(kind="area", rings=[pond], **props),
        ]})
        rings = result["water"][0]["rings"]
        self.assertTrue(in_water(rings, 121.005, 31.02))
        self.assertFalse(in_water(rings, 121.02, 31.02))
        self.assertFalse(in_water(rings, 120.99, 31.02))

    def test_line_keeps_return_leg_and_only_area_loses_closing_point(self):
        loop = [[121, 31], [121.01, 31], [121, 31.01], [121, 31]]
        layer = collection(feature("Polygon", [loop], name="湾", source="Survey"),
                           feature("LineString", loop, name="沟", source="Survey"))
        base = network()
        result = self.imported(base, layer)
        self.assertEqual(result["attribution"], "Transit survey | Survey")
        self.assertEqual(result["water"], base["water"] + [
            {"kind": "area", "name": "湾", "rings": [loop[:-1]]},
            {"kind": "river", "name": "沟", "points": loop},
        ])

    def test_read_only_local_files_and_extra_metadata(self):
        base = network()
        base["attribution"] = "Transit survey | Town maps"
        base["notes"] = {"year": 2025}
        layer = collection(feature("LineString", [[-180, -90], [180, 90]], name="界河"),
                           source=base["attribution"])
        original = deepcopy((base, layer))
        expected = water_in.add_water(base, layer)
        self.assertEqual((base, layer), original)
        self.assertEqual(expected["attribution"], base["attribution"])
        self.assertEqual(expected["notes"], base["notes"])
        # Exercise file arguments without creating any fixtures on disk.
        files = {"city.json": json.dumps(base, indent=2).encode(),
                 "lakes.geojson": json.dumps(layer, ensure_ascii=False, indent=2).encode("utf-8-sig")}

        def read_only(path, mode="r", *args, **kwargs):
            self.assertEqual(mode, "rb")
            return io.BytesIO(files[Path(path).name])

        with patch("io.open", read_only):
            out, err = io.StringIO(), io.StringIO()
            with redirect_stdout(out), redirect_stderr(err):
                self.assertEqual(water_in.main(list(files)), 0, err.getvalue())
            self.assertEqual(json.loads(out.getvalue()), expected)
            files["lakes.geojson"] = b'{"type":'
            out, err = io.StringIO(), io.StringIO()
            with redirect_stdout(out), redirect_stderr(err):
                self.assertEqual(water_in.main(list(files)), 2)
            self.assertEqual(out.getvalue(), "")
            self.assertIn("lakes.geojson", err.getvalue())

    def test_help_example_is_a_working_layer(self):
        help_text = subprocess.run([sys.executable, "-B", "tools/water_in.py", "--help"],
                                   capture_output=True, encoding="utf-8", check=True).stdout
        start = help_text.index('{"type":"FeatureCollection"')
        layer, _ = json.JSONDecoder().raw_decode(help_text[start:])
        result = self.imported(network(), layer, "--attribution", "Town survey")
        self.assertEqual(result["attribution"], "Transit survey | Town survey")
        self.assertEqual([body["kind"] for body in result["water"][-2:]], ["river", "area"])


class ErrorTest(unittest.TestCase):
    def setUp(self):
        self.line = feature("LineString", [[121, 31], [121.01, 31]], name="溪")
        self.ring = [[121, 31], [121.04, 31], [121.04, 31.04], [121, 31]]

    def rejected(self, layer, message, *args, base=None):
        result = run_import(network() if base is None else base, layer, *args)
        self.assertEqual(result.returncode, 2, result.stderr)
        self.assertEqual(result.stdout, "")
        self.assertNotIn("Traceback", result.stderr)
        self.assertIn(message, result.stderr)
        return result.stderr

    def bad_feature(self, item, field):
        # A valid first feature must never leak through on failure.
        return self.rejected(collection(self.line, item, source="Survey"), "features[1]" + field)

    def test_bad_width_is_not_omitted_or_coerced(self):
        for width in (0, -1, True, "5", None, float("inf"), float("nan"), 10**400):
            with self.subTest(width=width):
                self.bad_feature(feature("MultiLineString", [self.ring], name="溪", width_m=width),
                                 ".properties.width_m")

    def test_bad_vertices_report_original_part_ring_vertex_and_axis(self):
        for pair, axis in (([31, 121], "[1]"), ([-181, 31], "[0]"), ([True, 0], "[0]"),
                           ([121, float("nan")], "[1]"), ([float("-inf"), 0], "[0]"),
                           ([121, "31"], "[1]"), ([121], ""), ([121, 31, 5], ""), (None, "")):
            with self.subTest(pair=pair):
                hole = [[121.01, 31.001], [121.01, 31.001], pair, [121.02, 31.01], [121.01, 31.001]]
                item = feature("MultiPolygon", [[self.ring], [self.ring, hole]], name="湖")
                self.bad_feature(item, ".geometry.coordinates[1][1][2]" + axis)
        swapped = feature("MultiLineString", [self.ring, [[121, 31], [31, 121]]], name="溪")
        error = self.bad_feature(swapped, ".geometry.coordinates[1][1][1]")
        self.assertIn("longitude, latitude", error)

    def test_empty_short_degenerate_and_unclosed_parts(self):
        a, b, c, _ = self.ring
        for kind, coords, path in (
            ("LineString", [a], "[0]"), ("LineString", [a, a], "[1]"),
            ("MultiLineString", [], ""), ("MultiLineString", [self.ring, []], "[1]"),
            ("Polygon", [], ""), ("Polygon", [[a, b, a]], "[0][2]"),
            ("Polygon", [[a, b, b, a, a]], "[0][4]"), ("Polygon", [[a, b, c, b]], "[0][3]"),
            ("MultiPolygon", [], ""), ("MultiPolygon", [[self.ring], []], "[1]"),
        ):
            with self.subTest(kind=kind, coords=coords):
                self.bad_feature(feature(kind, coords, name="水"), ".geometry.coordinates" + path)

    def test_malformed_feature_or_properties(self):
        self.rejected({}, "FeatureCollection")
        self.rejected(collection(), "features")
        self.bad_feature(None, "")
        self.bad_feature(feature("Point", [121, 31], name="站"), ".geometry")
        self.bad_feature(dict(self.line, geometry=None), ".geometry")
        self.bad_feature(dict(self.line, properties=None), ".properties")
        for props, field in (({}, "name"), ({"name": "  "}, "name"), ({"name": "A\x00"}, "name"),
                             ({"name": "A", "names": []}, "names"),
                             ({"name": "A", "names": {"en": 3}}, "names.en")):
            with self.subTest(props=props):
                self.bad_feature(dict(self.line, properties=props), ".properties." + field)

    def test_each_feature_needs_a_source_even_when_network_has_a_credit(self):
        credited = feature("Polygon", [self.ring], name="湖", source="Lake survey")
        self.rejected(collection(credited, self.line), "features[1]")
        self.rejected(collection(self.line), "--attribution", "--attribution", " ")
        self.rejected(collection(self.line, attribution=False), "attribution")
        self.bad_feature(feature("Polygon", [self.ring], name="湖", source="\x00"), ".properties.source")

    def test_invalid_base_is_not_exported(self):
        layer = collection(self.line, source="Survey")
        for change, field in (
            ({"stations": None}, "stations"),
            ({"links": [["a", "missing"]]}, "links[0]"),
            ({"water": {}}, "water"),
            ({"water": [dict(network()["water"][0], width_m=-2)]}, "water[0].width_m"),
            ({"water": [{"name": "池", "kind": "area", "rings": [[]]}]}, "water[0].rings[0]"),
        ):
            with self.subTest(field=field):
                self.rejected(layer, field, base={**network(), **change})


if __name__ == "__main__":
    unittest.main()
