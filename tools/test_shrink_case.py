"""Run from the repository root with python3 -B tools/test_shrink_case.py."""

import json
from pathlib import Path
import subprocess
import sys
import tempfile
from textwrap import dedent
import unittest


TOOL = Path(__file__).with_name("shrink_case.py").resolve()


def network():
    return {
        "name": "Fork",
        "stations": [
            {"id": key, "name": key, "lon": i, "lat": i % 2}
            for i, key in enumerate("abcdef")
        ],
        "lines": [
            {"id": "L", "name": "Local", "color": "#008888", "paths": [["e", "f"]]},
            {"id": "R", "name": "Red", "color": "#880000",
             "paths": [["b", "d"], ["a", "b", "c"]]},
        ],
        "links": [["e", "a"], ["b", "d"], ["a", "c"]],
    }


FAKE_DRAW = """#!/usr/bin/env python3
import json
from pathlib import Path
import sys
import time

def report(**counts):
    print(json.dumps(counts), flush=True)

source, svg = map(Path, sys.argv[1:])
assert source.resolve().parent == svg.resolve().parent == Path.cwd()
assert not svg.exists()
case = json.loads(source.read_bytes())
log = Path(__file__).resolve().with_name("calls")
with log.open("a", encoding="utf-8") as stream:
    print(json.dumps(case), file=stream)
svg.write_text("<svg/>")
"""


class ShrinkCaseTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory(dir=".")
        self.addCleanup(directory.cleanup)
        self.work = Path(directory.name)
        self.source = self.work / "original.json"
        self.source.write_text(json.dumps(network()), encoding="utf-8")
        self.output = self.work / "small.json"
        self.draw = self.work / "fake draw"
        self.log = self.work / "calls"

    def run_tool(self, behavior, *args):
        self.draw.write_text(FAKE_DRAW + dedent(behavior), encoding="utf-8")
        self.draw.chmod(0o700)
        return subprocess.run(
            [sys.executable, "-B", TOOL, self.source.name, self.output.name,
             "--draw", self.draw.name, *args],
            cwd=self.work, capture_output=True, text=True, timeout=10,
        )

    def calls(self):
        return [json.loads(line) for line in self.log.read_text(encoding="utf-8").splitlines()]

    def test_budget_counts_original_and_saves_the_last_verified_case(self):
        original = self.source.read_bytes()
        result = self.run_tool("report(bends=5)", "--bends-over", "4", "--max-calls", "2")
        self.assertEqual(result.returncode, 0, result.stderr)
        summary = json.loads(result.stdout)
        self.assertEqual(summary["stop_reason"], "budget")
        self.assertEqual(summary["calls"], 2)
        self.assertEqual(summary["before"], {"lines": 2, "paths": 3, "stations": 6, "links": 3, "bends": 5})
        self.assertEqual(summary["after"], {"lines": 1, "paths": 2, "stations": 4, "links": 2, "bends": 5})
        trials = self.calls()
        self.assertEqual(len(trials), 2)
        self.assertEqual(trials[0], network())
        self.assertEqual(trials[1]["lines"], network()["lines"][1:])
        self.assertEqual(trials[1]["links"], [["b", "d"], ["a", "c"]])
        self.assertEqual(json.loads(self.output.read_bytes()), trials[1])
        self.assertEqual(self.source.read_bytes(), original)

    def test_one_call_saves_the_original_unchanged(self):
        result = self.run_tool("report(bends=2)", "--bends-over", "1", "--max-calls", "1")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(result.stdout)["stop_reason"], "budget")
        self.assertEqual(self.calls(), [network()])
        self.assertEqual(self.output.read_bytes(), self.source.read_bytes())

    def test_repeated_runs_remove_line_branch_then_stop_in_order(self):
        case = network()
        case["water"] = [{"kind": "river", "name": "溪", "points": [[0, 0], [1, 1]]}]
        case["stations"][0]["names"] = {"en": "West"}
        case["lines"][1]["short"] = "1"
        self.source.write_text(json.dumps(case), encoding="utf-8")
        runs = []
        for name in ("first.json", "second.json"):
            self.output = self.work / name
            result = self.run_tool("report(bends=5)", "--bends-over", "0")
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(json.loads(result.stdout)["stop_reason"], "fixed_point")
            runs.append((result.stdout, self.output.read_bytes()))
        self.assertEqual(runs[0], runs[1])
        trials = self.calls()
        self.assertEqual(len(trials), 8)
        self.assertEqual(trials[:4], trials[4:])
        self.assertEqual([s["id"] for s in trials[2]["stations"]], ["a", "b", "c"])
        self.assertEqual(trials[2]["lines"][0]["paths"], [["a", "b", "c"]])
        kept = [s for s in case["stations"] if s["id"] in ("a", "c")]
        expected = dict(case, stations=kept, links=[["a", "c"]],
                        lines=[dict(case["lines"][1], paths=[["a", "c"]])])
        self.assertEqual(json.loads(runs[0][1]), expected)
        self.assertEqual(trials[3], expected)
        self.assertFalse(any(p.is_dir() for p in self.work.iterdir()))

    def test_both_kinds_of_missing_names_count_and_a_miss_is_rejected(self):
        result = self.run_tool("""
            ids = {s["id"] for s in case["stations"]}
            report(missing_important_names=int("d" in ids), missing_ordinary_names=int("b" in ids))
        """, "--missing-names")
        self.assertEqual(result.returncode, 0, result.stderr)
        summary = json.loads(result.stdout)
        self.assertEqual(summary["before"]["missing_important_names"], 1)
        self.assertEqual(summary["after"]["missing_important_names"], 0)
        self.assertEqual(summary["after"]["missing_ordinary_names"], 1)
        trials = self.calls()
        self.assertEqual(trials[-1]["lines"][0]["paths"], [["a", "c"]])
        self.assertEqual(trials[-2]["lines"][0]["paths"], [["a", "b", "c"]])
        self.assertEqual(json.loads(self.output.read_bytes()), trials[-2])

    def test_rejected_line_does_not_change_the_next_attempt(self):
        result = self.run_tool("""
            report(missing_important_names=int(case["lines"][0]["id"] == "L"), missing_ordinary_names=0)
        """, "--missing-names")
        self.assertEqual(result.returncode, 0, result.stderr)
        trials = self.calls()
        self.assertEqual([t["lines"][0]["id"] for t in trials], ["L", "R", "L"])
        self.assertEqual(trials[-1]["lines"], network()["lines"][:1])
        self.assertEqual(json.loads(self.output.read_bytes()), trials[-1])

    def test_no_trial_can_remove_the_last_real_segment(self):
        case = network()
        case["lines"][0]["paths"] = [["a", "b", "a"]]
        case["lines"][1]["paths"] = [[], ["e"], ["f", "f"]]
        self.source.write_text(json.dumps(case), encoding="utf-8")
        result = self.run_tool("report(bends=1)", "--bends-over", "0")
        self.assertEqual(result.returncode, 0, result.stderr)
        trials = self.calls()
        self.assertEqual(len(trials), 2)
        self.assertEqual(trials[-1]["lines"], case["lines"][:1])
        self.assertEqual(json.loads(self.output.read_bytes()), trials[-1])

    def test_original_must_match_strictly(self):
        result = self.run_tool("report(bends=4)", "--bends-over", "4")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("does not reproduce", result.stderr)
        self.assertEqual(self.calls(), [network()])
        self.assertFalse(self.output.exists())

    def test_original_failure_cannot_supply_a_report(self):
        result = self.run_tool("report(bends=5)\nsys.exit(3)", "--bends-over", "0")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("status 3", result.stderr)
        self.assertFalse(self.output.exists())

    def test_invalid_original_reports(self):
        bad_reports = [
            "not json", "[]", "{}", '{"bends":true}', '{"bends":-1}', '{"bends":2.5}',
            '{"bends":"9"}', '{"bends":3,"score":NaN}', '{"bends":0,"bends":3}',
        ]
        for i, report in enumerate(bad_reports):
            with self.subTest(report=report):
                self.output = self.work / f"bad-{i}.json"
                result = self.run_tool(f"print({report!r})", "--bends-over", "0")
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("invalid draw report", result.stderr)
                self.assertFalse(self.output.exists())
        self.output = self.work / "missing.json"
        result = self.run_tool("report(missing_important_names=1)", "--missing-names")
        self.assertIn("invalid draw report", result.stderr)
        self.assertFalse(self.output.exists())

    def test_failed_trial_stops_with_only_the_last_verified_case(self):
        for reason, failure in [
            ("draw_failed", "report(bends=9); sys.exit(7)"),
            ("invalid_report", "print('broken')"),
            ("timeout", "report(bends=9); time.sleep(30)"),
        ]:
            with self.subTest(reason=reason):
                self.output = self.work / (reason + ".json")
                result = self.run_tool(f"""
                    if len(case["stations"]) == 3:
                        {failure}
                    else:
                        report(bends=3)
                """, "--bends-over", "0", "--timeout", "2")
                self.assertNotEqual(result.returncode, 0)
                summary = json.loads(result.stdout)
                self.assertEqual(summary["stop_reason"], reason)
                self.assertEqual(summary["calls"], 3)
                self.assertEqual(json.loads(self.output.read_bytes()), self.calls()[-2])
                self.assertFalse(any(p.is_dir() for p in self.work.iterdir()))

    def test_never_overwrites_input_or_an_existing_output(self):
        original = self.source.read_bytes()
        self.output.symlink_to(self.source.name)
        for path in (self.output, self.source, self.work / "existing.json"):
            with self.subTest(name=path.name):
                self.output = path
                if not path.exists():
                    path.write_bytes(b"keep")
                before = path.read_bytes()
                result = self.run_tool("report(bends=5)", "--bends-over", "0")
                self.assertNotEqual(result.returncode, 0)
                self.assertEqual(path.read_bytes(), before)
        self.assertEqual(self.source.read_bytes(), original)
        self.assertFalse(self.log.exists())

    def test_invalid_limits_do_not_launch_draw(self):
        for args in (("--max-calls", "0"), ("--timeout", "nan"), ("--timeout", "-1"), ("--timeout", "inf")):
            with self.subTest(args=args):
                result = self.run_tool("report(bends=3)", "--missing-names", *args)
                self.assertNotEqual(result.returncode, 0)
        result = self.run_tool("report(bends=3)", "--bends-over", "-1")
        self.assertNotEqual(result.returncode, 0)
        self.assertFalse(self.log.exists())
        self.assertFalse(self.output.exists())

    def test_invalid_service_is_not_sent_to_draw(self):
        for path in (["a", "a"], ["a", "unknown"]):
            with self.subTest(path=path):
                case = network()
                case["lines"] = [dict(case["lines"][0], paths=[path])]
                self.source.write_text(json.dumps(case), encoding="utf-8")
                result = self.run_tool("report(bends=3)", "--bends-over", "0")
                self.assertNotEqual(result.returncode, 0)
                self.assertFalse(self.log.exists())
                self.assertFalse(self.output.exists())


if __name__ == "__main__":
    unittest.main()
