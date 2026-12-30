"""From the repository root run python3 -B tools/test_paper_pick.py."""

import json
from pathlib import Path
import subprocess
import sys
import tempfile
from textwrap import dedent
import unittest


TOOL = Path(__file__).with_name("paper_pick.py").resolve()
NETWORK = {
    "name": "Bridge",
    "stations": [
        {"id": key, "name": key, "lon": 10 + i * 0.02, "lat": 50 + (i % 2) * 0.01}
        for i, key in enumerate("ABCD")
    ],
    "lines": [{"id": "1", "name": "Main", "color": "#005599", "paths": [list("ABCD")]}],
}

FAKE_DRAW = '''#!/usr/bin/env python3
import argparse
import json
from pathlib import Path
import time

cli = argparse.ArgumentParser()
cli.add_argument("network", type=Path)
cli.add_argument("svg", type=Path)
cli.add_argument("--aspect", type=float, required=True)
cli.add_argument("--text-size", type=float, required=True)
args = cli.parse_args()
assert json.loads(args.network.read_bytes())["name"] == "Bridge"
assert not args.svg.exists()
log = Path(__file__).with_name("calls")
trial = len(log.read_bytes().splitlines()) + 1 if log.exists() else 1
with log.open("a") as stream:
    print(json.dumps([args.aspect, args.text_size]), file=stream)
report = dict(target_aspect_ratio=args.aspect, text_size=args.text_size,
              aspect=dict(target=args.aspect, actual=args.aspect, relative_error=0),
              stations=4, labelled=4, missing_important_names=0, missing_ordinary_names=0,
              hard_violations=0, score=90)
art = f'<svg xmlns="http://www.w3.org/2000/svg"><text>{trial}</text></svg>\\n'
raw = None
delay = status = 0
'''


class PaperPickTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory(dir=".")
        self.addCleanup(directory.cleanup)
        self.work = Path(directory.name)
        self.network = self.work / "my network.json"
        self.original = json.dumps(NETWORK).encode()
        self.network.write_bytes(self.original)
        self.draw = self.work / "fake draw"
        self.calls = self.work / "calls"
        self.svg = self.work / "print.svg"
        self.table = self.work / "print.report.json"

    def pick(self, behavior, *options):
        self.draw.write_text(FAKE_DRAW + dedent(behavior) + """
if art is not None:
    args.svg.write_bytes(art.encode())
print(json.dumps(report) if raw is None else raw, flush=True)
if delay:
    time.sleep(delay)
raise SystemExit(status)
""", encoding="utf-8")
        self.draw.chmod(0o700)
        result = subprocess.run(
            [sys.executable, "-B", TOOL, self.network.name, self.svg.name,
             "--draw", self.draw.name, *options],
            cwd=self.work, capture_output=True, text=True, timeout=30,
        )
        self.assertEqual(self.network.read_bytes(), self.original)
        return result

    def summary(self, result):
        table = json.loads(result.stdout)
        self.assertEqual(json.loads(self.table.read_bytes()), table)
        return table

    def test_size_then_score_then_input_order_keeps_exact_winning_svg(self):
        result = self.pick("""
            report["score"] = [100, 70, 99, 80, 98, 80][trial - 1]
        """, "--aspect", "1.25", "1", "0.75", "--text-size", "0.3", "0.4")
        self.assertEqual(result.returncode, 0, result.stderr)
        table = self.summary(result)
        pairs = [[a, s] for a in (1.25, 1, 0.75) for s in (0.3, 0.4)]
        self.assertEqual([json.loads(line) for line in self.calls.read_text().splitlines()], pairs)
        self.assertEqual([[row["target_aspect_ratio"], row["text_size"]] for row in table["trials"]], pairs)
        self.assertEqual(table["winner"], table["trials"][3])
        self.assertEqual(table["winner"]["score"], 80)
        self.assertEqual(self.svg.read_bytes(), b'<svg xmlns="http://www.w3.org/2000/svg"><text>4</text></svg>\n')

    def test_both_edges_of_tolerance_without_rounding(self):
        result = self.pick("""
            error = [0.030000000000000002, -0.030000000000000002, 0.03, -0.03, 0.029999999999999995][trial - 1]
            report["aspect"].update(actual=args.aspect * (1 + error), relative_error=error)
        """, "--aspect", "1.5", "--text-size", "0.6", "0.55", "0.4", "0.45", "0.3", "--tolerance", "0.03")
        self.assertEqual(result.returncode, 0, result.stderr)
        table = self.summary(result)
        self.assertEqual([row["reasons"] for row in table["trials"]], [["aspect_tolerance"]] * 2 + [[], [], []])
        self.assertEqual(table["winner"]["relative_error"], -0.03)
        self.assertEqual(table["winner"]["text_size"], 0.45)

    def test_no_winner_keeps_every_rejection_and_no_art(self):
        result = self.pick("""
            if trial in (1, 5):
                report["hard_violations"] = 1
            if trial == 2:
                report["missing_important_names"] = 1
            if trial in (3, 5):
                report["missing_ordinary_names"] = 1
            if trial in (4, 5):
                report["labelled"] = 3
            if trial == 5:
                report["aspect"].update(actual=args.aspect * 0.999, relative_error=-0.001)
        """, "--aspect", "1", "2", "3", "4", "5", "--text-size", "0.4", "--tolerance", "0")
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertIn("no eligible combination", result.stderr)
        table = self.summary(result)
        self.assertIsNone(table["winner"])
        self.assertFalse(self.svg.exists())
        self.assertEqual([row["reasons"] for row in table["trials"]], [
            ["hard_violations"], ["missing_names"], ["missing_names"], ["missing_names"],
            ["hard_violations", "missing_names", "aspect_tolerance"],
        ])
        self.assertEqual(table["trials"][1]["missing_important_names"], 1)
        self.assertEqual(table["trials"][2]["missing_ordinary_names"], 1)

    def test_bad_reports_cannot_win_or_stop_later_trials(self):
        result = self.pick("""
            def changed(**fields):
                return json.dumps(dict(report, **fields))

            fit = report["aspect"]
            raw = [
                "bad JSON", "[]", '{"score": 100,' + json.dumps(report)[1:],
                changed(score=float("nan")), changed(score=90).replace("90", "1e400"),
                changed(hard_violations=False), changed(missing_important_names=-1),
                json.dumps({k: v for k, v in report.items() if k != "missing_ordinary_names"}),
                changed(aspect=None), changed(aspect=dict(fit, relative_error="0")),
                changed(aspect=dict(fit, actual=args.aspect * 2)),
                changed(target_aspect_ratio=7), changed(aspect=dict(fit, target=8)),
                changed(text_size=1), changed(score=True), changed(score=1),
            ][trial - 1]
        """, "--aspect", "1", "--text-size", *map(str, range(16, 0, -1)))
        self.assertEqual(result.returncode, 0, result.stderr)
        table = self.summary(result)
        self.assertEqual([r["reasons"] for r in table["trials"]], [["invalid_report"]] * 15 + [[]])
        self.assertEqual(table["winner"]["trial"], 16)

    def test_timeout_failed_draw_and_unusable_art_do_not_leak_into_winner(self):
        result = self.pick("""
            if trial == 1:
                delay = 60
            elif trial == 2:
                status = 7
            elif trial == 3:
                art = None
            elif trial == 4:
                art = ""
            elif trial == 5:
                art = "<svg>"
            elif trial == 6:
                art = "<html/>"
        """, "--aspect", "1", "--text-size", "0.9", "0.8", "0.7", "0.6", "0.5", "0.4", "0.3", "--timeout", "2")
        self.assertEqual(result.returncode, 0, result.stderr)
        table = self.summary(result)
        self.assertEqual([r["reasons"] for r in table["trials"]],
                         [["timeout"], ["draw_failed"]] + [["invalid_svg"]] * 4 + [[]])
        self.assertEqual(table["trials"][1]["exit_code"], 7)
        self.assertEqual(table["winner"]["trial"], 7)
        self.assertIn(b"<text>7</text>", self.svg.read_bytes())
        self.assertFalse(any(p.is_dir() for p in self.work.iterdir()))

    def test_invalid_settings_and_oversized_grids_never_start_draw(self):
        grid = ["--aspect", "1", "2", "--text-size", "0.3", "0.4"]
        for options in [
            ["--aspect", "1"], ["--text-size", "0.3"],
            [*grid, "--aspect", "nan"], [*grid, "--aspect", "0"],
            [*grid, "--text-size", "inf"], [*grid, "--text-size", "-1"],
            [*grid, "--timeout", "nan"], [*grid, "--timeout", "0"],
            [*grid, "--tolerance", "-0.1"], [*grid, "--tolerance", "inf"],
            [*grid, "--max-combinations", "0"], [*grid, "--max-combinations", "3"],
            [*grid, "--max-combinations", "61"], [*grid, "--aspect", *map(str, range(3, 32))],
        ]:
            with self.subTest(options=options):
                result = self.pick("", *options)
                self.assertEqual(result.returncode, 2, result.stderr)
                self.assertFalse(self.calls.exists())
                self.assertFalse(self.table.exists())
                self.assertFalse(self.svg.exists())

    def test_neither_output_can_overwrite_input_or_existing_work(self):
        for name in ("existing.svg", "alias.svg", "same.svg", "source.svg"):
            with self.subTest(name=name):
                self.svg = self.work / name
                if name == "existing.svg":
                    self.svg.write_bytes(b"keep this")
                elif name == "alias.svg":
                    self.svg.symlink_to(self.network.name)
                elif name == "same.svg":
                    self.network = self.svg
                    self.network.write_bytes(self.original)
                else:
                    self.network = self.svg.with_suffix(".report.json")
                    self.network.write_bytes(self.original)
                result = self.pick("", "--aspect", "1", "--text-size", "0.3")
                self.assertEqual(result.returncode, 2, result.stderr)
                self.assertIn("already exists", result.stderr)
                self.assertFalse(self.calls.exists())
        self.assertEqual((self.work / "existing.svg").read_bytes(), b"keep this")
        self.assertTrue((self.work / "alias.svg").is_symlink())


if __name__ == "__main__":
    unittest.main()
