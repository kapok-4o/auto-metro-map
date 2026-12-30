"""Run python3 -B tools/test_branch_plan.py from the repository root."""

import csv
import json
import random
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path


def sections(pairs, line="01"):
    return [(line, "East, West", "#ab12CD", a, b) for a, b in pairs.split()]


class BranchPlanTest(unittest.TestCase):
    def run_cli(self, segments, services, *options):
        with tempfile.TemporaryDirectory(dir=".") as directory:
            files = []
            for name, header, rows in (
                ("stations", "id,name,lon,lat", [(s, s + "站", 12.5, -3) for s in "HGFEDCBA"]),
                ("segments", "line,name,color,from,to", segments),
                ("services", "line,from,to,via", services),
            ):
                path = Path(directory) / (name + ".csv")
                with path.open("w", encoding="utf-8-sig", newline="") as output:
                    writer = csv.writer(output)
                    writer.writerow(header.split(","))
                    writer.writerows(rows)
                files.append(path)
            before = [path.read_bytes() for path in files]
            result = subprocess.run(
                [sys.executable, "-B", "tools/branch_plan.py", *files, "--name", "示例", *options],
                capture_output=True, encoding="utf-8",
            )
            self.assertEqual([path.read_bytes() for path in files], before)
            return result

    def check_plan(self, segments, services, expected, *options):
        shuffled = [(line, name, color, b, a) for line, name, color, a, b in segments]
        random.Random(42).shuffle(shuffled)
        for rows in (segments, shuffled):
            result = self.run_cli(rows, services, *options)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(result.stderr, "")
            network = json.loads(result.stdout)
            self.assertEqual(network["name"], "示例")
            self.assertEqual(network["stations"], [
                {"id": s, "name": s + "站", "lon": 12.5, "lat": -3} for s in "ABCDEFGH"
            ])
            self.assertEqual(network["lines"], [
                {"id": line, "name": "East, West", "color": "#ab12CD",
                 "paths": [list(path) for path in paths]}
                for line, paths in expected.items()
            ])
            covered = {
                (line["id"], frozenset((a, b)))
                for line in network["lines"] for path in line["paths"]
                for a, b in zip(path, path[1:])
            }
            self.assertEqual(covered, {(line, frozenset((a, b))) for line, _, _, a, b in rows})

    def reject(self, segments, services, *messages, options=()):
        result = self.run_cli(segments, services, *options)
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(result.stdout, "")
        self.assertNotIn("Traceback", result.stderr)
        for message in messages:
            self.assertIn(message, result.stderr)
        return result.stderr

    def test_double_y_keeps_both_through_services_in_order(self):
        segments = sections("AC BC CD DE EF EG")
        services = [("01", "F", "B", ""), ("01", "A", "G", "")]
        self.check_plan(segments, services, {"01": ["FEDCB", "ACDEG"]})

    def test_cross_branch_and_repeated_service_on_interleaved_lines(self):
        segments = sections("AB BC", "1") + sections("AC BC CD")
        services = [("1", "A", "C", ""), ("01", "B", "A", ""),
                    ("1", "A", "C", ""), ("01", "D", "B", "")]
        self.check_plan(segments, services, {"01": ["BCA", "DCB"], "1": ["ABC", "ABC"]})

    def test_diamond_needs_a_choice_for_each_service(self):
        segments = sections("BA DC BD AC")
        self.reject(segments, [("01", "A", "D", "")],
                    "services.csv:2", "line '01'", "('A', 'D')", "ambiguous", "via")
        self.check_plan(segments, [("01", "A", "D", "B"), ("01", "A", "D", "C")],
                        {"01": ["ABD", "ACD"]})

    def test_no_shortest_path_or_coverage_tiebreak(self):
        self.reject(sections("AB AC CB"), [("01", "A", "B", "C"), ("01", "A", "B", "")],
                    "services.csv:3", "('A', 'B')", "ambiguous")

    def test_ordered_via_across_two_diamonds(self):
        segments = sections("AB AC BD CD DE DF EG FG")
        self.reject(segments, [("01", "A", "G", "B")], "('A', 'G')", "ambiguous",
                    "('D', 'E')", "('D', 'F')")
        self.reject(segments, [("01", "A", "G", "F|B")], "('A', 'G')", "no path")
        self.check_plan(segments, [("01", "A", "G", "B|F"), ("01", "A", "G", "C|E")],
                        {"01": ["ABDFG", "ACDEG"]})

    def test_loop_needs_direction_and_cannot_retrace_a_single_edge(self):
        segments = sections("BA DC BD AC")
        self.reject(segments, [("01", "A", "A", "B")], "('A', 'A')", "ambiguous")
        self.check_plan(segments, [("01", "A", "A", "B|C"), ("01", "A", "A", "C|B")],
                        {"01": ["ABDCA", "ACDBA"]})
        self.reject(sections("AB"), [("01", "A", "A", "")], "('A', 'A')", "no path")

    def test_no_path_across_lines_or_by_revisiting_a_junction(self):
        segments = sections("AB BC BD EF") + sections("CE", "2")
        services = [("01", "A", "F", ""), ("2", "C", "E", ""), ("01", "A", "C", "D")]
        self.reject(segments, services, "('A', 'F'): no path", "('A', 'C') via ['D']: no path")

    def test_all_uncovered_pairs_including_line_without_services(self):
        segments = sections("AB CA CB", "2") + sections("AB BC CD DE")
        self.reject(segments, [("01", "A", "C", "")],
                    "line '01': uncovered segments [('C', 'D'), ('D', 'E')]",
                    "line '2': uncovered segments [('A', 'B'), ('A', 'C'), ('B', 'C')]")

    def test_limit_applies_per_service_even_after_finding_one_candidate(self):
        options = ("--max-steps", "1")
        services = [("01", "A", "B", ""), ("01", "B", "A", "")]
        self.check_plan(sections("AB"), services, {"01": ["AB", "BA"]}, *options)
        # The first check reaches B, but another route through C is still possible.
        for pairs in ("AB AC CB", "CA BC BA"):
            message = self.reject(sections(pairs), services[:1], "('A', 'B')", "search limit",
                                  options=options)
            for wrong_reason in ("ambiguous", "no path", "uncovered"):
                self.assertNotIn(wrong_reason, message)
        self.reject(sections("AB"), services, "positive", options=("--max-steps", "0"))

    def test_invalid_segments(self):
        for row, reason in (
            (("01", "East, West", "#ab12CD", "B", "A"), "duplicate segment"),
            (("01", "East, West", "#ab12CD", "A", "A"), "distinct stations"),
            (("01", "East, West", "#ab12CD", "A", "Z"), "unknown station 'Z'"),
            (("01", "East, West", "#123", "B", "C"), "invalid color"),
            (("01", "Other", "#ab12CD", "B", "C"), "conflicting"),
            (("01", "East, West", "#123456", "B", "C"), "conflicting"),
        ):
            with self.subTest(row=row):
                self.reject(sections("AB") + [row], [], "segments.csv:3", reason)
        self.reject([], [], "segments.csv", "at least one segment")

    def test_invalid_services(self):
        for row, reason in (
            (("2", "A", "B", ""), "unknown line"),
            (("01", "Z", "B", ""), "unknown station 'Z'"),
            (("01", "A", "B", "Z"), "unknown station 'Z'"),
            (("01", "A", "B", "C|C"), "distinct"),
            (("01", "A", "B", "A"), "endpoints"),
            (("01", "A", "B"), "columns"),
        ):
            with self.subTest(row=row):
                self.reject(sections("AB"), [row], "services.csv:2", reason)
        self.reject(sections("AB"), [("01", "A", "H", "")], "('A', 'H')", "no path")


if __name__ == "__main__":
    unittest.main()
