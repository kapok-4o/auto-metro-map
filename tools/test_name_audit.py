import csv
import io
import json
import sys
import unittest
from contextlib import nullcontext, redirect_stderr, redirect_stdout
from copy import deepcopy
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).parent.parent))
from tools import name_audit


def sample():
    return {
        "name": "Test",
        "stations": [
            {"id": "a", "name": "东门", "names": {"zh": "东", "zh-cn": "东", "zh-TW": "東門"}},
            {"id": "b", "name": "南站", "names": {"zh-CN": " \t\u3000"}},
            {"id": "c", "name": "北站", "names": {"zh-CN": "北站"}},
            {"id": "d", "name": "北站", "names": {"zh-CN": "东门"}},
        ],
        "lines": [
            {"id": "R", "paths": [["a", "b", "c", "a"], ["a", "b", "c", "a"], ["b", "c"]]},
            {"id": "S", "paths": [["a", "c", "d"]]},
        ],
    }


def run_cli(network, language, *options):
    output = io.StringIO()
    with patch("sys.stdin", io.StringIO(json.dumps(network))), redirect_stdout(output):
        name_audit.main(["-", language, *options])
    return output.getvalue()


class NameAuditTests(unittest.TestCase):
    def test_exact_key_coverage_and_collisions_after_fallback(self):
        network = sample()
        before = deepcopy(network)
        report = name_audit.audit(network, "zh-CN")
        self.assertEqual(network, before)
        self.assertEqual(
            {key: (row["status"], row["display"]) for key, row in report["stations"].items()},
            {"a": ("missing", "东门"), "b": ("blank", "南站"),
             "c": ("same", "北站"), "d": ("different", "东门")},
        )
        self.assertEqual(report["duplicates"], {"东门": ["a", "d"]})
        self.assertEqual(report["coverage"], {"translated": 2, "total": 4, "ratio": 0.5})
        self.assertEqual(report["lines"], {
            "R": {"translated": 1, "total": 3, "ratio": 1 / 3},
            "S": {"translated": 2, "total": 3, "ratio": 2 / 3},
        })
        self.assertEqual(report["missing_interchanges"], ["a"])

    def test_no_translations_includes_unserved_stations_and_walking_transfers(self):
        network = sample()
        for station in network["stations"]:
            del station["names"]
        network["stations"].append({"id": "e", "name": "未开通"})
        network["links"] = [["b", "d"], ["d", "b"], ["e", "e"]]
        report = name_audit.audit(network, "fr")
        self.assertEqual(report["coverage"], {"translated": 0, "total": 5, "ratio": 0})
        self.assertEqual(report["duplicates"], {"北站": ["c", "d"]})
        self.assertEqual(report["missing_interchanges"], ["a", "b", "c", "d"])
        self.assertEqual(report["stations"]["b"]["lines"], ["R"])
        self.assertEqual(report["stations"]["e"]["lines"], [])

    def test_nonblank_display_is_not_trimmed_or_case_folded(self):
        network = sample()
        for station, text in zip(network["stations"], [" Park ", "Park", "park", "Park"]):
            station["names"] = {"en": text}
        report = name_audit.audit(network, "en")
        self.assertEqual(report["duplicates"], {"Park": ["b", "d"]})
        self.assertEqual(report["stations"]["a"]["display"], " Park ")
        self.assertEqual(report["coverage"]["ratio"], 1)
        self.assertEqual(report["missing_interchanges"], [])
        self.assertEqual(name_audit.audit(network, "en-GB")["coverage"]["translated"], 0)

    def test_only_one_nonblank_translation_and_a_blank_interchange(self):
        network = sample()
        network["stations"][2]["names"]["fr"] = ""
        network["stations"][3]["names"]["fr"] = "南站"
        report = name_audit.audit(network, "fr")
        self.assertEqual(report["coverage"], {"translated": 1, "total": 4, "ratio": 0.25})
        self.assertEqual(report["stations"]["c"]["status"], "blank")
        self.assertEqual(report["missing_interchanges"], ["a", "c"])
        self.assertEqual(report["duplicates"], {"南站": ["b", "d"]})
        network["stations"].reverse()
        network["lines"].reverse()
        self.assertEqual(name_audit.audit(network, "fr"), report)

    def test_empty_network_and_empty_line_have_no_percentage(self):
        network = {"stations": [], "lines": [{"id": "R", "paths": [[]]}]}
        empty = {"translated": 0, "total": 0, "ratio": None}
        report = json.loads(run_cli(network, "de", "--json"))
        self.assertEqual(report["coverage"], empty)
        self.assertEqual(report["lines"]["R"], empty)
        text = run_cli(network, "de")
        self.assertEqual(text.count("No data"), 2)
        self.assertNotIn("%", text)
        self.assertIn("No fallbacks", text)
        self.assertIn("No duplicate display names", text)

    def test_text_report_and_csv_round_trip_only_fallbacks(self):
        network = sample()
        original = '駅,"北"\r\n广场'
        network["stations"][1]["name"] = original
        out = io.StringIO(newline="")
        with patch("builtins.open", return_value=nullcontext(out)) as create:
            text = run_cli(network, "zh-CN", "--csv", "pending.csv")
        create.assert_called_once_with("pending.csv", "x", encoding="utf-8", newline="")
        out.seek(0)
        self.assertEqual(list(csv.DictReader(out)), [
            {"id": "a", "name": "东门", "lines": "R, S", "reason": "missing"},
            {"id": "b", "name": original, "lines": "R", "reason": "blank"},
        ])
        self.assertIn("2/4 (50.0%)", text)
        self.assertIn("1/3 (33.3%)", text)
        self.assertIn("2/3 (66.7%)", text)
        hubs, other = text.split("Missing at interchanges")[1].split("Other fallbacks")
        self.assertIn("'a'", hubs)
        self.assertNotIn("'b'", hubs)
        gaps, duplicates = other.split("Duplicate display names")
        self.assertIn("'b'", gaps)
        self.assertIn("东门", duplicates)
        self.assertIn("'a'", duplicates)
        self.assertIn("'d'", duplicates)

    def test_refuse_to_overwrite_the_input_network(self):
        source = io.StringIO(json.dumps(sample()))
        with patch("builtins.open", side_effect=[source, FileExistsError("exists")]) as files:
            with redirect_stderr(io.StringIO()), self.assertRaises(SystemExit) as error:
                name_audit.main(["net.json", "fr", "--csv", "net.json"])
        self.assertEqual(error.exception.code, 2)
        self.assertEqual(files.call_args.args[:2], ("net.json", "x"))

    def test_bad_data_cannot_silently_change_the_counts(self):
        for field, item in [
            ("stations", {"id": "a", "name": "Duplicate"}),
            ("stations", {"id": "x", "name": "X", "names": {"en": None}}),
            ("lines", {"id": "T", "paths": [["unknown"]]}),
            ("lines", {"id": "R", "paths": []}),
            ("links", ["a"]),
        ]:
            with self.subTest(item=item), self.assertRaises(ValueError):
                network = sample()
                network.setdefault(field, []).append(item)
                name_audit.audit(network, "en")


if __name__ == "__main__":
    unittest.main()
