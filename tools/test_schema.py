"""Check the network schema offline with python3 tools/test_schema.py.

Use an existing jsonschema >= 4.18 or prepare a project-local copy once with
python3 -m pip install --target target/schema-python "jsonschema>=4.18"
"""

import json
import sys
from copy import deepcopy
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.append(str(ROOT / "target/schema-python"))
try:
    from jsonschema import Draft202012Validator, SchemaError
    from referencing import Registry
except ImportError:
    raise SystemExit("Install jsonschema >= 4.18 before running the offline checks.")

SCHEMA = Path("docs/network.schema.json")
OMIT = object()

# Include both coordinate limits, an open ring and metadata on each object type.
SAMPLE = {
    "name": "Metro 🚇", "names": {"local": "地铁"}, "attribution": "Example", "extra": {},
    "stations": [
        {"id": "a", "name": "West", "names": {"en": "West"}, "lon": -180, "lat": -90, "extra": 1},
        {"id": "b", "name": "East", "lon": 180, "lat": 90},
    ],
    "lines": [
        {"id": "1", "name": "Ring", "short": "R", "color": "#Ab12cD", "mode": "tram",
         "paths": [["a", "b", "a"], [], ["a"]], "extra": [True]},
    ],
    "links": [["a", "b"]],
    "water": [
        {"kind": "river", "name": "River", "names": {"en": "River"}, "width_m": 0.5,
         "points": [[-180, -90], [180, 90]], "extra": "survey"},
        {"kind": "area", "name": "Lake", "names": {"en": "Lake"},
         "rings": [[[0, 0], [1, 0], [0, 1]]], "extra": None},
    ],
}


def read_json(path):
    try:
        return json.loads((ROOT / path).read_text(encoding="utf-8-sig"))
    except OSError as error:
        raise SystemExit(f"{path}: {error.strerror}")
    except json.JSONDecodeError as error:
        raise SystemExit(f"{path}:{error.lineno}:{error.colno}: {error.msg}")


def invalid_fields():
    """Each row changes a single field of SAMPLE, one bad value at a time."""
    yield (), [], None
    for key in ("stations", "lines", "links", "water"):
        yield (key,), None, {}
        yield (key, 0), None
    yield ("stations",), OMIT
    yield ("lines",), OMIT
    yield ("attribution",), False, "\x00"
    yield ("data_date",), False, "\x00"
    for parent in ((), ("stations", 0), ("lines", 0), ("water", 0), ("water", 1)):
        yield (*parent, "name"), *((OMIT,) if parent else ()), 1, "\ud800", "\ufffe"
        if parent != ("lines", 0):
            yield (*parent, "names"), [], None, {"\x01": "bad key"}
            yield (*parent, "names", "en"), 1, "\x00"
    for path in (("stations", 0, "id"), ("lines", 0, "id")):
        yield path, OMIT, 1, "", " \t\n", "\u3000\ufeff", "a\x00"
    yield ("stations", 0, "lon"), OMIT, "0", -180.1, 180.1
    yield ("stations", 0, "lat"), OMIT, True, -90.1, 90.1
    yield ("lines", 0, "short"), None, "\uffff"
    yield ("lines", 0, "color"), OMIT, 1, "#abc", "123456", "#12345g", "#12345678", "#123456\n"
    yield ("lines", 0, "mode"), None, "bus", "Metro"
    yield ("lines", 0, "paths"), OMIT, "a"
    yield ("lines", 0, "paths", 0), "a"
    yield ("lines", 0, "paths", 0, 1), 1, " "
    yield ("links", 0), ["a"], ["a", "b", "a"]
    yield ("links", 0, 0), 1, ""
    yield ("links", 0, 1), None, " "
    for index in (0, 1):
        yield ("water", index, "kind"), OMIT, "sea"
    yield ("water", 0, "width_m"), None, "1", 0, -1
    yield ("water", 0, "points"), OMIT, {}, [[0, 0]]
    yield ("water", 1, "rings"), OMIT, {}, []
    yield ("water", 1, "rings", 0), {}, [[0, 0], [1, 1]]
    for point in (("water", 0, "points", 1), ("water", 1, "rings", 0, 2)):
        yield point, {}, [0], [0, 0, 0]
        yield (*point, 0), None, -181, 181
        yield (*point, 1), "1", -91, 91


def changed_network(path, value):
    if not path:
        return value
    network = deepcopy(SAMPLE)
    parent = network
    for key in path[:-1]:
        parent = parent[key]
    if value is OMIT:
        del parent[path[-1]]
    else:
        parent[path[-1]] = value
    return network


def check_rejections(validator):
    count = 0
    for path, *values in invalid_fields():
        for value in values:
            errors = list(validator.iter_errors(changed_network(path, value)))
            # A missing property is reported on the object that requires it.
            expected = path[:-1] if value is OMIT else path
            paths = {tuple(e.absolute_path) for e in errors}
            if paths != {expected} or (value is OMIT and len(errors) != 1):
                field = "$" + "".join(f"[{k}]" if isinstance(k, int) else f".{k}" for k in path)
                bad = "missing" if value is OMIT else ascii(value)
                got = ", ".join(f"{e.json_path} {e.message}" for e in errors) or "accepted"
                raise SystemExit(f"{field} ({bad}): expected an error here, got {got}")
            count += 1
    return count


def check_valid(validator, source, data):
    for error in validator.iter_errors(data):
        raise SystemExit(f"{source} {error.json_path}: {error.message}")


def main():
    schema = read_json(SCHEMA)
    if not isinstance(schema, dict) or schema.get("$schema") != "https://json-schema.org/draft/2020-12/schema":
        raise SystemExit(f"{SCHEMA}: expected JSON Schema draft 2020-12 at $schema")

    try:
        Draft202012Validator.check_schema(schema)
    except SchemaError as error:
        raise SystemExit(f"{SCHEMA} {error.json_path}: {error.message}")
    # An empty registry has no network retriever. All schema references are local.
    validator = Draft202012Validator(schema, registry=Registry())
    examples = sorted(p.relative_to(ROOT) for p in (ROOT / "examples").glob("*.json"))
    if not examples:
        raise SystemExit("examples/*.json: no networks found")
    for path in examples:
        check_valid(validator, path, read_json(path))
    check_valid(validator, "sample", SAMPLE)
    optional = deepcopy(SAMPLE)
    del optional["name"]
    optional["data_date"] = "2026-09-18"
    del optional["water"][0]["width_m"]
    for mode in ("metro", "rail", "tram", "monorail"):
        optional["lines"][0]["mode"] = mode
        check_valid(validator, mode, optional)
    count = check_rejections(validator)
    print(f"{SCHEMA}: valid draft 2020-12, {len(examples)} examples passed, {count} invalid inputs rejected")


if __name__ == "__main__":
    main()
