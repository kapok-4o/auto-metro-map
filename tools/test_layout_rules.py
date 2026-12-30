import io
import json
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path
from unittest.mock import patch

import layout_rules


def network():
    return {
        "name": "Test",
        "stations": [
            {"id": s, "name": s, "lon": i, "lat": 0}
            for i, s in enumerate("abcdef")
        ],
        "lines": [
            {"id": "R", "name": "Red", "color": "#ff0000", "paths": [["a", "b"]]},
            {"id": "B", "name": "Blue", "color": "#0000ff", "paths": [["b", "c"]]},
            {"id": "G", "name": "Green", "color": "#00ff00", "paths": [["d", "e", "f"]]},
        ],
    }


def pin(station, x, y):
    return {"station": station, "x": x, "y": y}


def axis(line, direction):
    return {"line": line, "axis": direction}


class LayoutRulesTests(unittest.TestCase):
    def assert_invalid(self, rules, *paths, net=None):
        with self.assertRaises(ValueError) as error:
            layout_rules.validate(network() if net is None else net, rules)
        for path in paths:
            self.assertIn(path, str(error.exception))

    def test_shared_unpinned_station_transmits_conflict(self):
        rules = {
            "version": 1,
            "pins": [pin("c", 9, 1), pin("a", 2, 3)],
            "axes": [axis("R", "horizontal"), axis("B", "horizontal")],
        }
        self.assert_invalid(rules, "pins[0].y", "pins[1].y")

    def test_line_connects_separate_branches_and_repeated_stops(self):
        net = network()
        net["lines"][2]["paths"] = [[], ["d", "e", "d"], ["f"]]
        rules = {
            "version": 1,
            "pins": [pin("e", 2, 3), pin("f", 4, 9)],
            "axes": [axis("G", "vertical")],
        }
        self.assert_invalid(rules, "pins[0].x", "pins[1].x", net=net)
        rules["pins"][1]["x"] = 2
        self.assertEqual(layout_rules.validate(net, rules), rules)

    def test_vertical_bridge_joins_two_existing_groups(self):
        net = network()
        net["lines"][1]["paths"] = [["b", "c", "d"]]
        rules = {
            "version": 1,
            "pins": [pin("f", 0, 1), pin("a", -1, 7)],
            "axes": [axis(line, "vertical") for line in ("R", "G", "B")],
        }
        self.assert_invalid(rules, "pins[0].x", "pins[1].x", net=net)

    def test_perpendicular_lines_and_unrelated_pins_stay_independent(self):
        net = network()
        net["links"] = [["a", "d"]]
        net["metadata"] = {"source": "test"}
        rules = {
            "version": 1,
            "pins": [
                pin("a", -2, 1), pin("b", 0.5, 1), pin("c", 0.5, 4),
                pin("d", 3, 5), pin("f", 7, 5),
            ],
            "axes": [axis("B", "vertical"), axis("G", "horizontal"), axis("R", "horizontal")],
        }
        self.assertEqual(layout_rules.validate(net, rules), rules)
        del rules["axes"]
        rules["pins"][1] = pin("b", 9, 9)
        self.assertEqual(layout_rules.validate(net, rules)["pins"], rules["pins"])

    def test_direct_conflicts_keep_first_original_paths(self):
        a = pin("a", 0, 0)
        red = axis("R", "horizontal")
        self.assert_invalid(
            {"version": 1, "pins": [a, a, pin("a", 0, 1)]},
            "pins[0].y", "pins[2].y",
        )
        self.assert_invalid(
            {"version": 1, "axes": [red, red, axis("R", "vertical")]},
            "axes[0].axis", "axes[2].axis",
        )

    def test_strict_shapes_and_references(self):
        self.assert_invalid({}, "version")
        for version in (True, 1.0, 2, "1", None):
            with self.subTest(version=version):
                self.assert_invalid({"version": version}, "version")
        cases = [
            ({"extra": 0}, "extra"),
            ({"pins": {}}, "pins"),
            ({"pins": [None]}, "pins[0]"),
            ({"pins": [{"station": "a", "x": 1}]}, "pins[0].y"),
            ({"pins": [dict(pin("a", 1, 2), extra=0)]}, "pins[0].extra"),
            ({"pins": [pin("missing", 1, 2)]}, "pins[0].station"),
            ({"pins": [pin([], 1, 2)]}, "pins[0].station"),
            ({"axes": None}, "axes"),
            ({"axes": [axis("missing", "vertical")]}, "axes[0].line"),
            ({"axes": [axis("R", "diagonal")]}, "axes[0].axis"),
            ({"axes": [dict(axis("R", "vertical"), extra=0)]}, "axes[0].extra"),
            ({"paper": []}, "paper"),
            ({"paper": {"min_aspect": 1}}, "paper.max_aspect"),
            ({"paper": {"min_aspect": 1, "max_aspect": 2, "extra": 0}}, "paper.extra"),
        ]
        for fields, path in cases:
            with self.subTest(fields=fields):
                self.assert_invalid({"version": 1, **fields}, path)

    def test_nonfinite_and_nonnumeric_values(self):
        for bad in (True, "2", None, float("nan"), float("inf"), -float("inf"), 10**400):
            with self.subTest(value=bad):
                self.assert_invalid({"version": 1, "pins": [pin("a", bad, 0)]}, "pins[0].x")
                self.assert_invalid(
                    {"version": 1, "paper": {"min_aspect": 1, "max_aspect": bad}},
                    "paper.max_aspect",
                )

    def test_paper_bounds_are_positive_and_inclusive(self):
        for low, high in ((0, 1), (-1, 1), (1, 0), (2, 1)):
            with self.subTest(low=low, high=high):
                self.assert_invalid(
                    {"version": 1, "paper": {"min_aspect": low, "max_aspect": high}},
                    "paper",
                )
        paper = {"min_aspect": 1.25, "max_aspect": 1.25}
        result = layout_rules.validate(network(), {"version": 1, "paper": paper})
        self.assertEqual(result, {"version": 1, "paper": paper, "pins": [], "axes": []})

    def test_ambiguous_or_stale_network_ids(self):
        net = network()
        net["stations"][1]["id"] = "a"
        self.assert_invalid({"version": 1}, "stations[1].id", net=net)
        net = network()
        net["lines"][1]["id"] = "R"
        self.assert_invalid({"version": 1}, "lines[1].id", net=net)
        net = network()
        net["lines"][1]["paths"][0].append("missing")
        self.assert_invalid({"version": 1}, "lines[1].paths[0][2]", net=net)


