"""Offline regression tests for city corrections."""

import json
import sys
import unittest
from pathlib import Path
from unittest.mock import patch

with patch.object(sys, "dont_write_bytecode", True):
    import osm


def network():
    return {
        "name": "Test", "attribution": "Map",
        "stations": [
            {"id": "s1", "name": "A", "lon": 1, "lat": 0},
            {"id": "s2", "name": "B", "lon": 2, "lat": 0},
            {"id": "s3", "name": "C", "lon": 3, "lat": 0},
            {"id": "s4", "name": "D", "lon": 4, "lat": 0},
        ],
        "lines": [{"id": "R", "paths": [["s1", "s2", "s3", "s4"]]}],
    }


def correct(net, **fixes):
    with patch.object(Path, "exists", return_value=True), \
            patch.object(Path, "read_text", return_value=json.dumps(fixes)):
        osm.correct(net, Path("city.json"))


class FixesTest(unittest.TestCase):
    def check_error(self, net, location, detail, **fixes):
        before = json.dumps(net)
        with self.assertRaises(SystemExit) as error:
            correct(net, **fixes)
        message = str(error.exception)
        self.assertIn("city.json", message)
        self.assertIn(location, message)
        self.assertIn(detail, message)
        self.assertEqual(json.dumps(net), before)

    def test_links_follow_successive_merges_and_skip_loops(self):
        net = network()
        correct(net, stations=[{"match": "A", "merge_into": "B"},
                               {"match": "B", "merge_into": "C"}],
                links=[["A", "D"], ["A", "B"], ["C", "A"], ["D", "B"]])
        self.assertEqual(net["links"], [["s3", "s4"], ["s4", "s3"]])
        self.assertEqual(net["lines"][0]["paths"], [["s3", "s4"]])
        self.assertEqual([s["id"] for s in net["stations"]], ["s3", "s4"])

    def test_near_disambiguates_both_ends_of_a_merge(self):
        net = network()
        net["stations"][2]["name"] = "A"
        west, east = ["A", [1, 0]], ["A", [3, 0]]
        correct(net, stations=[{"match": "A", "near": west[1],
                                "merge_into": "A", "into_near": east[1]}],
                lines=[{"match": "R", "paths": [[west, east, "B", "D", east]]}],
                links=[[west, east], ["B", west]])
        self.assertEqual(net["lines"][0]["paths"], [["s3", "s2", "s4", "s3"]])
        self.assertEqual(net["links"], [["s2", "s3"]])

    def test_merge_target_cannot_be_dropped_or_form_a_cycle(self):
        for first in ({"match": "A", "drop": True}, {"match": "A", "merge_into": "B"}):
            with self.subTest(first=first):
                self.check_error(network(), "stations[1].merge_into", "station" if first.get("drop") else "cyclic",
                                 stations=[first, {"match": "B", "merge_into": "A"}])

    def test_ambiguous_references_report_the_exact_fix(self):
        cases = [
            ("stations[0].match", {"stations": [{"match": "A", "name": "West"}]}),
            ("stations[0].merge_into", {"stations": [{"match": "B", "merge_into": "A"}]}),
            ("lines[0].paths[1][1]", {"lines": [{"match": "R", "paths": [["B", "D"], ["B", "A"]]}]}),
            ("links[1][0]", {"links": [["B", "D"], ["A", "B"]]}),
            ("links[0][1]", {"links": [["B", ["A", [2, 0]]]]}),
        ]
        for location, fixes in cases:
            with self.subTest(location=location):
                net = network()
                net["stations"][2]["name"] = "A"
                self.check_error(net, location, "A", **fixes)

    def test_drop_removes_original_stop_but_cannot_be_undone_by_a_path_or_link(self):
        net = network()
        stations = [{"match": "B", "drop": True}]
        correct(net, stations=stations)
        self.assertEqual(net["lines"][0]["paths"], [["s1", "s3", "s4"]])
        self.check_error(network(), "lines[0].paths[0][1]", "B", stations=stations,
                         lines=[{"match": "R", "paths": [["A", "B", "D"]]}])
        self.check_error(network(), "links[0][1]", "B", stations=stations, links=[["D", "B"]])

    def test_links_require_service_after_all_line_fixes(self):
        self.check_error(network(), "links[1][1]", "C",
                         lines=[{"match": "R", "paths": [["B", "A"]]}],
                         links=[["A", "B"], ["A", "C"]])
        self.check_error(network(), "links[0][0]", "A",
                         stations=[{"match": "A", "merge_into": "B"}, {"match": "B", "drop": True}],
                         links=[["A", "C"]])
        self.check_error(network(), "links[0][0]", "A",
                         lines=[{"match": "R", "drop": True}], links=[["A", "B"]])

    def test_links_require_exactly_two_stations(self):
        for pair in (["A"], ["A", "B", "C"]):
            with self.subTest(pair=pair):
                self.check_error(network(), "links[0]", "two", links=[pair])

    def test_added_station_cannot_reuse_an_existing_id(self):
        net = network()
        net["stations"][0]["id"] = net["lines"][0]["paths"][0][0] = "a5"
        self.check_error(net, "stations[0]", "a5",
                         stations=[{"add": True, "name": "E", "lon": 5, "lat": 0}])

    def test_duplicate_input_ids(self):
        for section in ("stations", "lines"):
            with self.subTest(section=section):
                net = network()
                net[section].append(net[section][0].copy())
                self.check_error(net, section, "duplicate")

    def test_lines_require_a_match_or_new_paths_and_a_unique_id(self):
        for fix in ({"match": "X"}, {"match": "X", "paths": []}, {"match": "X", "paths": [[]]},
                    {"match": "X", "drop": True}, {"match": "X", "drop": True, "paths": [["A", "B"]]}):
            with self.subTest(fix=fix):
                self.check_error(network(), "lines[0]", "X", lines=[fix])
        for match in ("R", "Y"):
            with self.subTest(match=match):
                self.check_error(network(), "lines[1]", "X",
                                 lines=[{"match": "X", "paths": [["D", "C"]]},
                                        {"match": match, "id": "X", "paths": [["A", "B"]]}])

    def test_valid_fixes_preserve_serialized_order_and_ids(self):
        net = network()
        correct(net, attribution="Local",
                stations=[{"match": "A", "name": "B"}, {"match": "B", "name": "E"},
                          {"add": True, "id": "external", "name": "西", "lon": 5, "lat": 0}],
                lines=[{"match": "R", "id": "Z", "paths": [["D", "B"]]},
                       {"match": "L", "paths": [["E", "西", "D"]]}],
                links=[["D", "E"], ["西", "B"]])
        expected = (
            '{"name":"Test","attribution":"Map. Local","stations":['
            '{"id":"s1","name":"B","lon":1,"lat":0},{"id":"s2","name":"E","lon":2,"lat":0},'
            '{"id":"s4","name":"D","lon":4,"lat":0},{"id":"a5","name":"西","lon":5,"lat":0}],'
            '"lines":[{"id":"Z","paths":[["s4","s1"]]},'
            '{"id":"L","name":"L","short":"L","color":"#808080","paths":[["s2","a5","s4"]]}],'
            '"links":[["s4","s2"],["a5","s1"]]}'
        )
        self.assertEqual(json.dumps(net, ensure_ascii=False, separators=(",", ":")).encode(), expected.encode())


if __name__ == "__main__":
    unittest.main()
