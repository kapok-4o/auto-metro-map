import io
import json
import subprocess
import sys
import tomllib
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from tools import licenses


def run_cli(*args):
    out, err = io.StringIO(), io.StringIO()
    with redirect_stdout(out), redirect_stderr(err):
        status = licenses.main(args)
    return status, out.getvalue(), err.getvalue()


class LicenseTests(unittest.TestCase):
    def test_dual_license_and_nested_optional_versions(self):
        expression = "(MIT OR Apache-2.0) AND Unicode-3.0"
        metadata = {
            "workspace_members": ["root"],
            "packages": [
                {"id": "root", "name": "local", "version": "1", "license": "MIT"},
                {"id": "ink", "name": "ink", "version": "1", "license": expression},
            ],
        }
        lock = {"packages": {
            "": {"name": "local-web", "version": "1"},
            "node_modules/@demo/ink": {"version": "2", "license": "ISC"},
            "node_modules/pen/node_modules/@demo/ink": {
                "version": "1", "license": "MIT OR BSD-2-Clause", "optional": True,
            },
        }}
        report = licenses.build_report(metadata, lock)
        self.assertEqual([
            (p["ecosystem"], p["name"], p["version"], p["license"])
            for p in report["packages"]
        ], [
            ("cargo", "ink", "1", expression),
            ("npm", "@demo/ink", "1", "MIT OR BSD-2-Clause"),
            ("npm", "@demo/ink", "2", "ISC"),
        ])
        self.assertEqual(report["missing"], [])
        self.assertEqual(report["conflicts"], [])

    def test_distinct_declarations_for_the_same_package(self):
        metadata = {"workspace_members": [], "packages": [
            {"id": "a", "name": "ink", "version": "1", "license": "MIT/Apache-2.0"},
            {"id": "b", "name": "paper", "version": "2", "license": None,
             "license_file": "/example-cache/LICENSE"},
        ]}
        entries = {
            "node_modules/ink": {"version": "1", "license": "MIT"},
            "node_modules/a/node_modules/ink": {"version": "1", "license": "MIT"},
            "node_modules/alias": {"name": "ink", "version": "1", "license": "ISC"},
            "node_modules/pen": {"version": "1", "license": "  "},
            "node_modules/b/node_modules/pen": {"version": "1", "license": "BSD-3-Clause"},
            "node_modules/paper": {"version": "2", "resolved": "file:example-cache/paper"},
        }
        report = licenses.build_report(metadata, {"packages": entries})
        self.assertEqual(report, licenses.build_report(
            metadata, {"packages": dict(reversed(entries.items()))}))
        self.assertEqual([(p["name"], p["license"]) for p in report["packages"]],
                         [("ink", "MIT/Apache-2.0"), ("pen", "BSD-3-Clause")])
        self.assertEqual([(p["name"], p["license"]) for p in report["conflicts"]],
                         [("ink", "ISC"), ("ink", "MIT")])
        self.assertEqual([(p["ecosystem"], p["name"]) for p in report["missing"]],
                         [("cargo", "paper"), ("npm", "paper"), ("npm", "pen")])
        self.assertTrue(all(p["license"] is None for p in report["missing"]))
        table = licenses.format_table(report)
        for label in ("Missing", "Conflicting", "MIT/Apache-2.0", "ISC", "paper"):
            self.assertIn(label, table)
        for output in (json.dumps(report), table):
            self.assertNotIn("example-cache", output)

    def test_offline_failure_names_the_gap_without_echoing_paths(self):
        for message in ("failed to download `ink v1.2.3`",
                        "no matching package named `ink` found",
                        'failed to select a version for the requirement `ink = "^1"`'):
            failure = subprocess.CalledProcessError(
                101, "cargo", stderr=f"error: {message}\nlocation: /example-cache/ink".encode())
            with self.subTest(message=message), patch.object(
                    licenses.subprocess, "run", side_effect=failure) as run:
                status, out, err = run_cli("--json")
                self.assertNotEqual(status, 0)
                self.assertFalse(out)
                self.assertIn("offline", err)
                self.assertIn("ink", err)
                self.assertNotIn("example-cache", err)
                run.assert_called_once()
                self.assertEqual(run.call_args.args[0],
                                 ["cargo", "metadata", "--locked", "--offline", "--format-version", "1"])

    def test_optional_rust_version_and_incomplete_metadata(self):
        def crate(version):
            return {"name": "ink", "version": version, "id": "ink-" + version,
                    "source": "registry+https://example.org/index", "license": "ISC"}

        first, optional = crate("1"), crate("2")
        locked = {"package": [first, optional]}
        default = {"workspace_members": [], "packages": [first]}
        full = {"workspace_members": [], "packages": [optional, first]}
        with patch.object(licenses, "cargo_metadata", side_effect=[default, full]) as metadata:
            report = licenses.build_report(licenses.load_rust(locked), {"packages": {}})
            metadata.assert_called_with("--all-features")
        self.assertEqual([p["version"] for p in report["packages"]], ["1", "2"])
        with patch.object(licenses, "cargo_metadata", return_value=default):
            with self.assertRaisesRegex(ValueError, "ink 2"):
                licenses.load_rust(locked)

    def test_local_paths_and_unknown_licenses(self):
        lock = {"packages": {
            "node_modules/unknown": {"version": "1", "license": "NOASSERTION"},
            "node_modules/local": {"version": "1", "license": "SEE LICENSE IN /example-cache/COPYING"},
        }}
        report = licenses.build_report({"workspace_members": [], "packages": []}, lock)
        self.assertEqual([p["name"] for p in report["missing"]], ["local", "unknown"])
        self.assertNotIn("example-cache", json.dumps(report))
        self.assertNotIn("example-cache", licenses.format_table(report))
        with patch.object(Path, "read_text", side_effect=OSError("unreadable /example-cache/lock")):
            status, out, err = run_cli()
        self.assertNotEqual(status, 0)
        self.assertFalse(out)
        self.assertIn("Cargo.lock", err)
        self.assertNotIn("package-lock.json", err)
        self.assertNotIn("example-cache", err)

    def test_repository_matches_both_locks(self):
        status, out, err = run_cli("--json")
        self.assertEqual(status, 0, err)
        report = json.loads(out)
        rust = tomllib.loads((ROOT / "Cargo.lock").read_text(encoding="utf-8"))
        web = json.loads((ROOT / "web/package-lock.json").read_text(encoding="utf-8"))
        crates = {("cargo", p["name"], p["version"]) for p in rust["package"] if "source" in p}
        npm = {
            ("npm", p.get("name", key.split("node_modules/")[-1]), p["version"]): p["license"]
            for key, p in web["packages"].items() if key and not p.get("link")
        }
        self.assertEqual(report["missing"], [])
        self.assertEqual(report["conflicts"], [])
        rows = report["packages"]
        keys = [(p["ecosystem"], p["name"], p["version"]) for p in rows]
        self.assertEqual(keys, sorted(crates.union(npm)))
        for key, row in zip(keys, rows):
            self.assertTrue(row["source"])
            if key in npm:
                self.assertEqual(row["license"], npm[key])
        self.assertNotIn(str(ROOT), out)
        self.assertNotIn(".cargo/", out)
        self.assertNotIn("node_modules/", out)


if __name__ == "__main__":
    unittest.main()