class CommandTests(unittest.TestCase):
    def run_command(self, rules):
        files = {Path("network.json"): json.dumps(network()), Path("rules.json"): rules}
        out, err = io.StringIO(), io.StringIO()
        with patch.object(Path, "read_text", autospec=True, side_effect=lambda p, **kw: files[p]):
            with redirect_stdout(out), redirect_stderr(err):
                code = layout_rules.main(["network.json", "rules.json"])
        return code, out.getvalue(), err.getvalue()

    def test_prints_sorted_unique_rules(self):
        a, c = pin("a", 1, 2), pin("c", 3, 4)
        red, blue = axis("R", "vertical"), axis("B", "horizontal")
        paper = {"min_aspect": 0.75, "max_aspect": 1.5}
        rules = {"version": 1, "pins": [c, a, c], "axes": [red, blue, red], "paper": paper}
        code, out, err = self.run_command(json.dumps(rules))
        self.assertEqual((code, err), (0, ""))
        self.assertEqual(json.loads(out), {
            "version": 1, "pins": [a, c], "axes": [blue, red], "paper": paper,
        })
        self.assertEqual(self.run_command(out), (0, out, ""))

    def test_invalid_input_writes_only_to_stderr(self):
        for data, path in (
            ("{", "rules.json"),
            ('{"version":2,"version":1}', "version"),
            ('{"version":1,"pins":[{"station":"a","x":0,"y":NaN}]}', "pins[0].y"),
            ('{"version":1,"paper":{"min_aspect":1,"max_aspect":1e400}}', "paper.max_aspect"),
            (json.dumps({"version": 1, "pins": [pin("c", 0, 0), pin("c", 1, 0)]}), "pins[1].x"),
        ):
            with self.subTest(data=data):
                code, out, err = self.run_command(data)
                self.assertNotEqual(code, 0)
                self.assertEqual(out, "")
                self.assertIn(path, err)


if __name__ == "__main__":
    unittest.main()
