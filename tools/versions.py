"""Compare project versions with workspace.package.version (Python 3.11+).

Run python3 -B tools/versions.py. Compare the complete strings, including
pre-release suffixes. A Cargo path dependency can omit its version.
"""

import json
import sys
import tomllib
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
MISSING = object()


def field(table, *keys):
    for key in keys:
        if not isinstance(table, dict):
            return MISSING
        table = table.get(key, MISSING)
    return table


def display(value):
    if value is MISSING:
        return "<missing>"
    if isinstance(value, (list, dict)):
        return "<array>" if isinstance(value, list) else "<table>"
    if isinstance(value, str) and Path(value).is_absolute():
        return "<absolute path>"
    return json.dumps(value, default=str)


class VersionCheck:
    def __init__(self, root):
        self.root = root.resolve()
        self.errors = []
        self.version = None

    def problem(self, file, key, actual, expected):
        self.errors.append(f"{file}: {key}: got {display(actual)}, expected {expected}")

    def local_path(self, path):
        try:
            resolved = path.resolve()
        except (OSError, RuntimeError, ValueError):
            return None
        return resolved if resolved.is_relative_to(self.root) else None

    def read(self, file):
        path = self.local_path(self.root / file)
        if path is None:
            self.errors.append(f"{file}: invalid path or path outside project")
            return None
        is_json = path.suffix == ".json"
        kind = "JSON" if is_json else "TOML"
        try:
            text = path.read_text(encoding="utf-8")
            doc = json.loads(text) if is_json else tomllib.loads(text)
        except FileNotFoundError:
            self.errors.append(f"{file}: missing file")
        except OSError:
            self.errors.append(f"{file}: cannot read file")
        except ValueError:
            self.errors.append(f"{file}: invalid {kind}")
        else:
            if isinstance(doc, dict):
                return doc
            self.problem(file, "document", doc, "an object")
        return None

    def compare(self, file, key, actual):
        if self.version is None:
            if not isinstance(actual, str) or not actual.strip():
                self.problem(file, key, actual, "a non-empty version string")
        elif actual != self.version:
            self.problem(file, key, actual, display(self.version))

    def workspace_paths(self, cargo, key):
        patterns = field(cargo, "workspace", key)
        if patterns is MISSING and (key == "exclude" or "package" in cargo):
            return set()
        if not isinstance(patterns, list):
            self.problem("Cargo.toml", f"workspace.{key}", patterns, "an array of paths")
            return set()
        dirs = set()
        for i, pattern in enumerate(patterns):
            label = f"workspace.{key}[{i}]"
            if (not isinstance(pattern, str) or not pattern or Path(pattern).is_absolute()
                    or ".." in Path(pattern).parts or "\0" in pattern):
                self.problem("Cargo.toml", label, pattern, "a relative path inside the project")
                continue
            paths = [self.root / pattern]
            if any(c in pattern for c in "*?["):
                try:
                    paths = list(self.root.glob(pattern))
                except (OSError, ValueError):
                    self.problem("Cargo.toml", label, pattern, "a valid glob")
                    continue
                if not paths and key == "members":
                    self.problem("Cargo.toml", label, pattern, "a matching member path")
            for path in paths:
                directory = self.local_path(path)
                if directory is None:
                    self.problem("Cargo.toml", label, pattern, "a path inside the project")
                else:
                    dirs.add(directory)
        return dirs

    def dependencies(self, file, doc, members):
        # Check workspace dependencies once, at their declaration. A renamed
        # dependency is still internal if its path leads to a member.
        tables = {"workspace.dependencies": field(doc, "workspace", "dependencies")}
        targets = doc.get("target", {})
        if not isinstance(targets, dict):
            self.problem(file, "target", targets, "a table")
            targets = {}
        for group in ("dependencies", "dev-dependencies", "build-dependencies"):
            tables[group] = field(doc, group)
            for target, spec in targets.items():
                tables[f"target.{target}.{group}"] = field(spec, group)

        for key, deps in tables.items():
            if deps is MISSING:
                continue
            if not isinstance(deps, dict):
                self.problem(file, key, deps, "a table")
                continue
            for alias, spec in deps.items():
                path = field(spec, "path")
                if not isinstance(path, str) or "version" not in spec:
                    continue
                if self.local_path((self.root / file).parent / path) in members:
                    self.compare(file, f"{key}.{alias}.version", spec["version"])

    def cargo_members(self, cargo):
        members = self.workspace_paths(cargo, "members") - self.workspace_paths(cargo, "exclude")
        if "package" in cargo:
            members.add(self.root)
        self.dependencies("Cargo.toml", cargo, members)
        names = set()
        for directory in members:
            file = (directory.relative_to(self.root) / "Cargo.toml").as_posix()
            doc = cargo if directory == self.root else self.read(file)
            if doc is None:
                continue
            name = field(doc, "package", "name")
            if not isinstance(name, str) or not name:
                self.problem(file, "package.name", name, "a package name")
            else:
                names.add(name)

            version = field(doc, "package", "version")
            if isinstance(version, dict):
                inherited = field(version, "workspace")
                if inherited is not True:
                    self.problem(file, "package.version.workspace", inherited, "true")
                version = self.version
            if version is not None:
                self.compare(file, "package.version", version)
            if directory != self.root:
                self.dependencies(file, doc, members)
        return names

    def cargo_lock(self, names):
        lock = self.read("Cargo.lock")
        if lock is None:
            return
        packages = field(lock, "package")
        if not isinstance(packages, list):
            self.problem("Cargo.lock", "package", packages, "an array of packages")
            return
        # Registry and git packages can have exactly the same name as a member.
        for name in names:
            key = f"package[{display(name)}]"
            local = [p for p in packages if field(p, "name") == name and "source" not in p]
            if len(local) > 1:
                self.problem("Cargo.lock", key, len(local), "one local package")
            if not local:
                self.compare("Cargo.lock", f"{key}.version", MISSING)
            for package in local:
                self.compare("Cargo.lock", f"{key}.version", field(package, "version"))

    def run(self):
        cargo = self.read("Cargo.toml")
        names = set()
        if cargo is not None:
            version = field(cargo, "workspace", "package", "version")
            self.compare("Cargo.toml", "workspace.package.version", version)
            if isinstance(version, str) and version.strip():
                self.version = version
            names = self.cargo_members(cargo)
        self.cargo_lock(names)

        for file, keys in (
            ("web/package.json", ("version",)),
            ("web/package-lock.json", ("version",)),
            ("bindings/node/package.json", ("version",)),
            ("bindings/python/pyproject.toml", ("project", "version")),
        ):
            doc = self.read(file)
            if doc is not None:
                self.compare(file, ".".join(keys), field(doc, *keys))
                if file == "web/package-lock.json":
                    self.compare(file, 'packages[""].version', field(doc, "packages", "", "version"))
        return sorted(self.errors)


def main(root=ROOT):
    check = VersionCheck(root)
    errors = check.run()
    if errors:
        print(*errors, sep="\n", file=sys.stderr)
        return 1
    print(f"Project versions match workspace.package.version {display(check.version)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
