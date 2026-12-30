"""Offline checks for the GeoJSON importer. Run python3 -B tools/test_geojson_in.py."""

import json
import subprocess
import sys
import unittest


def point(station_id, lon, lat):
    return {"type": "Feature", "properties": {"id": station_id, "name": "站 " + station_id},
            "geometry": {"type": "Point", "coordinates": [lon, lat]}}


def line(coordinates, line_id="R", path_id="main"):
    return {"type": "Feature", "properties": {"line_id": line_id, "name": "Line " + line_id,
                                             "color": "#Ab1234", "path_id": path_id},
            "geometry": {"type": "LineString", "coordinates": coordinates}}


def run_import(features, tolerance=5):
    data = {"type": "FeatureCollection", "features": features}
    return subprocess.run(
        [sys.executable, "-B", "tools/geojson_in.py", "-", "--name", "试验线网",
         "--tolerance-m", str(tolerance)],
        input=json.dumps(data), capture_output=True, encoding="utf-8")


class GeoJsonTest(unittest.TestCase):
    def imported(self, features, tolerance=5):
        result = run_import(features, tolerance)
        self.assertEqual(result.returncode, 0, result.stderr)
        network = json.loads(result.stdout)
        check = subprocess.run(
            ["node", "--experimental-strip-types", "--input-type=module", "-e", """
                import {readFileSync} from 'node:fs'
                import {parseNetwork, firstUnservedStation} from './web/src/network.ts'
                const parsed = parseNetwork(readFileSync(0, 'utf8'))
                if (firstUnservedStation(parsed)) throw Error('unserved station')
                console.log(JSON.stringify(parsed))
            """], input=result.stdout, capture_output=True, encoding="utf-8")
        self.assertEqual(check.returncode, 0, check.stderr)
        # parseNetwork supplies an empty list when walking links are omitted.
        self.assertEqual(json.loads(check.stdout), {"links": [], **network})
        return network

    def rejected(self, features, *messages, tolerance=5):
        result = run_import(features, tolerance)
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(result.stdout, "")
        self.assertNotIn("Traceback", result.stderr)
        for message in messages:
            self.assertIn(message, result.stderr)
        return result.stderr

    def test_bends_are_not_stops_and_points_can_serve_both_lines(self):
        network = self.imported([
            point("north", 12.01, 48.009),
            line([[12, 48], [12.01, 48], [12.01, 48.01]]),
            point("east", 12.02, 48.005),
            point("west", 12.002, 48),
            line([[12.01, 48.005], [12.02, 48.005]], "B"),
            point("hub", 12.01002, 48.005),
        ])
        self.assertEqual(network["name"], "试验线网")
        self.assertEqual(len(network["stations"]), 4)
        stations = {s["id"]: s for s in network["stations"]}
        self.assertEqual(stations["hub"], {"id": "hub", "name": "站 hub", "lon": 12.01002, "lat": 48.005})
        self.assertEqual(network["lines"], [
            {"id": "R", "name": "Line R", "color": "#Ab1234", "paths": [["west", "hub", "north"]]},
            {"id": "B", "name": "Line B", "color": "#Ab1234", "paths": [["hub", "east"]]},
        ])

    def test_nearest_leg_and_reverse_path(self):
        # Both legs are within 10 m of each middle stop. Their nearest legs differ.
        track = [[0, 0], [.01, 0], [.01, .00012], [0, .00012]]
        network = self.imported([
            line(track), point("D", 0, .00012), point("B", .007, .00004),
            point("C", .003, .00008), point("A", 0, 0), line(track[::-1], path_id="back"),
        ], 10)
        route, = network["lines"]
        self.assertEqual(route["paths"], [["A", "B", "C", "D"], ["D", "C", "B", "A"]])

    def test_tolerance_in_metres_includes_boundary_and_clamps_to_endpoints(self):
        track = line([[0, 0], [.01, 0]])
        features = [track, point("A", 0, 0), point("B", .005, 10 / 110574)]
        self.assertEqual(self.imported(features, 10)["lines"][0]["paths"], [["A", "B"]])
        error = self.rejected(features, "features[2]", "unmatched", "features[0]", "two distinct",
                              tolerance=9.99)
        self.assertNotIn("features[1]", error)
        self.rejected(features + [point("past", .0102, 0)], "features[3]", "unmatched", tolerance=10)

    def test_longitude_scale_at_high_latitude(self):
        features = [line([[10, 59.99], [10, 60.01]]), point("A", 10, 60.01),
                    point("B", 10.0001, 60)]
        self.assertEqual(self.imported(features, 6)["lines"][0]["paths"], [["B", "A"]])
        self.rejected(features, "features[2]", "unmatched", tolerance=5)

    def test_loop_seam_and_shared_vertices_count_once(self):
        ring = line([[0, 0], [.01, 0], [.01, 0], [.01, .01], [0, .01], [0, 0]])
        others = [ring, point("C", 0, .005), point("B", .01, 0)]
        with_seam = self.imported([*others, point("A", 0, 0)], 0)
        self.assertEqual(with_seam["lines"][0]["paths"], [["A", "B", "C", "A"]])
        without_seam = self.imported(others, 0)
        self.assertEqual(without_seam["lines"][0]["paths"], [["B", "C", "B"]])
        self.rejected([ring, point("A", 0, 0)], "features[0]", "two distinct")

    def test_different_visits_are_ambiguous_even_at_the_same_coordinates(self):
        crossing = line([[0, 0], [.01, .01], [0, .01], [.01, 0]])
        self.rejected([point("A", 0, 0), crossing, point("X", .005, .005)],
                      "features[2]", "features[1]", "ambiguous", tolerance=0)
        hairpin = line([[0, 0], [.01, 0], [.01, .0002], [0, .0002]])
        features = [hairpin, point("A", 0, 0), point("X", .005, .0001), point("B", 0, .0002)]
        self.rejected(features, "features[2]", "features[0]", "ambiguous", tolerance=12)
        # An out-of-range tie has no bearing on a different path serving X.
        network = self.imported(features + [line([[0, 0], [.005, .0001]], "B")], 1)
        self.assertEqual(network["lines"][0]["paths"], [["A", "B"]])

    def test_two_stations_at_one_distance_have_no_order(self):
        self.rejected([line([[0, 0], [.01, 0]]), point("A", .005, .00001), point("B", .005, 0)],
                      "features[0]", "features[1]", "features[2]", "ambiguous")

    def test_duplicates_and_inconsistent_lines_do_not_emit_the_valid_part(self):
        features = [line([[0, 0], [.01, 0]]), point("A", 0, 0), point("B", .01, 0)]
        self.rejected(features + [point("A", .004, 0)], "features[3]", "duplicate", "id")
        self.rejected(features + [line([[.01, 0], [0, 0]])], "features[3]", "duplicate", "path_id")
        branch = line([[0, 0], [.01, 0]], path_id="branch")
        branch["properties"]["color"] = "#ffffff"
        self.rejected(features + [branch], "features[3]", "conflicting")
        self.rejected(features + [line([[0, 0], [0, .01]], "B")], "features[3]", "two distinct")
        self.rejected(features + [point("C", .01, .01)], "features[3]", "unmatched")

    def test_geographic_and_local_limits(self):
        for pair in ([181, 0], [0, -91], [False, 1], [0, float("nan")], [0], ["0", 0]):
            with self.subTest(pair=pair):
                self.rejected([line([[0, 0], pair])], "features[0].geometry.coordinates[1]")
        self.rejected([point("A", -181, 0)], "features[0].geometry.coordinates")
        self.rejected([line([[179.99, 0], [-179.99, 0]])], "features[0]", "antimeridian")
        self.rejected([line([[179, 0], [180, 0]]), point("A", -179.99, 0)],
                      "features[1]", "antimeridian")
        for pair in ([3, 0], [0, -3]):
            self.rejected([point("A", 0, 0), point("B", *pair)], "features[1]", "local")
        self.rejected([line([[1, 86], [1.01, 86]])], "features[0]", "local")

    def test_malformed_features_and_invalid_tolerance(self):
        self.rejected([], "features")
        self.rejected([None], "features[0]")
        unsupported = line([[0, 0], [0, .01]])
        unsupported["geometry"]["type"] = "MultiPoint"
        self.rejected([unsupported], "features[0].geometry")
        self.rejected([line([[0, 0]])], "features[0]", "coordinates")
        self.rejected([line([[0, 0], [0, 0]])], "features[0]", "zero-length")
        self.rejected([point(" \ufeff", 0, 0)], "features[0]", "id")
        for key, value in (("color", "#abcd"), ("name", "\x00"), ("name", "\ud800"),
                           ("path_id", ""), ("line_id", 1)):
            feature = line([[0, 0], [0, .01]])
            feature["properties"][key] = value
            self.rejected([feature], f"features[0].properties.{key}")
        for tolerance in (-1, "inf", "nan"):
            self.rejected([point("A", 0, 0)], "tolerance", tolerance=tolerance)


if __name__ == "__main__":
    unittest.main()
