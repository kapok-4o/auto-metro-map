import io
import json
import subprocess
import sys
import unittest
from contextlib import redirect_stdout, redirect_stderr
from copy import deepcopy
from pathlib import Path
from tempfile import TemporaryDirectory

sys.path.insert(0, str(Path(__file__).parent.parent))
from tools import city_ledger


def network(lines):
    station_ids = sorted({station for paths in lines.values() for path in paths for station in path})
    return {
        "name": "Sample",
        "stations": [{"id": station, "name": station} for station in station_ids],
        "lines": [
            {"id": line, "name": line, "color": "#123456", "paths": paths}
            for line, paths in lines.items()
        ],
    }


def ledger(*rows):
    return {"rows": list(rows)}


class CityLedgerTests(unittest.TestCase):
    def test_one_source_row_matches_one_path_in_order(self):
        data = network({"1": [["A", "B", "C", "D"]]})
        table = ledger({
            "source": "Operator timetable",
            "date": "2026-01-15",
            "line": "1",
            "direction": "A-D",
            "endpoints": ["A", "D"],
            "must_pass": ["B", "C"],
            "stops": [4, 4],
        })

        report = city_ledger.audit(data, table)

        self.assertEqual([row["status"] for row in report["rows"]], ["consistent"])
        self.assertEqual(report["rows"][0]["row"], 0)
        self.assertEqual(report["rows"][0]["candidates"][0]["path"], 0)
        self.assertEqual(report["coverage"], {
            "covered": 1,
            "denominator": 1,
            "lines": 1,
            "missing": [],
        })

    def test_wrong_order_is_contradictory_even_when_stop_count_matches(self):
        data = network({"1": [["A", "B", "C", "D"]]})
        table = ledger({
            "source": "Old timetable", "date": "2024-01-01", "line": "1",
            "direction": "A-D", "endpoints": ["A", "D"],
            "must_pass": ["C", "B"], "stops": [4, 4],
        })

        row = city_ledger.audit(data, table)["rows"][0]

        self.assertEqual(row["status"], "contradictory")
        self.assertEqual(row["reason"], "station_order")
        self.assertEqual(row["actual_stop_count"], 4)

    def test_branches_cannot_be_concatenated_and_multiple_paths_are_explicit(self):
        data = network({"1": [["A", "B", "C"], ["A", "D", "E"]]})
        split = ledger({
            "source": "Map", "date": "2026-01-01", "line": "1",
            "direction": "C-E", "endpoints": ["C", "E"],
            "must_pass": ["A"], "stops": [3, 5],
        })
        ambiguous_data = network({"1": [["A", "B", "C"], ["A", "D", "C"]]})
        ambiguous = ledger({
            "source": "Map", "date": "2026-01-01", "line": "1",
            "direction": "A-terminal", "endpoints": ["A", "C"],
            "must_pass": [], "stops": [3, 3],
        })

        split_row = city_ledger.audit(data, split)["rows"][0]
        ambiguous_row = city_ledger.audit(ambiguous_data, ambiguous)["rows"][0]

        self.assertEqual(split_row["status"], "contradictory")
        self.assertEqual(split_row["reason"], "no_single_path")
        self.assertEqual(split_row["candidate_paths"], [0, 1])
        self.assertEqual(ambiguous_row["status"], "multiple_candidates")
        self.assertEqual([candidate["path"] for candidate in ambiguous_row["candidates"]], [0, 1])

    def test_ring_can_match_across_the_stored_first_station(self):
        data = network({"R": [["A", "B", "C", "D", "A"]]})
        table = ledger({
            "source": "Ring board", "date": "2026-02-01", "line": "R",
            "direction": "C-B", "endpoints": ["C", "B"],
            "must_pass": ["D", "A"], "stops": [4, 4],
        })

        row = city_ledger.audit(data, table)["rows"][0]

        self.assertEqual(row["status"], "consistent")
        self.assertEqual(row["candidates"][0]["path"], 0)
        self.assertEqual(row["candidates"][0]["stations"], ["C", "D", "A", "B"])

    def test_old_table_missing_a_network_line_is_in_coverage_denominator(self):
        data = network({"1": [["A", "B"]], "2": [["C", "D"]]})
        table = ledger({
            "source": "Old list", "date": "2023-01-01", "line": "1",
            "direction": "A-B", "endpoints": ["A", "B"],
            "must_pass": [], "stops": [2, 2],
        })

        report = city_ledger.audit(data, table)

        missing = [row for row in report["rows"] if row["status"] == "source_missing"]
        self.assertEqual(len(missing), 1)
        self.assertEqual(missing[0]["line"], "2")
        self.assertIsNone(missing[0]["row"])
        self.assertEqual(report["coverage"], {
            "covered": 1,
            "denominator": 2,
            "lines": 2,
            "missing": ["2"],
        })

    def test_cli_has_help_sample_and_error_exit_without_writing_inputs(self):
        data = network({"1": [["A", "B", "C"]]})
        table = ledger({
            "source": "Sample", "date": "2026-01-01", "line": "1",
            "direction": "A-C", "endpoints": ["A", "C"],
            "must_pass": ["B"], "stops": [3, 3],
        })
        with TemporaryDirectory(dir=Path.cwd()) as directory:
            network_path = Path(directory) / "network.json"
            ledger_path = Path(directory) / "ledger.json"
            network_path.write_text(json.dumps(data), encoding="utf-8")
            ledger_path.write_text(json.dumps(table), encoding="utf-8")
            before = (network_path.read_bytes(), ledger_path.read_bytes())
            output = io.StringIO()
            with redirect_stdout(output):
                status = city_ledger.main([str(network_path), str(ledger_path), "--json"])
            self.assertEqual(status, 0)
            self.assertEqual((network_path.read_bytes(), ledger_path.read_bytes()), before)
            self.assertEqual(json.loads(output.getvalue())["rows"][0]["status"], "consistent")

        output = io.StringIO()
        with redirect_stdout(output):
            status = city_ledger.main(["--help"])
        self.assertEqual(status, 0)
        self.assertIn("usage", output.getvalue().lower())
        self.assertIn("consistent", output.getvalue())

    def test_strict_cli_returns_error_for_contradiction_and_keeps_json_clean(self):
        data = network({"1": [["A", "B", "C"]]})
        table = ledger({
            "source": "Sample", "date": "2026-01-01", "line": "1",
            "direction": "A-C", "endpoints": ["A", "C"],
            "must_pass": ["C", "B"], "stops": [3, 3],
        })
        with TemporaryDirectory(dir=Path.cwd()) as directory:
            network_path = Path(directory) / "network.json"
            ledger_path = Path(directory) / "ledger.json"
            network_path.write_text(json.dumps(data), encoding="utf-8")
            ledger_path.write_text(json.dumps(table), encoding="utf-8")
            output, error = io.StringIO(), io.StringIO()
            with redirect_stdout(output), redirect_stderr(error):
                status = city_ledger.main([
                    str(network_path), str(ledger_path), "--json", "--fail-on-issues"
                ])
        self.assertEqual(status, 1)
        self.assertEqual(error.getvalue(), "")
        self.assertEqual(json.loads(output.getvalue())["rows"][0]["status"], "contradictory")

    def test_executable_command_has_zero_and_nonzero_issue_exit_codes(self):
        data = network({"1": [["A", "B", "C"]]})
        good_table = ledger({
            "source": "Sample", "date": "2026-01-01", "line": "1",
            "direction": "A-C", "endpoints": ["A", "C"],
            "must_pass": ["B"], "stops": [3, 3],
        })
        bad_table = deepcopy(good_table)
        bad_table["rows"][0]["must_pass"] = ["C", "B"]
        with TemporaryDirectory(dir=Path.cwd()) as directory:
            network_path = Path(directory) / "network.json"
            good_path = Path(directory) / "good.json"
            bad_path = Path(directory) / "bad.json"
            network_path.write_text(json.dumps(data), encoding="utf-8")
            good_path.write_text(json.dumps(good_table), encoding="utf-8")
            bad_path.write_text(json.dumps(bad_table), encoding="utf-8")
            script = Path(__file__).with_name("city_ledger.py")
            good = subprocess.run(
                [sys.executable, "-B", str(script), str(network_path), str(good_path), "--json"],
                cwd=Path.cwd(), capture_output=True, text=True, check=False,
            )
            bad = subprocess.run(
                [sys.executable, "-B", str(script), str(network_path), str(bad_path),
                 "--json", "--fail-on-issues"],
                cwd=Path.cwd(), capture_output=True, text=True, check=False,
            )
        self.assertEqual((good.returncode, good.stderr), (0, ""))
        self.assertEqual(bad.returncode, 1)
        self.assertEqual(bad.stderr, "")
        self.assertEqual(json.loads(good.stdout)["rows"][0]["status"], "consistent")
        self.assertEqual(json.loads(bad.stdout)["rows"][0]["status"], "contradictory")


if __name__ == "__main__":
    unittest.main()
