import copy
import io
import json
import subprocess
import sys
import unittest
from contextlib import redirect_stdout
from pathlib import Path
from unittest.mock import mock_open, patch

sys.path.insert(0, str(Path(__file__).parent.parent))
from tools import check_map


def small_map():
    return {
        "name": "Junction",
        "attribution": "",
        "lines": [
            {"id": "R", "name": "Red", "short": "R", "color": "#cc0000", "mode": "metro"},
            {"id": "B", "name": "Blue", "short": "B", "color": "#0000cc", "mode": "rail"},
        ],
        "stations": [
            {"id": "a", "at": [0, 0], "lines": [0, 1]},
            {"id": "b", "at": [2, 0], "lines": [1]},
        ],
        "tracks": [
            {"points": [[0, 0], [1, 0]], "lines": [0, 1]},
            {"points": [[1, 0], [2, 0]], "lines": [1]},
        ],
        "labels": [
            {"station": "a", "text": ["A"], "at": [0, 1], "angle": 0, "anchor": "start"},
        ],
    }


def arrow():
    return {"station": "b", "line": 1, "toward": "cut", "text": "East",
            "shaft": [[2, 0], [3, 0]], "at": [3.5, 0]}


def findings(report):
    return [(item["path"], item["code"]) for item in report["errors"]]


