import io
import json
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path
from unittest.mock import patch

import versions


VERSION = "1.2.3-rc.2"


class VersionTests(unittest.TestCase):
    def setUp(self):
        self.root = Path(__file__).resolve().parent / "sample"
        self.files = {
            "Cargo.toml": f"""
                [workspace]
                members = ["apps/view", "engine"]
                [workspace.package]
                version = "{VERSION}"
            """,
            "engine/Cargo.toml": """
                [package]
                name = "rail"
                version.workspace = true
            """,
            "apps/view/Cargo.toml": f"""
                [package]
                name = "viewer"
                version = "{VERSION}"
                [dependencies]
                core = {{ package = "rail", path = "../../engine", version = "{VERSION}" }}
                [dev-dependencies]
                rail = "9"
            """,
            "Cargo.lock": f"""
                version = 4
                [[package]]
                name = "rail"
                version = "9.0.0"
                source = "registry+https://example.invalid"
                [[package]]
                name = "rail"
                version = "{VERSION}"
                [[package]]
                name = "viewer"
                version = "{VERSION}"
            """,
            "web/package.json": json.dumps({"name": "site", "version": VERSION}),
            "web/package-lock.json": json.dumps({
                "version": VERSION,
                "packages": {
                    "": {"version": VERSION},
                    "node_modules/site": {"version": "7.0.0"},
                },
            }),
            "bindings/node/package.json": json.dumps({"version": VERSION}),
            "bindings/python/pyproject.toml": f'[project]\nversion = "{VERSION}"',
        }

    def read(self, path, encoding):
        name = path.relative_to(self.root).as_posix()
        if name not in self.files:
            raise FileNotFoundError(str(path))
        return self.files[name]

    def run_check(self, expected_status):
        output = io.StringIO()
        reader = patch.object(Path, "read_text", autospec=True, side_effect=self.read)
        with reader, redirect_stdout(output), redirect_stderr(output):
            status = versions.main(self.root)
        report = output.getvalue()
        self.assertEqual(status, expected_status, report)
        self.assertNotIn(str(self.root), report)
        return report.splitlines()

    def test_lock_root_is_checked_separately_from_top_level_and_dependencies(self):
        lock = json.loads(self.files["web/package-lock.json"])
        lock["packages"][""]["version"] = "1.2.3"
        self.files["web/package-lock.json"] = json.dumps(lock)
        self.assertEqual(self.run_check(1), [
            'web/package-lock.json: packages[""].version: got "1.2.3", expected "1.2.3-rc.2"'
        ])

    def test_prerelease_inheritance_and_unrelated_packages(self):
        self.files["Cargo.lock"] += """
            [[package]]
            name = "viewer"
            version = "8.0.0"
            source = "git+https://example.invalid/repo"
            [[package]]
            name = "other"
            version = "4.0.0"
        """
        self.files["apps/view/Cargo.toml"] += """
            [build-dependencies]
            helper = { path = "../../engine", package = "rail" }
            vendor = { path = "../../vendor", version = "6" }
        """
        self.assertIn(VERSION, self.run_check(0)[0])

    def test_all_differences_are_sorted_and_use_the_workspace_version(self):
        view = "apps/view/Cargo.toml"
        self.files[view] = self.files[view].replace(VERSION, "1.2.3-rc.1")
        self.files["Cargo.lock"] = self.files["Cargo.lock"].replace(VERSION, "1.2.3", 1)
        self.files["bindings/node/package.json"] = '{"version":"1.2.4"}'
        self.files["bindings/python/pyproject.toml"] = '[project]\nversion = "1.2.3rc2"'
        self.files["web/package.json"] = '{"version":"1.2.4"}'
        lock = json.loads(self.files["web/package-lock.json"])
        lock["version"] = "1.2.4"
        self.files["web/package-lock.json"] = json.dumps(lock)
        expected = [
            'Cargo.lock: package["rail"].version: got "1.2.3"',
            'apps/view/Cargo.toml: dependencies.core.version: got "1.2.3-rc.1"',
            'apps/view/Cargo.toml: package.version: got "1.2.3-rc.1"',
            'bindings/node/package.json: version: got "1.2.4"',
            'bindings/python/pyproject.toml: project.version: got "1.2.3rc2"',
            'web/package-lock.json: version: got "1.2.4"',
            'web/package.json: version: got "1.2.4"',
        ]
        self.assertEqual(self.run_check(1), [f'{line}, expected "{VERSION}"' for line in expected])

    def test_same_name_registry_package_cannot_replace_a_local_lock_entry(self):
        self.files["Cargo.lock"] = f"""
            [[package]]
            name = "rail"
            version = "{VERSION}"
            source = "registry+https://example.invalid"
            [[package]]
            name = "viewer"
            version = "{VERSION}"
        """
        self.assertEqual(self.run_check(1), [
            f'Cargo.lock: package["rail"].version: got <missing>, expected "{VERSION}"'
        ])

    def test_check_path_versions_where_declared(self):
        self.files["Cargo.toml"] += """
            [workspace.dependencies]
            track = { path = "engine", version = "2", package = "rail" }
        """
        self.files["apps/view/Cargo.toml"] += """
            [target.unix.build-dependencies]
            rail = { path = "../../engine", version = "3" }
            [target.unix.dev-dependencies]
            track.workspace = true
        """
        self.assertEqual(self.run_check(1), [
            f'Cargo.toml: workspace.dependencies.track.version: got "2", expected "{VERSION}"',
            f'apps/view/Cargo.toml: target.unix.build-dependencies.rail.version: got "3", expected "{VERSION}"',
        ])

    def test_missing_and_invalid_fields(self):
        self.files["engine/Cargo.toml"] = '[package]\nname = "rail"'
        self.files["bindings/node/package.json"] = '{"version": 3}'
        self.files["bindings/python/pyproject.toml"] = '[tool]\nversion = "1"'
        self.files["web/package-lock.json"] = '{"packages":{"node_modules/site":{"version":"1"}}}'
        self.assertEqual(self.run_check(1), [
            f'bindings/node/package.json: version: got 3, expected "{VERSION}"',
            f'bindings/python/pyproject.toml: project.version: got <missing>, expected "{VERSION}"',
            f'engine/Cargo.toml: package.version: got <missing>, expected "{VERSION}"',
            f'web/package-lock.json: packages[""].version: got <missing>, expected "{VERSION}"',
            f'web/package-lock.json: version: got <missing>, expected "{VERSION}"',
        ])

    def test_bad_manifests_do_not_stop_other_checks_or_leak_paths(self):
        self.files["apps/view/Cargo.toml"] = "[package"
        self.files["Cargo.lock"] = "version = ["
        self.files["web/package.json"] = "{"
        del self.files["bindings/python/pyproject.toml"]
        self.assertEqual(self.run_check(1), [
            "Cargo.lock: invalid TOML",
            "apps/view/Cargo.toml: invalid TOML",
            "bindings/python/pyproject.toml: missing file",
            "web/package.json: invalid JSON",
        ])

    def test_missing_baseline_cannot_be_inferred_from_other_versions(self):
        self.files["Cargo.toml"] = self.files["Cargo.toml"].replace("version =", "some_key =")
        self.assertEqual(self.run_check(1), [
            "Cargo.toml: workspace.package.version: got <missing>, expected a non-empty version string"
        ])

    def test_inheritance_requires_boolean_true(self):
        self.files["engine/Cargo.toml"] = '[package]\nname = "rail"\nversion.workspace = false'
        self.assertEqual(self.run_check(1), [
            'engine/Cargo.toml: package.version.workspace: got false, expected true'
        ])

    def test_invalid_member_paths_do_not_reach_the_reader(self):
        members = json.dumps([str(self.root), "../outside", "bad\x00path", "engine"])
        self.files["Cargo.toml"] = self.files["Cargo.toml"].replace('["apps/view", "engine"]', members)
        lines = self.run_check(1)
        self.assertEqual(len(lines), 3)
        for index, line in enumerate(lines):
            self.assertIn(f"Cargo.toml: workspace.members[{index}]", line)

    def test_glob_members_and_exclusions(self):
        self.files["Cargo.toml"] = self.files["Cargo.toml"].replace(
            '["apps/view", "engine"]', '["apps/*", "engine"]\nexclude = ["apps/demo"]'
        )
        self.files["apps/view/Cargo.toml"] = '[package]\nname = "viewer"\nversion = "1"'
        matches = [self.root / "apps/view", self.root / "apps/demo"]
        with patch.object(Path, "glob", return_value=matches):
            self.assertEqual(self.run_check(1), [
                f'apps/view/Cargo.toml: package.version: got "1", expected "{VERSION}"'
            ])


if __name__ == "__main__":
    unittest.main()
