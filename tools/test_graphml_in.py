"""Offline checks for the GraphML importer. Run python3 -B tools/test_graphml_in.py."""

import json
import subprocess
import sys
import unittest
import xml.etree.ElementTree as ET


STATIONS = [
    {"id": "A", "name": "西站", "lon": 120.1, "lat": 30},
    {"id": "B", "name": "中心", "lon": 120.2, "lat": 30},
    {"id": "C", "name": "东站", "lon": 120.3, "lat": 30},
    {"id": "D", "name": "北站", "lon": 120.2, "lat": 30.1},
]


def edge(eid, source, target, seq, line="R", path="main", color="#aB1234", name=None):
    title = f'<data key="k4">{name}</data>' if name is not None else ""
    return f"""<edge id="{eid}" source="{source}" target="{target}">
      <data key="k5">{line}</data><data key="k6">{color}</data>{title}
      <data key="k7">{path}</data><data key="k8">{seq}</data>
    </edge>"""


def graph(*edges, stations=STATIONS):
    nodes = "".join(f"""<node id="{s['id']}">
      <data key="k1">{s['name']}</data>
      <data key="k2">{s['lon']}</data><data key="k3">{s['lat']}</data>
    </node>""" for s in stations)
    return f"""<graphml xmlns="http://graphml.graphdrawing.org/xmlns">
      <key id="k1" for="node" attr.name="name" attr.type="string"/>
      <key id="k2" for="node" attr.name="lon" attr.type="double"/>
      <key id="k3" for="node" attr.name="lat" attr.type="double"/>
      <key id="k4" for="edge" attr.name="line_name" attr.type="string"/>
      <key id="k5" for="edge" attr.name="line_id" attr.type="string"/>
      <key id="k6" for="edge" attr.name="color" attr.type="string"/>
      <key id="k7" for="edge" attr.name="path_id" attr.type="string"/>
      <key id="k8" for="edge" attr.name="seq" attr.type="int"/>
      <graph id="city" edgedefault="directed">{nodes}{''.join(edges)}</graph>
    </graphml>"""


def run_import(xml):
    return subprocess.run(
        [sys.executable, "-B", "tools/graphml_in.py", "-", "--name", "试验线网"],
        input=xml, capture_output=True, encoding="utf-8")