class CheckMapTests(unittest.TestCase):
    def test_old_map_with_a_crossing_and_no_optional_fields(self):
        drawing = small_map()
        original = copy.deepcopy(drawing)
        self.assertEqual(check_map.check_map(drawing)["errors"], [])
        self.assertEqual(drawing, original)

    def test_file_input_is_read_only_and_toward_can_be_outside_the_map(self):
        drawing = small_map()
        drawing.update(links=[[0, 1]], protected_walks=[[1, 0]], continuations=[arrow()])
        output = io.StringIO()
        reader = mock_open(read_data=json.dumps(drawing))
        with patch.object(Path, "open", reader), redirect_stdout(output):
            self.assertEqual(check_map.main(["--json", "drawing.json"]), 0)
        reader.assert_called_once()
        reader.return_value.write.assert_not_called()
        self.assertEqual(json.loads(output.getvalue())["errors"], [])

    def test_removing_a_line_reports_every_dangling_index(self):
        drawing = small_map()
        drawing["continuations"] = [arrow()]
        drawing["lines"].pop()
        result = subprocess.run(
            [sys.executable, "-B", Path(__file__).with_name("check_map.py"), "--json", "-"],
            input=json.dumps(drawing), text=True, capture_output=True,
        )
        self.assertEqual(result.returncode, 1)
        self.assertEqual(result.stderr, "")
        self.assertEqual(findings(json.loads(result.stdout)), [
            ("stations[0].lines[1]", "invalid_line_index"),
            ("stations[1].lines[0]", "invalid_line_index"),
            ("tracks[0].lines[1]", "invalid_line_index"),
            ("tracks[1].lines[0]", "invalid_line_index"),
            ("continuations[0].line", "invalid_line_index"),
        ])

    def test_duplicates_do_not_renumber_arrays_or_merge_id_spaces(self):
        drawing = small_map()
        drawing["stations"][0]["id"] = "R"  # A line also has this ID.
        drawing["stations"][1]["id"] = "R"
        drawing["lines"][1]["id"] = "R"
        drawing["links"] = [[0, 1]]
        drawing["continuations"] = [arrow()]
        self.assertEqual(findings(check_map.check_map(drawing)), [
            ("lines[1].id", "duplicate_line_id"),
            ("stations[1].id", "duplicate_station_id"),
            ("labels[0].station", "unknown_station"),
            ("continuations[0].station", "unknown_station"),
        ])

    def test_indices_must_be_integers_in_range(self):
        drawing = small_map()
        drawing["stations"][1]["lines"] = [-1, False, 1.0]
        drawing["tracks"][0]["lines"] = [True, "0", -1]
        drawing["links"] = [[-1, True], [0, 2]]
        drawing["protected_walks"] = [[False, 2]]
        drawing["continuations"] = [dict(arrow(), line=False)]
        self.assertEqual(findings(check_map.check_map(drawing)), [
            ("stations[1].lines[0]", "invalid_line_index"),
            ("stations[1].lines[1]", "invalid_line_index"),
            ("stations[1].lines[2]", "invalid_line_index"),
            ("tracks[0].lines[0]", "invalid_line_index"),
            ("tracks[0].lines[1]", "invalid_line_index"),
            ("tracks[0].lines[2]", "invalid_line_index"),
            ("links[0][0]", "invalid_station_index"),
            ("links[0][1]", "invalid_station_index"),
            ("links[1][1]", "invalid_station_index"),
            ("protected_walks[0][0]", "invalid_station_index"),
            ("protected_walks[0][1]", "invalid_station_index"),
            ("continuations[0].line", "invalid_line_index"),
        ])

    def test_bad_coordinates_are_located_to_the_component(self):
        drawing = small_map()
        drawing["stations"][0]["at"] = [False, float("nan")]
        drawing["tracks"][1]["points"] = [[1], [float("inf"), 0]]
        drawing["labels"][0]["at"] = [0, "1"]
        drawing["continuations"] = [dict(arrow(), shaft=[[2, 0], [3, None]], at=[10**400, 1])]
        drawing["water"] = [
            {"kind": "river", "points": [[0, 1], [2, float("-inf")]]},
            {"kind": "area", "rings": [[[True, 2]]]},
        ]
        self.assertEqual(findings(check_map.check_map(drawing)), [
            ("stations[0].at[0]", "invalid_coordinate"),
            ("stations[0].at[1]", "invalid_coordinate"),
            ("tracks[1].points[0]", "invalid_point"),
            ("tracks[1].points[1][0]", "invalid_coordinate"),
            ("labels[0].at[1]", "invalid_coordinate"),
            ("continuations[0].shaft[1][1]", "invalid_coordinate"),
            ("continuations[0].at[0]", "invalid_coordinate"),
            ("water[0].points[1][1]", "invalid_coordinate"),
            ("water[1].rings[0][0][0]", "invalid_coordinate"),
        ])

    def test_overflowing_json_number_and_reordered_keys_give_stable_output(self):
        drawing = small_map()
        drawing["stations"][0]["at"][1] = "overflow"
        drawing["links"] = [[0, 3]]
        reports = []
        for sort_keys in (False, True):
            raw = json.dumps(drawing, sort_keys=sort_keys).replace('"overflow"', "1e999")
            output = io.StringIO()
            with patch("sys.stdin", io.StringIO(raw)), redirect_stdout(output):
                self.assertEqual(check_map.main(["--json", "-"]), 1)
            reports.append(output.getvalue())
        self.assertEqual(reports[0], reports[1])
        self.assertEqual(findings(json.loads(reports[0])), [
            ("stations[0].at[1]", "invalid_coordinate"),
            ("links[0][1]", "invalid_station_index"),
        ])

    def test_track_needs_a_line_and_two_distinct_points(self):
        drawing = small_map()
        drawing["tracks"] = [
            {"lines": [], "points": []},
            {"lines": [1], "points": [[0, 0]]},
            {"lines": [0], "points": [[1, 2], [1.0, 2], [1, 2]]},
            {"lines": [0], "points": [[1, 2], [1, 2], [3, 4], [1, 2]]},
        ]
        self.assertEqual(findings(check_map.check_map(drawing)), [
            ("tracks[0].lines", "empty_track"),
            ("tracks[0].points", "short_track"),
            ("tracks[1].points", "short_track"),
            ("tracks[2].points", "degenerate_track"),
        ])
        drawing["tracks"] = []
        self.assertEqual(findings(check_map.check_map(drawing)), [("tracks", "empty_tracks")])

    def test_malformed_records_do_not_hide_later_errors(self):
        drawing = small_map()
        drawing["stations"][0] = None
        drawing["stations"][1]["lines"] = "B"
        drawing["labels"][0]["station"] = []
        drawing["links"] = [[1], 0]
        drawing["protected_walks"] = None
        drawing["continuations"] = [dict(arrow(), shaft=[[0, 1]])]
        self.assertEqual(findings(check_map.check_map(drawing)), [
            ("stations[0]", "invalid_record"),
            ("stations[1].lines", "invalid_array"),
            ("labels[0].station", "unknown_station"),
            ("links[0]", "invalid_walk"),
            ("links[1]", "invalid_walk"),
            ("protected_walks", "invalid_array"),
            ("continuations[0].shaft", "invalid_shaft"),
        ])

    def test_network_and_unreadable_json_fail_cleanly(self):
        network = {
            "name": "Input",
            "stations": [{"id": "a", "name": "A", "lon": 0, "lat": 0},
                         {"id": "b", "name": "B", "lon": 1, "lat": 0}],
            "lines": [{"id": "R", "name": "Red", "color": "#cc0000", "paths": [["a", "b"]]}],
        }
        for raw, code in [(json.dumps(network), "invalid_map"), ("[]", "invalid_map"),
                          ("{", "invalid_json")]:
            with self.subTest(raw=raw):
                output = io.StringIO()
                with patch("sys.stdin", io.StringIO(raw)), redirect_stdout(output):
                    self.assertEqual(check_map.main(["-", "--json"]), 1)
                self.assertEqual(findings(json.loads(output.getvalue())), [("$", code)])

    def test_text_includes_the_same_paths_and_codes(self):
        drawing = small_map()
        drawing["links"] = [[0, -1]]
        output = io.StringIO()
        with patch("sys.stdin", io.StringIO(json.dumps(drawing))), redirect_stdout(output):
            self.assertEqual(check_map.main(["-"]), 1)
        self.assertIn("links[0][1] [invalid_station_index]", output.getvalue())


if __name__ == "__main__":
    unittest.main()
