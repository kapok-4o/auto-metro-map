"""Check the source links and test selectors in docs/test-matrix.md offline.

Use '-' to check a copy on stdin. Never execute commands from Markdown.
"""

import re
import sys
from functools import lru_cache
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CRATE = Path("crates/auto-metro-map")
MATRIX = ROOT / "docs/test-matrix.md"
REFERENCE = re.compile(r"\[([^]]+)\]\(\.\./([\w./-]+)#L([1-9]\d*)\)<br>`([^`]+)`")
SECTIONS = {"Hard rules", "Soft measures", "Paper and station names",
            "Layout results and previews", "Determinism", "Water"}


@lru_cache(None)
def source(path):
    file = ROOT / path
    if path.is_absolute() or ".." in path.parts or ROOT not in file.resolve().parents or not file.is_file():
        raise ValueError(f"missing or invalid source: {path}")
    return file.read_text(encoding="utf-8").splitlines()


def rust_test(path, lines, index):
    """Read the test at the anchor, including its target and ignore attribute."""
    definition = re.fullmatch(r"\s*fn (\w+)\(\) \{", lines[index])
    if not definition or index < 1:
        raise ValueError("expected a Rust test definition")
    attribute = index - 1
    ignored = re.fullmatch(r'\s*#\[ignore(?: = "[^"]*")?\]', lines[attribute])
    if ignored:
        attribute -= 1
    if attribute < 0 or lines[attribute].strip() != "#[test]":
        raise ValueError("missing #[test] on the linked function")

    relative = path.relative_to(CRATE).with_suffix("")
    kind, *modules = relative.parts
    if kind == "tests":
        target = f"--test {modules.pop()}"
    elif kind == "examples":
        target = f"--example {modules.pop()}"
    elif kind == "src":
        target = "--lib"
        if modules == ["lib"]:
            modules = []
        # These two external test modules use #[path] in their parent.
        if modules in (["quality_tests"], ["grow_tests"]):
            modules = [modules[0].removesuffix("_tests"), "tests"]
    else:
        raise ValueError("unknown Cargo target")
    if lines[index].startswith(" "):
        # Inline tests in this crate live in one top-level module.
        module = next((line for line in reversed(lines[:index]) if line.startswith("mod ") and line.endswith(" {")), None)
        if not module:
            raise ValueError("cannot identify the inline test module")
        modules.append(module.split()[1])
    return target, "::".join([*modules, definition[1]]), bool(ignored)


def check_row(row):
    cells = [cell.strip() for cell in row.strip("|").split("|")]
    if not row.startswith("|") or not row.endswith("|") or len(cells) != 3 or not all(cells):
        raise ValueError("expected rule, run mode and test")
    rule, mode, reference = cells
    if mode == "Gap" and reference == "—":
        return False
    match = REFERENCE.fullmatch(reference)
    if not match:
        raise ValueError(f"invalid source link or command: {reference}")
    label, filename, number, command = match.groups()
    path = Path(filename)
    if path != Path("web/tests/wasm.mjs") and (CRATE not in path.parents or path.suffix != ".rs"):
        raise ValueError(f"unsupported test source: {filename}")
    lines = source(path)
    index = int(number) - 1
    if label != path.name or index >= len(lines):
        raise ValueError(f"invalid link: {label} at {path}#L{number}")
    if path == Path("web/tests/wasm.mjs"):
        name = rule.split("`")[1] if rule.startswith("`") else ""
        if name == "testExample":
            if not lines[index].startswith("function testExample(") or not any(
                "test(file, t => testExample(file, t))" in line for line in lines
            ):
                raise ValueError("missing testExample definition or registration")
        elif not name or not lines[index].startswith(f"test('{name}',"):
            raise ValueError(f"missing Node test: {name}")
        expected_mode = "Web"
        expected = "node --experimental-strip-types --test web/tests/wasm.mjs"
    else:
        target, name, ignored = rust_test(path, lines, index)
        expected_mode = "Example" if target.startswith("--example") else "Default"
        expected = "cargo test --locked"
        if ignored:
            expected_mode = "Ignored"
            expected += " --release"
            if name in ("rounding_boundary_quality", "svg::tests::route_colors_match_extended_inputs"):
                expected_mode = "Ignored + samples"
                expected = 'METRO_FIXTURES="$PWD/world" ' + expected
        expected += f" -p auto-metro-map {target} {name} -- --exact"
        if ignored:
            expected += " --ignored --nocapture"
    if mode != expected_mode or command != expected:
        raise ValueError(f"{path}#L{number}: got {mode} `{command}`, expected {expected_mode} `{expected}`")
    return True


def main(lines):
    quality = "\n".join(source(CRATE / "src/quality.rs"))
    body = quality.partition("pub fn hard_errors(")[2].partition(".into_iter()")[0]
    keys = set(re.findall(r'\("(\w+)", self\.\w+\)', body))
    covered = set()
    tested = set()
    section = ""
    errors = []
    count = 0
    for number, line in enumerate(lines, 1):
        row = line.strip()
        if row.startswith("## "):
            section = row[3:]
        if row in ("| Rule and evidence | Run | Source and command |", "|---|---|---|"):
            continue
        if not row.startswith("|") and not re.search(r"\.(rs|mjs)#L|<br>`cargo test", row):
            continue
        try:
            if not check_row(row):
                continue
            tested.add(section)
            count += 1
            if section == "Hard rules":
                key = re.match(r"\| `(\w+)`", row)
                if not key or key[1] not in keys:
                    raise ValueError("expected a Report::hard_errors key")
                covered.add(key[1])
        except ValueError as error:
            errors.append(f"test-matrix.md:{number}: {error}")
    if SECTIONS - tested:
        errors.append(f"sections without tests: {', '.join(sorted(SECTIONS - tested))}")
    if not keys or keys - covered:
        errors.append(f"check hard_errors coverage, missing: {', '.join(sorted(keys - covered))}")
    if errors:
        print(*errors, sep="\n", file=sys.stderr)
        return 1
    print(f"Checked {count} test references and {len(keys)} hard error keys.")
    return 0


if __name__ == "__main__":
    if sys.argv[1:] not in ([], ["-"]):
        sys.exit("usage: python3 tools/check_matrix.py [-]")
    sys.exit(main(sys.stdin if sys.argv[1:] else MATRIX.read_text(encoding="utf-8").splitlines()))
