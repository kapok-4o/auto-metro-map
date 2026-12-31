use auto_metro_map::{
    model::{Anchor, Label, MapLine, MapStation, Track},
    svg::{render, Theme},
    water::{Geometry, Water},
    Continuation, Map, Style,
};
use serde_json::{json, Value};
use std::{
    io::Write,
    process::{Command, Stdio},
};

// A long straight gives both styles room for a route marker. Leave one
// terminus free for a badge and put a continuation at the other.
fn fixture(style: Style, mut text: impl FnMut(&'static str) -> String) -> (Map, String) {
    let start = text("station.id");
    let end = text("end.id");
    let map = Map {
        style,
        name: text("map.name"),
        attribution: text("attribution"),
        lines: vec![MapLine {
            id: text("line.id"),
            short: text("line.short"),
            name: text("line.name"),
            color: "#3878a4".into(),
            ..MapLine::default()
        }],
        stations: vec![
            MapStation { id: start.clone(), at: [0., 0.], lines: vec![0] },
            MapStation { id: end.clone(), at: [30., 0.], lines: vec![0] },
        ],
        tracks: vec![Track { points: vec![[0., 0.], [30., 0.]], lines: vec![0] }],
        labels: vec![
            Label { station: start, at: [0., -4.], text: vec![text("label")], ..Label::default() },
            Label {
                station: end.clone(),
                at: [30., 4.],
                anchor: Anchor::End,
                text: vec![text("local"), text("translation")],
                bilingual: true,
                ..Label::default()
            },
        ],
        continuations: vec![Continuation {
            station: end,
            line: 0,
            toward: text("toward"),
            text: text("arrow"),
            shaft: [[30.3, 0.], [31., 0.]],
            at: [32., -2.],
        }],
        water: vec![Water {
            name: text("river"),
            names: Default::default(),
            geometry: Geometry::River { points: vec![[0., 2.], [30., 2.]], width_m: None },
        }],
        ..Map::default()
    };
    (map, text("font"))
}

fn samples(mut seed: u32) -> Vec<String> {
    let mut parts = [
        "&amp;&lt;&gt;",
        "&apos;&quot;",
        "&#65;&#x41;",
        "&unknown;",
        "<probe/>",
        "]]>&",
        "\" extra=\"' ",
        "\t\n\rX\r\n",
        "\u{fffe}\u{ffff}\u{fffd}",
        "站e\u{301}👩‍🚀🚇",
        "\u{7f}\u{85}\u{d7ff}\u{e000}\u{10000}\u{10ffff}",
        "&amp;lt;",
    ];
    for i in (1..parts.len()).rev() {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        parts.swap(i, seed as usize % (i + 1));
    }
    // Keep each credit on one line so legitimate wrapping cannot change the tree.
    let controls: String = ('\0'..='\u{1f}').collect();
    let supplementary = char::from_u32(0x10000 + (seed >> 12)).unwrap();
    let mut values = vec![format!("A{controls}{supplementary}Z")];
    values.extend(parts.chunks(3).map(|group| format!("A{}Z", group.concat())));
    values
}

// Compare the entire tree (including comments, text nodes and attribute
// names) with a clean render. Check the values independently of that render.
const CHECK: &str = r#"
import json, sys
from xml.dom import minidom

def read(svg):
    values = {}
    def visit(node, layer):
        names = sorted(node.attributes.keys()) if node.attributes else []
        if node.nodeType == node.ELEMENT_NODE:
            layer = node.getAttribute("id") or layer
            for name in names:
                if name.startswith("data-") or name == "font-family":
                    values.setdefault((layer, name), []).append(node.getAttribute(name))
        if node.nodeType == node.TEXT_NODE:
            values.setdefault((layer, node.parentNode.tagName), []).append(node.data)
        return node.nodeName, names, [visit(child, layer) for child in node.childNodes]

    with minidom.parseString(svg) as doc:
        return visit(doc, "svg"), values

def normalized(value, attribute):
    # XML 1.0 Char, end-of-line handling, then CDATA attribute normalization.
    def legal(c):
        return c in "\t\n\r" or 0x20 <= ord(c) <= 0xd7ff or 0xe000 <= ord(c) <= 0xfffd or ord(c) >= 0x10000
    value = "".join(c if legal(c) else "\ufffd" for c in value)
    value = value.replace("\r\n", "\n").replace("\r", "\n")
    return value.replace("\t", " ").replace("\n", " ") if attribute else value

def check(case, control, transit):
    shape, values = read(case["svg"])
    assert shape == control, "unexpected node or attribute"
    fields = {
        ("svg", "font-family"): ["font"],
        ("stations", "data-station"): ["station.id", "end.id"],
        ("tracks", "data-line"): ["line.id"],
        ("labels", "text"): ["label"],
        ("labels", "tspan"): ["local", "translation"],
        ("continuations", "data-toward"): ["toward"],
        ("continuations", "text"): ["arrow"],
        ("water", "text"): ["river"],
        ("termini", "text"): ["line.short"],
        ("map-header", "text"): ["map.name"],
        ("legend", "text"): ["line.short", "line.name", "attribution"],
    }
    if transit:
        for layer in ["termini", "legend"]:
            fields[layer, "data-badge"] = ["line.id"]
    fields["wayfinding", "data-badge"] = ["line.id"]
    fields["wayfinding", "data-route"] = ["line.id"]
    fields["wayfinding", "text"] = ["line.short"]

    assert values.keys() == fields.keys(), values.keys() ^ fields.keys()
    for key, names in fields.items():
        attribute = key[1] not in ("text", "tspan")
        expected = [normalized(case["value"] if name == case["field"] else name, attribute) for name in names]
        assert values[key] == expected, (key, values[key], expected)

for batch in json.load(sys.stdin.buffer):
    control, _ = read(batch["control"])
    for case in batch["cases"]:
        try:
            check(case, control, batch["transit"])
        except Exception as error:
            sys.exit(f'{case["context"]}: {error}')
"#;

fn check_xml(batches: &[Value]) {
    let input = serde_json::to_vec(batches).unwrap();
    let mut child = Command::new("python3")
        .args(["-I", "-c", CHECK])
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("python3 is required to parse SVG");
    child.stdin.take().unwrap().write_all(&input).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
}

fn render_case(style: Style, theme: &Theme, field: &str, value: &str, context: &str) -> Value {
    let (map, font) = fixture(style, |name| if name == field { value.to_owned() } else { name.to_owned() });
    let theme = Theme { font, ..theme.clone() };
    let before = serde_json::to_vec(&map).unwrap();
    let svg = render(&map, &theme);
    assert!(svg == render(&map, &theme), "{context}: SVG changed on repeat");
    assert!(before == serde_json::to_vec(&map).unwrap(), "{context}: input map changed");

    // The legend lays out the credit as words before XML escaping.
    let expected = if field == "attribution" { value.split_whitespace().collect::<Vec<_>>().join(" ") } else { value.to_owned() };
    json!({ "context": context, "field": field, "value": expected, "svg": svg })
}

#[test]
fn svg_xml_round_trip() {
    let mut batches = Vec::new();
    for style in [Style::Classic, Style::Transit] {
        let mut fields = Vec::new();
        let (plain, font) = fixture(style, |name| {
            fields.push(name);
            name.to_owned()
        });
        for (mode, mut theme) in [("light", Theme::light()), ("dark", Theme::dark())] {
            theme.font.clone_from(&font);
            let control = render(&plain, &theme);
            let mut cases = Vec::new();
            for seed in [5, 1701, 0xace5_0001] {
                for (index, value) in samples(seed).into_iter().enumerate() {
                    for &field in &fields {
                        let context = format!("seed={seed} field={field} sample={index} {style:?} {mode}");
                        cases.push(render_case(style, &theme, field, &value, &context));
                    }
                }
            }
            batches.push(json!({ "transit": style == Style::Transit, "control": control, "cases": cases }));
        }
    }
    check_xml(&batches);
}
