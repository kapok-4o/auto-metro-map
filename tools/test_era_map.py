import io
import json
import subprocess
import sys
import unittest
from contextlib import redirect_stderr, redirect_stdout
from copy import deepcopy
from datetime import date, timedelta
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).parent.parent))
from tools import era_map


def network(stations, **lines):
    return {
        "name": "Demo",
        "stations": [
            {"id": s, "name": s.upper(), "lon": i, "lat": 0}
            for i, s in enumerate(stations)
        ],
        "lines": [
            {"id": key, "name": key.upper(), "color": "#123456", "paths": paths}
            for key, paths in lines.items()
        ],
    }


def rule(line, pair, **bounds):
    return {"line": line, "stations": list(pair), **bounds}


class EraMapTests(unittest.TestCase):
    def test_opening_on_leap_day_joins_two_services(self):
        source = network("abcd", red=[list("abcd")])
        rules = [{"line": "red", "stations": ["c", "b"], "start": "2024-02-29"}]
        for day, paths in [
            ("2024-02-28", [list("ab"), list("cd")]),
            ("2024-02-29", [list("abcd")]),
            ("2024-03-01", [list("abcd")]),
        ]:
            with self.subTest(day=day):
                result, unmatched = era_map.snapshot(source, rules, day)
                self.assertEqual(unmatched, [])
                self.assertEqual(result, network("abcd", red=paths))

    def check_days(self, source, rules, start, days):
        # Ordered neighbours also catch reversed paths, including the closing edge.
        for offset, expected in enumerate(days):
            day = date.fromisoformat(start) + timedelta(days=offset)
            with self.subTest(day=day):
                result, unmatched = era_map.snapshot(source, rules, day.isoformat())
                self.assertEqual(unmatched, [])
                actual = {
                    (line["id"], a, b)
                    for line in result["lines"]
                    for path in line["paths"]
                    for a, b in zip(path, path[1:])
                }
                self.assertEqual(actual, expected)
                self.assertEqual({line["id"] for line in result["lines"]},
                                 {line for line, _, _ in expected})
                self.assertEqual({s["id"] for s in result["stations"]},
                                 {s for _, a, b in expected for s in (a, b)})

    def test_shared_track_closes_and_reopens_independently(self):
        source = network("abcde", red=[list("abcd")], blue=[list("cbe")])
        rules = [
            rule("red", "cb", start="2024-03-02"),
            rule("blue", "bc", start="2024-02-29", end="2024-03-02"),
            rule("red", "bc", start="2024-02-27", end="2024-02-29"),
            rule("blue", "cb", start="2024-03-01", end="2024-03-03"),
        ]
        base = {("red", "a", "b"), ("red", "c", "d"), ("blue", "b", "e")}
        red = base | {("red", "b", "c")}
        blue = base | {("blue", "c", "b")}
        self.check_days(source, rules, "2024-02-26", [
            base, red, red, blue, blue, red | blue, red,
        ])

    def test_loop_over_new_year_preserves_service_across_the_first_stop(self):
        source = network("abcde", ring=[list("abcdea")])
        rules = [
            rule("ring", "bc", end="2023-12-31"),
            rule("ring", "cb", start="2024-01-02"),
            rule("ring", "de", end="2024-01-01"),
            rule("ring", "de", start="2024-01-02"),
            rule("ring", "ae", end="2024-01-02"),
            rule("ring", "ea", start="2024-01-03"),
        ]
        ab, bc, cd, de, ea = [("ring", a, b) for a, b in ("ab", "bc", "cd", "de", "ea")]
        loop = {ab, bc, cd, de, ea}
        self.check_days(source, rules, "2023-12-30", [
            loop, loop - {bc}, loop - {bc, de}, loop - {ea}, loop,
        ])
        for day, expected in [
            ("2023-12-31", ["cdeab"]),
            ("2024-01-01", ["cd", "eab"]),
            ("2024-01-02", ["abcde"]),
            ("2024-01-03", ["abcdea"]),
        ]:
            with self.subTest(day=day):
                result, _ = era_map.snapshot(source, rules, day)
                self.assertEqual(result["lines"][0]["paths"], [list(p) for p in expected])

    def test_pruning_uses_all_lines_but_never_walks_or_singletons(self):
        source = network("gfedcba", spur=[list("af")], red=[list("aabbcde"), ["g"], []],
                         blue=[list("fc"), ["b", "b"]])
        source["links"] = [list(p) for p in ("ae", "ec", "cg", "ba", "bc")]
        source["water"] = [{"kind": "river", "name": "溪", "points": [[1, 2], [2, 3]]}]
        source["stations"][1]["names"] = {"local": "桥"}
        source["lines"][1].update(short="R", mode="tram", custom=1)
        source["attribution"] = "Demo data"
        rules = [rule("spur", "af", start="2025-01-01")]
        rules.extend(rule("red", pair, end="2022-01-01") for pair in ("ab", "bc", "cd"))
        before = deepcopy((source, rules))
        result, unmatched = era_map.snapshot(source, rules, "2024-01-01")
        self.assertEqual((source, rules), before)
        self.assertEqual(unmatched, [])
        self.assertEqual(result, dict(
            source, stations=source["stations"][1:5], links=[["e", "c"]],
            lines=[dict(source["lines"][1], paths=[list("de")]),
                   dict(source["lines"][2], paths=[list("fc")])],
        ))

    def test_all_occurrences_on_one_line_are_cut_without_joining_branches(self):
        source = network("abcd", r=[list("abbcbcd"), list("dcba"), list("ab")])
        result, unmatched = era_map.snapshot(source, [rule("r", "cb", end="2000-01-01")],
                                             "2000-01-01")
        self.assertEqual(unmatched, [])
        self.assertEqual(result, network("abcd", r=[list(p) for p in ("ab", "cd", "dc", "ba", "ab")]))

    def test_before_first_train_and_after_last_train(self):
        source = network("ab", red=[list("ab")])
        source["links"] = [["a", "b"]]
        rules = [rule("red", "ab", start="2020-12-31", end="2021-01-01")]
        self.check_days(source, rules, "2020-12-30", [set(), {("red", "a", "b")}, set()])
        result, _ = era_map.snapshot(source, rules, "2021-01-01")
        self.assertEqual(result, dict(source, stations=[], lines=[], links=[]))

    def test_unmatched_rules_compare_against_original_track_in_input_order(self):
        source = network("abcd", red=[list("ab"), list("cd")], blue=[list("bc")])
        source["links"] = [list("bc")]
        missing = [
            rule("red", "bc", start="2020-01-01"), rule("green", "ab", end="2010-01-01"),
            rule("blue", "bx", start="2030-01-01"), rule("red", "cb", end="2019-01-01"),
        ]
        rules = missing[:1] + [rule("blue", "cb", end="2020-01-01")] + missing[1:]
        result, unmatched = era_map.snapshot(source, rules, "2020-01-01")
        self.assertEqual(unmatched, missing)
        self.assertEqual(result, dict(source, lines=source["lines"][:1]))

    def test_invalid_dates_and_rules_are_rejected_even_if_unmatched(self):
        source = network("ab", red=[list("ab")])
        for bad in ("2023-02-29", "2024-1-01", "20240229", "2024-W01-1", "", None, 20240229):
            with self.subTest(bad=bad):
                with self.assertRaisesRegex(ValueError, "date"):
                    era_map.snapshot(source, [], bad)
                with self.assertRaisesRegex(ValueError, r"rules\[0\].end"):
                    era_map.snapshot(source, [rule("r", "ab", end=bad)], "2024-01-01")
        for bad in (
            None, {}, rule("r", "a"), rule("r", "aa"), rule("", "ab"), rule("r", ["a", 1]),
            rule("r", "ab", strt="2000-01-01"), rule("r", "ab", start="2000-01-32"),
            rule("r", "ab", start="2000-01-01", end="2000-01-01"),
        ):
            with self.subTest(rule=bad), self.assertRaisesRegex(ValueError, r"rules\[1\]"):
                era_map.snapshot(source, [rule("r", "ab"), bad], "2024-01-01")

    def test_invalid_network_references_cannot_disappear_during_pruning(self):
        source = network("ab", red=[list("ab")])
        for bad in (
            dict(source, links=[["a", "missing"]]),
            dict(source, lines=source["lines"] * 2),
            network("ab", red=[list("ab"), ["missing"]]),
        ):
            with self.subTest(network=bad), self.assertRaises(ValueError):
                era_map.snapshot(bad, [], "2024-01-01")


