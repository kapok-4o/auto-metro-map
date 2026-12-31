use auto_metro_map::{
    model::{MapLine, MapStation, Track},
    svg::{render, render_with, LegendPosition, RenderOptions, RenderOptionsWithLegend, Theme},
    Map, Style,
};
use std::process::{Command, Stdio};

fn network(style: Style) -> Map {
    let [a, b, c] = [[0., 0.], [4., 0.], [6., 2.]];
    Map {
        style,
        lines: vec![
            MapLine { id: "open".into(), short: "10".into(), color: "#1365a0".into(), ..MapLine::default() },
            MapLine { id: "new&2".into(), short: "2".into(), color: "#ffea00".into(), ..MapLine::default() },
            MapLine { id: "other".into(), short: "3".into(), color: "#090909".into(), ..MapLine::default() },
        ],
        stations: vec![
            MapStation { id: "West".into(), at: a, lines: vec![0, 1] },
            MapStation { id: "East".into(), at: c, lines: vec![1, 0] },
        ],
        tracks: vec![
            Track { points: vec![a, b], lines: vec![0, 1] },
            Track { points: vec![c, b], lines: vec![1, 0] },
            Track { points: vec![[0., 4.], [4., 4.], [4., 7.], [0., 7.], [0., 4.]], lines: vec![1, 0] },
            Track { points: vec![[0., 9.], [3., 9.], [3., 9.1], [6., 9.1]], lines: vec![2, 1, 0] },
            Track { points: vec![[0., 11.], [6., 11.]], lines: vec![2, 0] },
            Track { points: vec![[0., 13.], [6., 13.]], lines: vec![1] },
        ],
        ..Map::default()
    }
}

#[test]
fn construction_preserves_reversed_tracks_rings_and_tight_bends() {
    let options: RenderOptionsWithLegend = serde_json::from_str(r#"{"construction":["new&2"]}"#).unwrap();
    let mut cases = Vec::new();
    for style in [Style::Classic, Style::Transit] {
        let map = network(style);
        for theme in [Theme::light(), Theme::dark()] {
            let plain = render(&map, &theme);
            let changed = render_with(&map, &theme, &options);
            cases.push((plain, changed, style == Style::Transit, theme.background));
        }
    }
    let script = r##"
import json, sys
from collections import deque
from xml.etree import ElementTree as ET

def layer(root, name):
    return root.find(f"{{*}}g[@id='{name}']")

for original, svg, transit, paper in json.load(sys.stdin.buffer):
    plain, changed = map(ET.fromstring, (original, svg))
    for name in ["stations", "labels", "termini"]:
        assert ET.tostring(layer(plain, name)) == ET.tostring(layer(changed, name))
    before, after = (layer(root, "tracks") for root in (plain, changed))
    assert before.attrib == after.attrib
    def geometry(path):
        return path.get("data-line"), path.get("d"), path.get("stroke-width")
    assert list(map(geometry, before)) == list(map(geometry, after))

    # Reversed edges join first. The short straight squeezes three lanes.
    # Closed courses run last, here with the construction lane on the outside.
    bundles = [["open", "new&2"], ["other", "new&2", "open"], ["other", "open"], ["new&2"], ["new&2", "open"]]
    paths = deque(zip(before, after))
    for index, lines in enumerate(bundles):
        # Tight turns can have separate backing paths for their squeezed lanes.
        # Only a backing has no service ID and a butt cap in the solid original.
        count = 0
        while paths and not paths[0][0].get("data-line") and paths[0][0].get("stroke-linecap") == "butt":
            old, backing = paths.popleft()
            count += 1
            assert not backing.get("data-line") and not backing.get("stroke-dasharray")
            if "new&2" in lines:
                assert backing.get("stroke") in ("none", paper), "solid backing visible in gaps"
            else:
                assert old.attrib == backing.attrib
        assert bool(count) == (transit or len(lines) > 1)
        for line in lines:
            old, lane = paths.popleft()
            edge = None
            if not lane.get("data-line"):
                old_edge, edge = old, lane
                old, lane = paths.popleft()
                assert edge.get("d") == lane.get("d")
            assert lane.get("data-line") == line
            assert lane.get("d").endswith("Z") == (index == 4)
            if index in (0, 1, 4):
                assert "A" in lane.get("d")
            if line != "new&2":
                assert old.attrib == lane.attrib and not lane.get("stroke-dasharray")
                assert edge is None or old_edge.attrib == edge.attrib
                continue
            assert lane.get("stroke") == old.get("stroke")
            pattern = lane.get("stroke-dasharray")
            assert pattern and lane.get("stroke-linecap") == "butt"
            dash, gap = map(float, pattern.split())
            assert dash > 0 and gap > 0
            if transit and paper == "#ffffff":
                assert edge is not None
            if edge is not None:
                assert edge.get("stroke-dasharray") == pattern and edge.get("stroke-linecap") == "butt"
    assert not paths
    legend = layer(changed, "legend")
    samples = [p for p in legend.iter() if p.get("data-sample")]
    assert list(dict.fromkeys(p.get("data-sample") for p in samples)) == ["new&2", "other", "open"]
    for p in samples:
        assert bool(p.get("stroke-dasharray")) == (p.get("data-sample") == "new&2")
    assert [t.text for t in legend.iter("{http://www.w3.org/2000/svg}text")] == ["2", "3", "10"]
"##;
    let mut parser = Command::new("python3").args(["-I", "-c", script]).stdin(Stdio::piped()).spawn().unwrap();
    serde_json::to_writer(parser.stdin.take().unwrap(), &cases).unwrap();
    assert!(parser.wait().unwrap().success());
}

#[test]
fn empty_and_unknown_ids_preserve_every_byte() {
    for style in [Style::Classic, Style::Transit] {
        let map = network(style);
        for theme in [Theme::light(), Theme::dark()] {
            let original = render(&map, &theme);
            let empty = RenderOptions::default().with_construction(Vec::<String>::new());
            assert_eq!(render_with(&map, &theme, &empty), original);
            let unknown = empty.with_construction(["2", "NEW&2", "missing"]);
            assert_eq!(render_with(&map, &theme, &unknown), original);
        }
    }
}

#[test]
fn selection_composes_with_metadata_and_a_hidden_legend() {
    let map = network(Style::Classic);
    let theme = Theme::light();
    let options = RenderOptions { title: Some("Metro".into()), ..Default::default() };
    let first = options.clone().with_construction(["open", "new&2", "open"]).with_legend(LegendPosition::Hidden);
    let second = options.with_legend(LegendPosition::Hidden).with_construction(["new&2", "open"]);
    let svg = render_with(&map, &theme, &first);
    assert_eq!(svg, render_with(&map, &theme, &second));
    assert!(svg.contains("<title>Metro</title>"));
    assert!(!svg.contains(r#"id="legend""#));
    for path in svg.split("<path data-line=\"").skip(1) {
        let (id, attrs) = path.split_once('"').unwrap();
        assert_eq!(attrs.split_once("/>").unwrap().0.contains("stroke-dasharray"), id != "other");
    }
}