class GraphMLTest(unittest.TestCase):
    def imported(self, xml):
        result = run_import(xml)
        self.assertEqual(result.returncode, 0, result.stderr)
        check = subprocess.run(
            ["node", "--experimental-strip-types", "--input-type=module", "-e", """
                import {readFileSync} from 'node:fs'
                import {parseNetwork} from './web/src/network.ts'
                console.log(JSON.stringify(parseNetwork(readFileSync(0, 'utf8'))))
            """], input=result.stdout, capture_output=True, encoding="utf-8")
        self.assertEqual(check.returncode, 0, check.stderr)
        return json.loads(check.stdout)

    def rejected(self, xml, *messages):
        result = run_import(xml)
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(result.stdout, "")
        self.assertNotIn("Traceback", result.stderr)
        for message in messages:
            self.assertIn(message, result.stderr)

    def test_unordered_branches_shared_track_and_parallel_loop(self):
        xml = graph(
            edge("east", "B", "C", 10, name="红线"),
            edge("close", "C", "A", 20, line="L", color="#112233"),
            edge("north", "B", "D", 10, path="north", name="红线"),
            edge("loop1", "A", "B", 2, line="L", color="#112233"),
            edge("trunk1", "A", "B", 2, name="红线"),
            edge("loop2", "B", "C", 10, line="L", color="#112233"),
            edge("trunk2", "A", "B", 2, path="north", name="红线"))
        network = self.imported(xml)
        self.assertEqual(network["name"], "试验线网")
        self.assertEqual(network["stations"], STATIONS)
        self.assertEqual(network["lines"], [
            {"id": "L", "name": "L", "color": "#112233", "paths": [["A", "B", "C", "A"]]},
            {"id": "R", "name": "红线", "color": "#aB1234",
             "paths": [["A", "B", "C"], ["A", "B", "D"]]},
        ])

    def test_reassigned_keys_and_namespace_prefix(self):
        root = ET.fromstring(graph(edge("second", "B", "C", 1),
                                   edge("first", "A", "B", -1, name="红线"),
                                   stations=STATIONS[:3]))
        # Change both the key IDs and the order of their declarations.
        keys = list(root)[:-1]
        ids = {key.get("id"): f"d{i}" for i, key in enumerate(keys)}
        for key in keys:
            key.set("id", ids[key.get("id")])
        root[:-1] = reversed(keys)
        for data in root.iterfind(".//*[@key]"):
            data.set("key", ids[data.get("key")])
        network = self.imported(ET.tostring(root, encoding="unicode"))
        self.assertEqual(network["stations"], STATIONS[:3])
        self.assertEqual(network["lines"], [
            {"id": "R", "name": "红线", "color": "#aB1234", "paths": [["A", "B", "C"]]},
        ])

    def test_csv_field_names_and_explicit_direction(self):
        segment = edge("ride", "A", "B", 0, line="01", name="一号线")
        xml = graph(segment.replace("<edge ", '<edge directed="true" '), stations=STATIONS[:2])
        xml = xml.replace('edgedefault="directed"', 'edgedefault="undirected"')
        for field, alias in (("line_id", "line"), ("path_id", "path"), ("line_name", "name")):
            xml = xml.replace(f'attr.name="{field}"', f'attr.name="{alias}"')
        self.assertEqual(self.imported(xml)["lines"], [
            {"id": "01", "name": "一号线", "color": "#aB1234", "paths": [["A", "B"]]},
        ])

    def test_help_example_is_importable(self):
        help_text = subprocess.check_output(
            [sys.executable, "-B", "tools/graphml_in.py", "--help"], encoding="utf-8")
        start = help_text.index("<graphml ")
        end = help_text.index("</graphml>") + len("</graphml>")
        network = self.imported(help_text[start:end])
        self.assertEqual(network["lines"][0]["paths"], [["A", "B"]])
        self.assertEqual([s["name"] for s in network["stations"]], ["西站", "东站"])

    def test_duplicate_or_non_integer_seq_and_broken_chain(self):
        first = edge("inbound", "A", "B", 2)
        self.rejected(graph(first, edge("again", "B", "C", "02")),
                      "again", "inbound", "duplicate seq", "main")
        for seq in ("2.5", "1_2", ""):
            self.rejected(graph(first, edge("invalid", "B", "C", seq)), "invalid", "seq")
        self.rejected(graph(edge("reversed", "C", "B", 10), first),
                      "inbound", "target 'B'", "reversed", "source 'C'", "main")

    def test_dangling_endpoints_and_undirected_edges(self):
        first = edge("first", "A", "B", 1)
        self.rejected(graph(first, edge("bad", "B", "ghost", 2)), "bad", "target", "ghost")
        self.rejected(graph(first, edge("bad", "ghost", "C", 2)), "bad", "source", "ghost")
        self.rejected(graph(first).replace('edgedefault="directed"', 'edgedefault="undirected"'),
                      "first", "undirected")
        for flag in ("false", "0"):
            second = edge("second", "B", "C", 2).replace("<edge ", f'<edge directed="{flag}" ')
            self.rejected(graph(first, second), "second", "directed")
        self.rejected(graph(first.replace('id="first"', 'directed="false"')), "edge[0]", "directed")

    def test_bad_coordinates_identify_node_and_field(self):
        for field, value in (("lon", 180.1), ("lat", -91), ("lat", "NaN"),
                             ("lon", "-Inf"), ("lon", "12_0"), ("lat", "north"),
                             ("lat", "3<other/>0")):
            with self.subTest(field=field, value=value):
                nodes = [STATIONS[0], {**STATIONS[1], field: value}]
                self.rejected(graph(edge("first", "A", "B", 1), stations=nodes), "node 'B'", field)

    def test_invalid_data_does_not_emit_a_partial_network(self):
        first = edge("first", "A", "B", 1, name="红线")
        for field, value in (("color", "#abc"), ("color", "#112233"), ("name", "蓝线"),
                             ("path", " "), ("line", "")):
            with self.subTest(field=field, value=value):
                bad = edge("last", "B", "C", 2, **{field: value})
                self.rejected(graph(first, bad), "last", field)
        self.rejected(graph(first, stations=STATIONS + [STATIONS[0]]), "duplicate", "'A'")
        self.rejected(graph(first).replace('key="k3"', 'key="unknown"'), "node 'A'", "unknown")
        self.rejected(graph(first).replace('id="k6" for="edge"', 'id="k6" for="node"'),
                      "first", "k6")
        self.rejected(graph(edge("stay", "A", "A", 1)), "city", "distinct")
        self.rejected(graph(first)[:-1], "line")


if __name__ == "__main__":
    unittest.main()