class CommandTests(unittest.TestCase):
    def run_cli(self, source, rules):
        return subprocess.run(
            [sys.executable, "-B", str(Path(__file__).with_name("era_map.py")), "-", "-", "2024-02-29"],
            input=json.dumps(source) + "\n" + rules + "\n", text=True, capture_output=True,
        )

    def test_network_on_stdout_and_only_unmatched_rules_on_stderr(self):
        source = network("abc", red=[list("abc")])
        source["name"] = "线网"
        missing = rule("red", "ac", end="2020-01-01")
        rules = [rule("red", "ab", end="2024-02-29"), missing]
        run = self.run_cli(source, json.dumps(rules))
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertEqual(json.loads(run.stdout), dict(
            source, stations=source["stations"][1:], lines=[dict(source["lines"][0], paths=[list("bc")])],
        ))
        self.assertEqual(run.stderr.strip(), "unmatched rule: " + json.dumps(missing))

    def test_inverted_interval_and_invalid_json_have_no_partial_output(self):
        source = network("ab", red=[list("ab")])
        inverted = rule("red", "ab", start="2024-03-01", end="2024-02-28")
        for rules, reason in [
            (json.dumps([rule("other", "ab"), inverted]), "rules[1]: start must be before end"),
            ('[{"line":"red","line":"blue","stations":["a","b"]}]', "duplicate"),
            ("[", "error:"),
        ]:
            with self.subTest(rules=rules):
                run = self.run_cli(source, rules)
                self.assertEqual(run.returncode, 2)
                self.assertEqual(run.stdout, "")
                self.assertIn(reason, run.stderr)
                self.assertNotIn("Traceback", run.stderr)
                self.assertNotIn("unmatched", run.stderr)

    def test_named_inputs_are_read_only(self):
        source = network("ab", red=[list("ab")])
        files = {"city.json": json.dumps(source), "rules.json": "[]"}
        reads = []

        def open_input(path, mode="r", **kwargs):
            self.assertEqual(mode, "r")
            reads.append(path.name)
            return io.StringIO(files[path.name])

        out, err = io.StringIO(), io.StringIO()
        with patch.object(Path, "open", open_input), redirect_stdout(out), redirect_stderr(err):
            status = era_map.main(["city.json", "rules.json", "2024-02-29"])
        self.assertEqual((status, err.getvalue()), (0, ""))
        self.assertEqual(json.loads(out.getvalue()), source)
        self.assertEqual(reads, list(files))


if __name__ == "__main__":
    unittest.main()
