"""Run from the repository root with python3 -B tools/test_issue_pack.py."""

import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
import zipfile

sys.path.insert(0, str(Path(__file__).parent.parent))
from tools import issue_pack


SCRIPT = Path(__file__).with_name("issue_pack.py")
PRIVATE = "虚构甲七"
FAKE_PATH = f"/fictional/{PRIVATE}/private.json"
SECRETS = (PRIVATE, json.dumps(PRIVATE)[1:-1], "/fictional/", "private.json", "PrivateStop")


def run_cli(*args, stdin=""):
    return subprocess.run(
        [sys.executable, "-B", SCRIPT, *args],
        input=stdin, text=True, capture_output=True, timeout=10,
    )


class IssuePackTests(unittest.TestCase):
    def setUp(self):
        work = tempfile.TemporaryDirectory(dir=".")
        self.addCleanup(work.cleanup)
        self.root = Path(work.name)
        self.check = self.root / f"{PRIVATE}-check.json"
        self.settings = self.root / f"{PRIVATE}-settings.json"
        self.output = self.root / f"{PRIVATE}-out.zip"

    def unpack(self, result):
        self.assertEqual(result.returncode, 0, result.stderr)
        with zipfile.ZipFile(self.output) as archive:
            self.assertEqual(archive.namelist(), ["diagnostics.json", "README.txt"])
            self.assertEqual(archive.comment, b"")
            contents = {}
            for member in archive.infolist():
                self.assertEqual(member.date_time, (1980, 1, 1, 0, 0, 0))
                self.assertEqual(member.comment, b"")
                self.assertEqual(member.extra, b"")
                contents[member.filename] = archive.read(member).decode("utf-8")
        raw = self.output.read_bytes()
        for secret in SECRETS:
            self.assertNotIn(secret.encode(), raw)
            self.assertNotIn(secret, result.stdout + result.stderr + "".join(contents.values()))
        return json.loads(contents["diagnostics.json"]), contents["README.txt"]

    def test_type_error_keeps_the_station_index_but_no_user_text(self):
        report = {"ok": False, "errors": [{
            "kind": "type", "path": f"stations[17].names.{FAKE_PATH}.lines[83]",
            "message": f"PrivateStop at {FAKE_PATH}",
        }]}
        self.check.write_text(json.dumps(report), encoding="utf-8")
        self.settings.write_text('{"style":"transit","dark":true}', encoding="utf-8")
        data, guide = self.unpack(run_cli(self.check, self.output, "--settings", self.settings))
        self.assertEqual(data["errors"], [{"kind": "type", "location": ["stations", 17, "names"]}])
        self.assertEqual(data["settings"], {"style": "transit", "dark": True})
        self.assertEqual(data["counts"], {"total": 1, "by_code": {"type": 1}})
        self.assertIn("stations[17].names", guide)
        self.assertIn("译名", guide)
        self.assertNotIn("83", guide)

        # Changing discarded text, key order and filenames cannot change even one byte.
        second = self.root / "repeat.zip"
        report["errors"][0].update(path="stations[17].names.en", message="expected string")
        self.settings.write_text('{"dark":true,"style":"transit"}', encoding="utf-8")
        result = run_cli("-", second, "--settings", self.settings, stdin=json.dumps(report))
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.output.read_bytes(), second.read_bytes())

    def test_semantic_codes_locations_and_counts(self):
        cases = [
            ("string", f"names.{PRIVATE}.[48]", ["names"]),
            ("duplicate", "lines[1].id", ["lines", 1, "id"]),
            ("color", "lines[1].color", ["lines", 1, "color"]),
            ("unknown", "lines[1].paths[2][35]", ["lines", 1, "paths", 2, 35]),
            ("empty", "lines", ["lines"]),
            ("unknown", "links[3][0]", ["links", 3, 0]),
            ("string", f"water[4].names.{FAKE_PATH}", ["water", 4, "names"]),
            ("water", "water[4].rings[5]", ["water", 4, "rings", 5]),
            ("coordinate", "water[4].rings[5][6][1]", ["water", 4, "rings", 5, 6, 1]),
            ("orphan", "stations[8].id", ["stations", 8, "id"]),
        ]
        errors = [{"kind": "semantic", "code": c, "path": p} for c, p, _ in cases]
        report = json.dumps({"ok": False, "errors": errors})
        data, guide = self.unpack(run_cli("-", self.output, stdin=report))
        self.assertEqual(data["errors"], [
            {"kind": "semantic", "code": c, "location": loc} for c, _, loc in cases
        ])
        self.assertFalse(data["ok"])
        self.assertEqual(data["counts"], {"total": len(cases), "by_code": {
            "string": 2, "duplicate": 1, "color": 1, "unknown": 2,
            "empty": 1, "water": 1, "coordinate": 1, "orphan": 1,
        }})
        self.assertIn("lines[1].paths[2][35]", guide)
        self.assertIn("water[4].rings[5][6][1]", guide)
        self.assertIn("车站 ID", guide)

    def test_syntax_preserves_zero_column(self):
        error = {"kind": "syntax", "line": 9, "column": 0}
        report = json.dumps({"ok": False, "errors": [error]})
        data, guide = self.unpack(run_cli("-", self.output, stdin=report))
        self.assertEqual(data["errors"], [error])
        self.assertEqual(data["counts"]["by_code"], {"syntax": 1})
        self.assertIn("第 9 行第 0 列", guide)

    def test_at_the_validation_limit_the_guide_warns_about_unreported_errors(self):
        errors = [{"kind": "semantic", "code": "coordinate", "path": f"stations[{i}].lon"}
                  for i in range(64)]
        data, guide = self.unpack(run_cli("-", self.output, stdin=json.dumps({"ok": False, "errors": errors})))
        self.assertEqual(data["counts"], {"total": 64, "by_code": {"coordinate": 64}})
        self.assertIn("stations[63].lon", guide)
        self.assertIn("上限", guide)

    def test_successful_check_and_drawing_settings(self):
        settings = {"style": "classic", "dark": False, "bilingual": True,
                    "text_size": 0.3, "spread": 0, "target_aspect_ratio": 0.72}
        self.settings.write_text(json.dumps(settings), encoding="utf-8")
        report = '{"ok":true,"errors":[]}'
        data, guide = self.unpack(run_cli("-", self.output, "--settings", self.settings, stdin=report))
        self.assertEqual(data, {"ok": True, "errors": [], "settings": settings,
                                "counts": {"total": 0, "by_code": {}}})
        self.assertIn("预检通过", guide)

    def assert_rejected(self, result):
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(result.stdout, "")
        self.assertTrue(result.stderr)
        self.assertNotIn("Traceback", result.stderr)
        for secret in SECRETS:
            self.assertNotIn(secret, result.stderr)
        self.assertFalse(self.output.exists())

    def test_cli_rejects_network_bad_json_unknown_fields_and_missing_files(self):
        for raw in (
            json.dumps({"name": PRIVATE, "stations": [], "lines": []}),
            json.dumps({"ok": True, "errors": [], PRIVATE: FAKE_PATH}),
            json.dumps({"ok": False, "errors": [{"kind": "type", "path": FAKE_PATH, "message": PRIVATE}]}),
            '{"ok":false,"errors":[{"kind":"semantic","code":"empty","path":"lines","path":"lines"}]}',
            '{"ok":true,"errors":[],"ok":true}',
            '{"ok":true,"errors":',
        ):
            with self.subTest(raw=raw):
                self.assert_rejected(run_cli("-", self.output, stdin=raw))
        self.assert_rejected(run_cli(self.check, self.output))
        self.assert_rejected(run_cli("-", self.output, f"--{PRIVATE}"))

    def test_invalid_settings_are_not_ignored_or_echoed(self):
        for raw in (
            '[]', '{"dark":1}', '{"style":"classic","style":"transit"}',
            '{"spread":NaN}', '{"spread":1.01}', '{"target_aspect_ratio":1e400}',
            '{"text_size":false}', '{"text_size":0}', '{"bilingual":"en"}',
            json.dumps({"style": PRIVATE}), json.dumps({"language": FAKE_PATH}),
            json.dumps({"station_markers": {PRIVATE: 3}}),
        ):
            with self.subTest(raw=raw):
                self.settings.write_text(raw, encoding="utf-8")
                self.assert_rejected(run_cli("-", self.output, "--settings", self.settings,
                                             stdin='{"ok":true,"errors":[]}'))

    def test_inputs_and_existing_files_are_never_overwritten(self):
        self.check.write_bytes(b'{"ok":true,"errors":[]}')
        self.settings.write_bytes(b'{"spread":1}')
        previous = self.root / "previous.zip"
        previous.write_bytes(b"keep")
        alias = self.root / "alias.zip"
        alias.symlink_to(self.check.name)
        for target in (self.check, self.settings, previous, alias):
            with self.subTest(target=target.name):
                self.assert_rejected(run_cli(self.check, target, "--settings", self.settings))
        self.assertEqual(self.check.read_bytes(), b'{"ok":true,"errors":[]}')
        self.assertEqual(self.settings.read_bytes(), b'{"spread":1}')
        self.assertTrue(alias.is_symlink())
        self.assertEqual(previous.read_bytes(), b"keep")

    def test_rejects_invalid_report_shapes(self):
        error = {"kind": "semantic", "code": "empty", "path": "lines"}
        for report in (
            [], {}, {"ok": 1, "errors": []}, {"ok": False, "errors": []},
            {"ok": True, "errors": [error]}, {"ok": False, "errors": {}},
            {"ok": False, "errors": [error] * 65},
        ):
            with self.subTest(report=report), self.assertRaises(ValueError):
                issue_pack.summarize(report)

    def test_rejects_unknown_diagnostics_and_spoofed_paths(self):
        for item in (
            None, {}, {"kind": PRIVATE},
            {"kind": "syntax", "line": True, "column": 1},
            {"kind": "syntax", "line": 2, "column": -1},
            {"kind": "syntax", "line": 1, "column": 2.0},
            {"kind": "type", "path": "stations"},
            {"kind": "type", "path": "stations", "message": {}},
            {"kind": "semantic", "code": PRIVATE, "path": "lines"},
            {"kind": "semantic", "code": "color", "path": "stations[1].name"},
            {"kind": "semantic", "code": "empty", "path": "lines", "message": PRIVATE},
        ):
            with self.subTest(item=item), self.assertRaises(ValueError):
                issue_pack.summarize({"ok": False, "errors": [item]})
        for path in (
            FAKE_PATH, None, PRIVATE, f"stations[2].{PRIVATE}", "stations[].id",
            "stations[-1].id", "stations[01].id", "stations[０].id", "stations[0].id\n",
            "stations[18446744073709551616].id", "lines[0].names.secret",
            "lines[0].paths[1].id", "links[0][2]", "water[0].points[1][2]",
        ):
            item = {"kind": "type", "message": PRIVATE, "path": path}
            with self.subTest(path=path), self.assertRaises(ValueError):
                issue_pack.summarize({"ok": False, "errors": [item]})

    def test_type_locations_include_root_and_array_containers(self):
        for path, expected in (
            ("$", ["$"]), ("names.", ["names"]), ("stations", ["stations"]),
            ("lines[2].paths[8]", ["lines", 2, "paths", 8]),
            ("water[1].points[4][0]", ["water", 1, "points", 4, 0]),
            ("water[1].rings[2][3]", ["water", 1, "rings", 2, 3]),
        ):
            item = {"kind": "type", "path": path, "message": PRIVATE}
            with self.subTest(path=path):
                self.assertEqual(issue_pack.diagnostic(item), {"kind": "type", "location": expected})


if __name__ == "__main__":
    unittest.main()
