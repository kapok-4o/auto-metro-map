"""Offline checks for the exporter. Run python3 -B tools/test_geojson_out.py."""

import json
import subprocess
import sys
import unittest


def network():
    return {
        "name": "湾区", "attribution": "湾区交通开放数据",
        "stations": [
            {"id": "hub", "name": "中央", "lon": -122.01345678, "lat": -33.21},
            {"id": "a", "name": "渡口", "lon": -122.02, "lat": -33.201},
            {"id": "b", "name": "渡口", "lon": -122.02001, "lat": -33.20102},
            {"id": "c", "name": "北岸", "lon": -122.01, "lat": -33.19},
        ],
        "lines": [
            {"id": "R", "name": "红线", "color": "#Ab1234",
             "paths": [["a", "hub"], ["a", "hub", "b"]]},
            {"id": "B", "name": "环线", "color": "#1122ff",
             "paths": [["hub", "c", "b", "hub"]]},
        ],
        "links": [["a", "b"]],
        "water": [{"kind": "river", "name": "河", "points": [[-122, -33.2], [-122.1, -33.2]]}],
    }


def run_export(data):
    return subprocess.run([sys.executable, "-B", "tools/geojson_out.py", "-"],
                          input=json.dumps(data), capture_output=True, encoding="utf-8")


class GeoJsonOutTest(unittest.TestCase):
    def rejected(self, data, *messages):
        result = run_export(data)
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(result.stdout, "")
        self.assertNotIn("Traceback", result.stderr)
        for message in messages:
            self.assertIn(message, result.stderr)

    def test_original_positions_and_stop_order_for_every_feature(self):
        data = network()
        result = run_export(data)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout, run_export(data).stdout)
        collection = json.loads(result.stdout)
        self.assertEqual(collection["type"], "FeatureCollection")
        self.assertEqual(collection["name"], data["name"])
        self.assertEqual(collection["attribution"], data["attribution"])
        features = iter(collection["features"])
        positions = {}
        for station in data["stations"]:
            feature = next(features)
            self.assertEqual(feature["type"], "Feature")
            props = feature["properties"]
            self.assertEqual(props["id"], station["id"])
            self.assertEqual(props["name"], station["name"])
            serving = [line["id"] for line in data["lines"]
                       if any(station["id"] in path for path in line["paths"])]
            self.assertEqual(props["line_ids"], serving)
            point = [station["lon"], station["lat"]]
            positions[station["id"]] = point
            self.assertEqual(feature["geometry"], {"type": "Point", "coordinates": point})

        for line in data["lines"]:
            for index, path in enumerate(line["paths"]):
                feature = next(features)
                self.assertEqual(feature["type"], "Feature")
                props = feature["properties"]
                self.assertEqual(props["line_id"], line["id"])
                self.assertEqual(props["name"], line["name"])
                self.assertEqual(props["color"], line["color"])
                self.assertEqual(props["path_index"], index)
                self.assertEqual(props["path_id"], str(index))
                self.assertEqual(props["station_ids"], path)
                self.assertIn("stops", props["geometry_source"])
                self.assertEqual(feature["geometry"], {
                    "type": "LineString", "coordinates": [positions[sid] for sid in path],
                })
        self.assertEqual(list(features), [])

    def test_bounds_unused_station_and_optional_metadata(self):
        data = network()
        del data["attribution"]
        data["names"] = {"en": "Bay"}
        data["stations"][0].update(lon=-180, lat=90, names={"en": "Central"})
        data["stations"].append({"id": "R", "name": "无人岛", "lon": 180, "lat": -90})
        data["lines"][0].update(short="红", mode="tram")
        result = run_export(data)
        self.assertEqual(result.returncode, 0, result.stderr)
        collection = json.loads(result.stdout)
        self.assertEqual(collection["names"], data["names"])
        features = collection["features"]
        self.assertEqual(features[0]["geometry"]["coordinates"], [-180, 90])
        self.assertEqual(features[0]["properties"]["names"], {"en": "Central"})
        unused = features[len(data["stations"]) - 1]
        self.assertEqual(unused["geometry"]["coordinates"], [180, -90])
        self.assertEqual(unused["properties"]["line_ids"], [])
        branch = features[len(data["stations"])]["properties"]
        self.assertEqual(branch["short"], "红")
        self.assertEqual(branch["mode"], "tram")

    def test_map_grid_cells_are_not_geographic_coordinates(self):
        self.rejected({
            "name": "Grid", "stations": [{"id": "a", "at": [2, 3], "lines": [0]}],
            "lines": [{"id": "R", "name": "Red", "color": "#123456"}],
            "tracks": [], "labels": [],
        }, "Map", "tracks")

    def test_invalid_station_coordinates(self):
        for field, value in (("lon", -180.01), ("lon", 181), ("lat", -91), ("lat", 90.01),
                             ("lon", True), ("lat", "0"), ("lon", None),
                             ("lat", float("nan")), ("lon", float("inf"))):
            with self.subTest(field=field, value=value):
                data = network()
                data["stations"][-1][field] = value
                self.rejected(data, "stations[3]." + field)

    def test_out_of_bounds_coordinates_in_omitted_water(self):
        data = network()
        data["water"][0]["points"][1][1] = -91
        self.rejected(data, "water[0].points[1][1]")
        data["water"] = [{"kind": "area", "name": "湖", "rings": [[[0, 0], [181, 1], [2, 0]]]}]
        self.rejected(data, "water[0].rings[0][1][0]")

    def test_bad_references_and_short_final_path_emit_nothing(self):
        data = network()
        data["lines"][1]["paths"][0][-1] = "missing"
        self.rejected(data, "lines[1].paths[0][3]", "missing")
        for path in ([], ["hub"], ["hub", "hub"], "ab"):
            with self.subTest(path=path):
                data["lines"][1]["paths"][0] = path
                self.rejected(data, "lines[1].paths[0]")
        data = network()
        data["links"][0][1] = "missing"
        self.rejected(data, "links[0][1]", "missing")

    def test_duplicate_ids_and_invalid_line_metadata(self):
        for table in ("stations", "lines"):
            data = network()
            data[table][1]["id"] = data[table][0]["id"]
            self.rejected(data, table + "[1].id", "duplicate")
        for field, value in (("color", "red"), ("id", "  "), ("name", None)):
            data = network()
            data["lines"][1][field] = value
            self.rejected(data, "lines[1]." + field)


if __name__ == "__main__":
    unittest.main()
