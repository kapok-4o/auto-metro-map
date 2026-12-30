"""Simulated hosts and tiny stages exports. No cross-system measurements."""

import hashlib
import io
import json
import sys
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from tools import host_bytes


CITIES = ("london", "vienna", "chengdu")
INPUTS = {f"{city}.json": json.dumps({"city": city}).encode() for city in CITIES}
CONTENTS = {"map.json": '{"name":"成都"}'.encode(), "report.json": b'{"score":1}', "svg": b"<svg/>\n"}
SAMPLES = {
    f"{city}-{shape}.{suffix}": data
    for city in CITIES
    for shape in ("natural", "portrait")
    for suffix, data in CONTENTS.items()
}


def record(data):
    return {"bytes": len(data), "sha256": hashlib.sha256(data).hexdigest()}


def simulated(system):
    return {
        "schema": 1,
        "system": system,
        "arch": "arm64" if system == "macOS" else "x86_64",
        "commit": "a" * 40,
        "inputs": {name: record(data) for name, data in INPUTS.items()},
        "files": {name: record(data) for name, data in SAMPLES.items()},
    }


def cli(*args):
    out, err = io.StringIO(), io.StringIO()
    with redirect_stdout(out), redirect_stderr(err):
        try:
            status = host_bytes.main([str(arg) for arg in args])
        except SystemExit as error:
            status = error.code
    return status, out.getvalue(), err.getvalue()


class HostBytesTests(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory(dir=".")
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.hosts = [simulated(name) for name in ("Linux", "macOS", "Windows")]

    def compare(self):
        paths = []
        for index, host in enumerate(self.hosts):
            path = self.root / f"{index}.json"
            path.write_text(host if isinstance(host, str) else json.dumps(host), encoding="utf-8")
            paths.append(path)
        return cli("compare", *paths)

    def assert_rejected(self, *messages):
        status, out, err = self.compare()
        self.assertNotEqual(status, 0)
        self.assertEqual(out, "")
        for message in messages:
            self.assertIn(message, err)
        return err

    def test_matches_across_architectures_without_timings(self):
        self.hosts.reverse()
        for i, host in enumerate(self.hosts):
            host["median"] = {"layout": i + 1}
        status, out, err = self.compare()
        self.assertEqual(status, 0, err)
        self.assertIn("18 files", out)

    def test_one_byte_change_at_same_length(self):
        name = "vienna-portrait.svg"
        self.hosts[2]["files"][name] = record(b"<Svg/>\n")
        err = self.assert_rejected(name, "Windows", "digest mismatch")
        self.assertNotIn("byte length mismatch", err)
        self.assertNotIn("version mismatch", err)

    def test_crlf_and_lf_differ(self):
        name = "chengdu-natural.svg"
        self.hosts[1]["files"][name] = record(b"<svg/>\r\n")
        self.assert_rejected(name, "byte length mismatch", "digest mismatch", "macOS")

    def test_length_alone_matters(self):
        name = "london-portrait.report.json"
        self.hosts[0]["files"][name]["bytes"] += 1
        self.assert_rejected(name, "byte length mismatch")

    def test_version_and_input_mismatches_are_distinct(self):
        self.hosts[1]["commit"] = "b" * 40
        self.hosts[0]["inputs"]["vienna.json"] = record(INPUTS["vienna.json"] + b"\n")
        err = self.assert_rejected("version mismatch", "commit", "input digest mismatch", "vienna.json")
        self.assertNotIn("file digest mismatch", err)

    def test_invalid_baselines_are_distinct_from_missing_systems(self):
        self.hosts[0]["schema"] = 2
        del self.hosts[1]["inputs"]["london.json"]
        del self.hosts[2]["arch"]
        err = self.assert_rejected("manifest version mismatch", "missing inputs: london.json", "architecture")
        self.assertNotIn("missing system", err)

    def test_reports_each_changed_file_and_missing_host(self):
        self.hosts.pop()
        self.hosts[1]["files"]["london-portrait.map.json"] = record(b"{}")
        self.hosts[0]["files"]["vienna-natural.report.json"] = record(b'{"score":2}')
        self.assert_rejected("file digest mismatch for london-portrait.map.json",
                             "file digest mismatch for vienna-natural.report.json", "missing system: Windows")

    def test_same_system_with_different_arch_cannot_replace_windows(self):
        self.hosts[2].update(system="Linux", arch="arm64")
        self.assert_rejected("duplicate system: Linux", "missing system: Windows")

    def test_one_host_is_incomplete(self):
        self.hosts = self.hosts[:1]
        self.assert_rejected("missing system: macOS", "missing system: Windows")

    def test_even_identical_incomplete_manifests_fail(self):
        for host in self.hosts:
            del host["files"]["chengdu-portrait.map.json"]
            host["files"]["extra.svg"] = record(b"<svg/>")
        self.assert_rejected("missing files: chengdu-portrait.map.json", "unexpected files: extra.svg")

    def test_reject_invalid_records_and_duplicate_json_keys(self):
        name = "london-natural.map.json"
        self.hosts[0]["files"][name]["bytes"] = True
        self.hosts[1]["inputs"]["chengdu.json"]["sha256"] = "?" * 64
        self.hosts[2] = '{"system":"Linux",' + json.dumps(self.hosts[2])[1:]
        self.assert_rejected("invalid byte length", "invalid SHA-256", "duplicate key: system")

    def export(self, files):
        folder = self.root / "export"
        folder.mkdir()
        for name, data in files.items():
            (folder / name).write_bytes(data)
        return folder

    @patch.object(host_bytes, "platform")
    def test_generate_raw_manifest_without_paths(self, system):
        (self.root / "examples").mkdir()
        for name, data in INPUTS.items():
            (self.root / "examples" / name).write_bytes(data)
        name = "vienna-natural.svg"
        folder = self.export({**SAMPLES, name: b"<svg/>\r\n"})
        expected = simulated("macOS")
        expected["files"][name] = record(b"<svg/>\r\n")
        system.system.return_value = "Darwin"
        system.machine.return_value = "arm64"
        git = patch.object(host_bytes.subprocess, "check_output", return_value="a" * 40 + "\n")
        with patch.object(host_bytes, "ROOT", self.root), git:
            status, out, err = cli("manifest", folder)
            self.assertEqual(status, 0, err)
            self.assertEqual(json.loads(out), expected)
            path = self.root / "host.json"
            self.assertEqual(cli("manifest", folder, "-o", path), (0, "", ""))
            self.assertEqual(path.read_text(encoding="utf-8"), out)
            self.assertNotEqual(cli("manifest", folder, "-o", path)[0], 0)
            self.assertNotEqual(cli("manifest", folder, "-o", folder / "host.json")[0], 0)
            self.assertEqual(set(p.name for p in folder.iterdir()), set(SAMPLES))

    def test_export_with_missing_and_extra_file_fails(self):
        files = SAMPLES.copy()
        files["other.json"] = files.pop("vienna-natural.report.json")
        status, out, err = cli("manifest", self.export(files))
        self.assertNotEqual(status, 0)
        self.assertEqual(out, "")
        self.assertIn("missing files: vienna-natural.report.json", err)
        self.assertIn("unexpected files: other.json", err)


if __name__ == "__main__":
    unittest.main()
