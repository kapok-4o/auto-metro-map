"""Offline tests for conversion of saved Overpass responses."""

import copy
import io
import json
import sys
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path
from unittest.mock import patch

with patch.object(sys, "dont_write_bytecode", True):
    import osm


def node(number, name, lon, lat=48.2, **tags):
    return {"type": "node", "id": number, "lon": lon, "lat": lat,
            "tags": {"name": name, **tags}}


def route(number, ref, stops, mode="subway", **tags):
    return {"type": "relation", "id": number,
            "tags": {"type": "route", "route": mode, "ref": ref, **tags},
            "members": [{"type": "node", "ref": stop, "role": "stop"} for stop in stops]}


def sample():
    main = route(101, "U1", [1, 2, 20, 3], colour="#Ab124F")
    main["members"].append({"type": "way", "role": "", "ref": 99})
    shuttle = route(301, "M", [3, 7], "monorail", colour="blue")
    shuttle["members"][0]["role"] = "stop_entry_only"
    shuttle["members"][1]["role"] = "stop_exit_only"
    return {"elements": [
        main, route(102, "U1", [3, 20, 1]), route(103, "U1", [1, 2, 4]),
        route(104, "U1", [1, 2]),
        route(201, "L", [2, 4, 6, 2], "light_rail", colour="#zzzzzz"),
        route(202, "L", [6, 4, 20, 6], "light_rail"), shuttle,
        node(1, "West", 16.3, **{"name:zh-Hans": "西地铁站", "name:en": "West"}),
        node(2, "Junction", 16.32, **{"name:de": "Kreuz"}),
        node(20, "Junction", 16.321), node(3, "East", 16.34),
        node(4, "North", 16.32, 48.22), node(6, "Park", 16.30, 48.22),
        node(7, "West", 16.36),
    ]}


