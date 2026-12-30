"""Convert one directed GraphML graph to network JSON on stdout.

  python3 tools/graphml_in.py city.graphml --name "City Metro" > city.json

<graphml xmlns="http://graphml.graphdrawing.org/xmlns">
  <key id="n" for="node" attr.name="name" attr.type="string"/>
  <key id="x" for="node" attr.name="lon" attr.type="double"/>
  <key id="y" for="node" attr.name="lat" attr.type="double"/>
  <key id="l" for="edge" attr.name="line_id" attr.type="string"/>
  <key id="c" for="edge" attr.name="color" attr.type="string"/>
  <key id="p" for="edge" attr.name="path_id" attr.type="string"/>
  <key id="s" for="edge" attr.name="seq" attr.type="int"/>
  <graph id="city" edgedefault="directed">
    <node id="A">
      <data key="n">西站</data><data key="x">120.1</data><data key="y">30</data>
    </node>
    <node id="B">
      <data key="n">东站</data><data key="x">120.2</data><data key="y">30</data>
    </node>
    <edge id="e1" source="A" target="B">
      <data key="l">R</data><data key="c">#d7263d</data>
      <data key="p">main</data><data key="s">1</data>
    </edge>
  </graph>
</graphml>

Key IDs are arbitrary. Use attr.name as above and optionally line_name
(defaults to line_id). The CSV edge names line, path and name also work.
Use degrees for lon and lat. Within each (line_id, path_id), seq must be
a unique integer. Consecutive edges in seq order must join target to source.
Give each branch its own path_id and repeat shared edges for each path.
To close a loop, end the last edge at the first station.
"""

import argparse
import json
import re
import sys
import xml.etree.ElementTree as ET


NS = "{http://graphml.graphdrawing.org/xmlns}"
EDGE_NAMES = {"line": "line_id", "path": "path_id", "name": "line_name"}


def read_keys(root):
    keys = {}
    for i, key in enumerate(root.findall(NS + "key")):
        kid = key.get("id")
        if not kid or kid in keys:
            raise ValueError(f"key[{i}]: missing or duplicate id {kid!r}")
        keys[kid] = (key.get("for", "all"), key.get("attr.name"))
    return keys


def fields(element, keys, kind, at, required):
    values = {}
    for data in element.findall(NS + "data"):
        kid = data.get("key")
        if kid not in keys:
            raise ValueError(f"{at}: unknown data key {kid!r}")
        scope, name = keys[kid]
        if scope not in (kind, "all"):
            raise ValueError(f"{at}: key {kid!r} is for {scope}")
        if kind == "edge":
            name = EDGE_NAMES.get(name, name)
        if name not in required and not (kind == "edge" and name == "line_name"):
            continue
        if name in values:
            raise ValueError(f"{at}: duplicate {name}")
        if len(data):
            raise ValueError(f"{at}: expected plain text for {name}")
        values[name] = (data.text or "").strip()
    for name in required:
        if not values.get(name, "").replace("\ufeff", "").strip():
            raise ValueError(f"{at}: missing {name}")
    return values


def number(values, field, convert, at):
    raw = values[field]
    try:
        if "_" in raw or not raw.isascii():
            raise ValueError
        return convert(raw)
    except ValueError:
        raise ValueError(f"{at}: invalid {field} {raw!r}") from None


def read_stations(graph, keys):
    stations = {}
    for i, node in enumerate(graph.findall(NS + "node")):
        sid = node.get("id", "")
        if not sid.replace("\ufeff", "").strip() or sid in stations:
            raise ValueError(f"node[{i}]: missing or duplicate id {sid!r}")
        at = f"node {sid!r}"
        data = fields(node, keys, "node", at, ("name", "lon", "lat"))
        for field, limit in (("lon", 180), ("lat", 90)):
            value = number(data, field, float, at)
            if not -limit <= value <= limit:
                raise ValueError(f"{at}: {field} must be between {-limit} and {limit} degrees")
            data[field] = value
        stations[sid] = {"id": sid, **data}
    return stations


