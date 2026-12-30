"""Run python3 -B tools/test_topojson_in.py from the root with Node 22 on PATH."""

import json
import subprocess
import sys
import unittest


def point(sid, xy):
    return {"type": "Point", "properties": {"id": sid, "name": "站 " + sid},
            "coordinates": xy}


def line(lid, arcs):
    return {"type": "LineString", "properties": {"line_id": lid, "name": "Line " + lid,
                                                 "color": "#Ab1234"}, "arcs": arcs}


def topology(stations, lines, arcs):
    return {"type": "Topology", "objects": {
        "stations": {"type": "GeometryCollection", "geometries": stations},
        "lines": {"type": "GeometryCollection", "geometries": lines},
    }, "arcs": arcs}


def simple():
    return topology([point("A", [0, 0]), point("B", [2, 0])],
                    [line("R", [0])], [[[0, 0], [2, 0]]])


def run_import(data):
    return subprocess.run(
        [sys.executable, "-B", "tools/topojson_in.py", "-", "--name", "试验线网"],
        input=json.dumps(data), capture_output=True, encoding="utf-8")


class TopoJsonTest(unittest.TestCase):
    def imported(self, data):
        result = run_import(data)
        self.assertEqual(result.returncode, 0, result.stderr)
        network = json.loads(result.stdout)
        check = subprocess.run(
            ["node", "--experimental-strip-types", "--input-type=module", "-e", """
                import { readFileSync } from 'node:fs'
                import { parseNetwork } from './web/src/network.ts'
                console.log(JSON.stringify(parseNetwork(readFileSync(0, 'utf8'))))
            """], input=result.stdout, capture_output=True, encoding="utf-8")
        self.assertEqual(check.returncode, 0, check.stderr)
        self.assertEqual(json.loads(check.stdout), {"links": [], **network})
        return network

    def rejected(self, data, *messages):
        result = run_import(data)
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(result.stdout, "")
        self.assertNotIn("Traceback", result.stderr)
        for message in messages:
            self.assertIn(message, result.stderr)

    def test_shared_arcs_reverse_after_decoding_and_reset_deltas_per_arc(self):
        lines = [line("R", [-2, -1]), line("F", [0, 1])]
        data = topology(
            [point("A", [1, 2]), point("C", [7, 4]), point("B", [5, 2]), point("D", [7, 8])],
            lines, [[[1, 2], [1, -1], [3, 1], [2, 2]], [[7, 4], [0, 4]]])
        data["transform"] = {"scale": [0.25, 0.5], "translate": [10, -4]}
        network = self.imported(data)
        absolute = topology(
            [point("A", [10.25, -3]), point("C", [11.75, -2]),
             point("B", [11.25, -3]), point("D", [11.75, 0])], lines,
            [[[10.25, -3], [10.5, -3.5], [11.25, -3], [11.75, -2]],
             [[11.75, -2], [11.75, 0]]])
        self.assertEqual(network, self.imported(absolute))
        self.assertEqual(network["name"], "试验线网")
        self.assertEqual(network["stations"][0],
                         {"id": "A", "name": "站 A", "lon": 10.25, "lat": -3})
        self.assertEqual(network["lines"], [
            {"id": "R", "name": "Line R", "color": "#Ab1234", "paths": [["D", "C", "B", "A"]]},
            {"id": "F", "name": "Line F", "color": "#Ab1234", "paths": [["A", "B", "C", "D"]]},
        ])

    def test_loop_closes_once_whether_the_first_vertex_is_a_station_or_a_bend(self):
        stations = [point("A", [0, 1]), point("B", [1, 1]), point("C", [2, 0])]
        data = topology(stations, [line("L", [0, -2])],
                        [[[0, 0], [0, 1], [1, 1]], [[0, 0], [2, 0], [1, 1]]])
        self.assertEqual(self.imported(data)["lines"][0]["paths"], [["A", "B", "C", "A"]])
        stations.append(point("S", [0, 0]))
        self.assertEqual(self.imported(data)["lines"][0]["paths"], [["S", "A", "B", "C", "S"]])

    def test_station_on_segment_or_near_vertex_only_served_by_exact_match(self):
        data = topology([point("A", [0, 0]), point("B", [2, 0]),
                         point("C", [1, 0]), point("D", [3, 1e-10])],
                        [line("R", [0]), line("S", [1])],
                        [[[0, 0], [2, 0], [3, 0]], [[1, 0], [3, 1e-10]]])
        network = self.imported(data)
        self.assertEqual([route["paths"] for route in network["lines"]], [[["A", "B"]], [["C", "D"]]])
        self.assertEqual(len(network["stations"]), 4)

    def test_coincident_points_report_both_objects(self):
        data = simple()
        data["objects"]["stations"]["geometries"].append(point("C", [0.0, 0]))
        self.rejected(data, "stations.geometries[0]", "stations.geometries[2]", "'A'", "'C'", "ambiguous")

    def test_disconnected_reversed_arc_even_when_the_gap_has_no_station(self):
        data = simple()
        data["arcs"].extend([[[0, 0], [1, 1]], [[1, 1], [2, 0], [1, 1.00001]]])
        data["objects"]["lines"]["geometries"].append(line("S", [1, -3]))
        self.rejected(data, "lines.geometries[1].arcs[1]", "'S'", "disconnected")

    def test_invalid_indices_do_not_emit_the_valid_line(self):
        for ref in (1, -2, 0.0, False, "0", None, [0]):
            with self.subTest(ref=ref):
                data = simple()
                data["objects"]["lines"]["geometries"].append(line("S", [ref]))
                self.rejected(data, "lines.geometries[1].arcs[0]", "'S'", "invalid arc index")

    def test_every_path_needs_two_distinct_stations(self):
        for arc in ([[0, 0], [1, 0]], [[0, 0], [1, 0], [0, 0]], [[1, 0], [1, 1]]):
            with self.subTest(arc=arc):
                data = simple()
                data["arcs"].append(arc)
                data["objects"]["lines"]["geometries"].append(line("S", [1]))
                self.rejected(data, "lines.geometries[1]", "'S'", "two distinct stations")

    def test_geometry_ids_and_duplicate_line_ids(self):
        data = simple()
        for key, field in (("stations", "id"), ("lines", "line_id")):
            geom = data["objects"][key]["geometries"][0]
            geom["id"] = geom["properties"].pop(field)
        route, = self.imported(data)["lines"]
        self.assertEqual(route["id"], "R")
        self.assertEqual(route["paths"], [["A", "B"]])
        data["objects"]["lines"]["geometries"].append(line("R", [-1]))
        self.rejected(data, "lines.geometries[0]", "lines.geometries[1]", "duplicate", "'R'")

    def test_invalid_coordinates_arcs_and_transform(self):
        for arc in ([], [[0, 0]], [[0, 0], [1]], [[0, 0], [True, 1]], [[0, 0], [0, 91]]):
            with self.subTest(arc=arc):
                data = simple()
                data["arcs"][0] = arc
                self.rejected(data, "lines.geometries[0]", "arcs[0]")
        data = simple()
        data["transform"] = {"scale": [1], "translate": [179, 0]}
        self.rejected(data, "transform.scale")
        data["transform"]["scale"] = [1, 1]
        self.rejected(data, "stations.geometries[1].coordinates")

    def test_collections_types_and_network_fields(self):
        data = simple()
        data["objects"]["stations"]["type"] = "MultiPoint"
        self.rejected(data, "objects.stations", "GeometryCollection")
        data = simple()
        data["objects"]["lines"]["geometries"][0]["type"] = "MultiLineString"
        self.rejected(data, "lines.geometries[0]", "LineString")
        for key, value in (("color", "#abc"), ("name", "\ud800"), ("line_id", " \ufeff")):
            with self.subTest(key=key):
                data = simple()
                data["objects"]["lines"]["geometries"][0]["properties"][key] = value
                self.rejected(data, "lines.geometries[0].properties." + key)
        data = simple()
        data["objects"]["stations"]["geometries"].append(point("A", [1, 0]))
        self.rejected(data, "stations.geometries[2]", "duplicate")

    def test_help_example_imports(self):
        help_text = subprocess.check_output(
            [sys.executable, "-B", "tools/topojson_in.py", "--help"], encoding="utf-8")
        sample, _ = json.JSONDecoder().raw_decode(help_text[help_text.index("{"):])
        self.assertEqual(self.imported(sample)["lines"][0]["paths"], [["A", "B"]])


if __name__ == "__main__":
    unittest.main()