class OverpassTest(unittest.TestCase):
    def test_only_preset_builds_inherit_city_names(self):
        data = sample()
        with patch.object(osm, "fetch", return_value=data["elements"]), \
                patch.object(osm, "correct"), patch.object(Path, "write_text") as write, \
                redirect_stdout(io.StringIO()):
            osm.build("vienna")
        preset = json.loads(write.call_args.args[0])
        self.assertEqual(preset["name"], "Vienna")
        self.assertEqual(preset.get("names"), osm.cities()["vienna"]["names"])
        self.assertNotIn("names", osm.from_overpass(data, "vienna"))

    def test_services_and_stations(self):
        data = sample()
        original = copy.deepcopy(data)
        network = osm.from_overpass(data, "试验线网")
        self.assertEqual(data, original)
        self.assertEqual(network, osm.from_overpass({"elements": data["elements"][::-1]}, "试验线网"))
        self.assertEqual(network["name"], "试验线网")
        self.assertEqual(network["attribution"], "© OpenStreetMap contributors, ODbL")
        stations = {s["id"]: s for s in network["stations"]}
        self.assertEqual(len(stations), 6)
        lines = {line["id"]: line for line in network["lines"]}
        self.assertEqual({k: v["mode"] for k, v in lines.items()},
                         {"U1": "metro", "L": "tram", "M": "monorail"})
        for line in lines.values():
            self.assertRegex(line["color"], r"^#[0-9a-fA-F]{6}$")
        self.assertEqual(lines["U1"]["color"], "#Ab124F")
        main, branch = lines["U1"]["paths"]
        west, junction, east = main
        self.assertEqual([stations[s]["name"] for s in main], ["West", "Junction", "East"])
        self.assertEqual(stations[west]["names"], {"zh-Hans": "西"})
        self.assertEqual(stations[junction]["names"], {"de": "Kreuz"})
        self.assertEqual(branch[:2], [west, junction])
        self.assertEqual(stations[branch[2]]["name"], "North")
        ring, = lines["L"]["paths"]
        self.assertEqual([stations[s]["name"] for s in ring], ["Junction", "North", "Park", "Junction"])
        shuttle, = lines["M"]["paths"]
        self.assertEqual(shuttle[0], east)
        self.assertNotEqual(shuttle[1], west)
        self.assertEqual(stations[shuttle[1]]["name"], "West")

    def test_shared_number_keeps_modes_separate(self):
        data = {"elements": [
            node(1, "A", 16.31), node(2, "B", 16.32), node(3, "C", 16.33),
            route(101, "1", [1, 2]), route(102, "1", [1, 3], "tram"),
            route(103, "1", [3, 1], "tram"),
        ]}
        lines = osm.from_overpass(data, "Test")["lines"]
        self.assertEqual(len({line["id"] for line in lines}), 2)
        self.assertEqual({line["mode"] for line in lines}, {"metro", "tram"})
        for line in lines:
            self.assertEqual(line["short"], "1")
            self.assertEqual(len(line["paths"]), 1)

    def test_translations_from_both_platforms(self):
        data = {"elements": [
            node(1, "A", 16.31, **{"name:de": "Anfang"}), node(2, "B", 16.32),
            node(3, "A", 16.311, **{"name:en": "Start"}),
            route(101, "1", [1, 2]), route(102, "1", [2, 3]),
        ]}
        stations = osm.from_overpass(data, "Test")["stations"]
        self.assertEqual(len(stations), 2)
        self.assertEqual(stations[0]["names"], {"de": "Anfang", "en": "Start"})

    def test_only_active_rail_routes_need_stop_nodes(self):
        data = {"elements": [
            node(1, "A", 16.31), node(2, "B", 16.32),
            route(100, "B", [66, 77], "bus"), route(101, "U", [66, 77], state="proposed"),
            route(102, "", [1, 2], "train", name="Regional"),
        ]}
        line, = osm.from_overpass(data, "Test")["lines"]
        self.assertEqual((line["id"], line["mode"]), ("Regional", "rail"))

    def test_missing_stop_does_not_bridge_the_gap(self):
        data = {"elements": [route(101, "U1", [1, 42, 2]),
                             node(1, "West", 16.3), node(2, "East", 16.4)]}
        with self.assertRaisesRegex(ValueError, r"relation 101.*node 42"):
            osm.from_overpass(data, "Test")

    def run_cli(self, data):
        output, errors = io.StringIO(), io.StringIO()
        with patch.object(Path, "read_text", autospec=True, return_value=json.dumps(data)) as read, \
                patch.object(Path, "write_text", side_effect=AssertionError("unexpected write")), \
                patch.object(osm, "cities", side_effect=AssertionError("unexpected preset lookup")), \
                patch.object(osm, "fetch", side_effect=AssertionError("unexpected fetch")), \
                patch.object(osm.urllib.request, "urlopen", side_effect=AssertionError("unexpected download")), \
                patch.object(osm, "correct", side_effect=AssertionError("unexpected corrections")), \
                redirect_stdout(output), redirect_stderr(errors):
            try:
                osm.main(["--overpass", "saved.json", "--name", "vienna"])
                status = 0
            except SystemExit as error:
                status = error.code
        read.assert_called_once_with(Path("saved.json"), encoding="utf-8")
        return status, output.getvalue(), errors.getvalue()

    def test_cli_reads_only_the_given_file(self):
        data = sample()
        status, output, errors = self.run_cli(data)
        self.assertEqual(status, 0, errors)
        self.assertEqual(json.loads(output), osm.from_overpass(data, "vienna"))

    def test_cli_rejects_incomplete_input(self):
        for data, message in [
            ({"remark": "Query timed out", **sample()}, r"remark.*Query timed out"),
            ({"elements": [route(102, "U1", [76, 77])]}, r"relation 102.*node 76"),
            ({"elements": [route(103, "U2", [1, 2]), node(1, "A", 181)]}, r"relation 103.*node 1.*lon"),
            ({}, "elements"), ({"elements": []}, "route"),
        ]:
            with self.subTest(message=message):
                status, output, errors = self.run_cli(data)
                self.assertNotEqual(status, 0)
                self.assertEqual(output, "")
                self.assertIn("saved.json", errors)
                self.assertRegex(errors, message)


if __name__ == "__main__":
    unittest.main()