def join_path(lid, pid, segments):
    ordered = iter(sorted(segments, key=lambda segment: segment[0]))
    previous_seq, start, end, previous_edge = next(ordered)
    stops = [start, end]
    for seq, source, target, at in ordered:
        if seq == previous_seq:
            raise ValueError(f"{at}: duplicate seq {seq} from {previous_edge} "
                             f"on line {lid!r}, path {pid!r}")
        if stops[-1] != source:
            raise ValueError(f"line {lid!r}, path {pid!r}: {previous_edge} target {stops[-1]!r} "
                             f"does not match {at} source {source!r}")
        stops.append(target)
        previous_seq, previous_edge = seq, at
    return stops


def read_lines(graph, keys, stations):
    lines, paths = {}, {}
    default = graph.get("edgedefault")
    if default not in ("directed", "undirected"):
        raise ValueError(f"graph {graph.get('id')!r}: invalid or missing edgedefault")
    directed = "true" if default == "directed" else "false"
    has_track = False
    for i, edge in enumerate(graph.findall(NS + "edge")):
        at = f"edge {edge.get('id')!r}" if edge.get("id") else f"edge[{i}]"
        flag = edge.get("directed", directed)
        if flag not in ("true", "1"):
            raise ValueError(f"{at}: expected a directed edge, got directed={flag!r} "
                             f"(graph edgedefault={default})")
        for endpoint in ("source", "target"):
            if edge.get(endpoint) not in stations:
                raise ValueError(f"{at}: unknown {endpoint} {edge.get(endpoint)!r}")
        source, target = edge.get("source"), edge.get("target")
        if source != target:
            has_track = True
        data = fields(edge, keys, "edge", at, ("line_id", "path_id", "color", "seq"))
        lid, pid, color = data["line_id"], data["path_id"], data["color"]
        if not re.fullmatch(r"#[0-9a-fA-F]{6}", color):
            raise ValueError(f"{at}: expected color #RRGGBB")
        line = lines.setdefault(lid, {"id": lid, "color": color, "paths": []})
        if line["color"] != color:
            raise ValueError(f"{at}: conflicting color for line {lid!r}")
        name = data.get("line_name")
        if name:
            if "name" in line and line["name"] != name:
                raise ValueError(f"{at}: conflicting line_name for line {lid!r}")
            line["name"] = name
        seq = number(data, "seq", int, at)
        paths.setdefault((lid, pid), []).append((seq, source, target, at))

    for (lid, pid), segments in sorted(paths.items()):
        lines[lid]["paths"].append(join_path(lid, pid, segments))
    if not has_track:
        raise ValueError(f"graph {graph.get('id')!r}: expected an edge joining two distinct stations")
    for lid, line in lines.items():
        line.setdefault("name", lid)
    return [lines[lid] for lid in sorted(lines)]


def from_graphml(root, name):
    if root.tag != NS + "graphml":
        raise ValueError("expected graphml in the GraphML namespace")
    graphs = root.findall(NS + "graph")
    if len(graphs) != 1 or graphs[0].find(".//" + NS + "graph") is not None:
        raise ValueError("expected exactly one graph without nested graphs")
    graph = graphs[0]
    keys = read_keys(root)
    stations = read_stations(graph, keys)
    lines = read_lines(graph, keys, stations)
    return {"name": name, "stations": [stations[sid] for sid in sorted(stations)], "lines": lines}


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("file", help="GraphML file, or - for stdin")
    parser.add_argument("--name", required=True, help="network name")
    args = parser.parse_args()
    try:
        if re.search(r"[\x00-\x08\x0b\x0c\x0e-\x1f\ud800-\udfff\ufffe\uffff]", args.name):
            raise ValueError("--name: invalid character")
        root = ET.parse(sys.stdin.buffer if args.file == "-" else args.file).getroot()
        network = from_graphml(root, args.name)
    except (OSError, ValueError, LookupError, ET.ParseError) as error:
        parser.error(str(error))
    print(json.dumps(network, ensure_ascii=False, allow_nan=False, indent=2))


if __name__ == "__main__":
    main()
