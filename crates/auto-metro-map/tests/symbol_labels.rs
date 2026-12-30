use auto_metro_map::{
    graph::{self, Graph},
    model::{Label, Line, MapLine, MapStation, Station, Track},
    quality::measure_network,
    Map, Network,
};

fn fixture() -> (Network, Graph, Map) {
    let mut net = Network::default();
    let mut map = Map::default();
    for (id, name, rows) in [
        ("west", "!?.,", vec!["!?.,"]),
        ("east", "?!.,", vec!["?!.,"]),
        ("pier", ".,!?", vec![".,", "!?"]),
        ("bay", ",.  ?!", vec![",.", "?!"]),
        ("point", "!.?,", vec!["Lookout"]),
    ] {
        let i = net.stations.len() as f64;
        let mut station = Station { id: id.into(), name: name.into(), lon: i * 0.01, ..Station::default() };
        if id == "point" {
            station.names.insert("en".into(), "Lookout".into());
        }
        net.stations.push(station);
        let at = [i * 8., 0.];
        map.stations.push(MapStation { id: id.into(), at, lines: vec![0] });
        map.labels.push(Label {
            station: id.into(),
            at: [at[0], 1.],
            text: rows.into_iter().map(String::from).collect(),
            ..Label::default()
        });
    }
    let path = net.stations.iter().map(|s| s.id.clone()).collect();
    net.lines.push(Line { id: "L".into(), paths: vec![path], ..Line::default() });
    map.lines.push(MapLine { id: "L".into(), ..MapLine::default() });
    for pair in map.stations.windows(2) {
        map.tracks.push(Track { points: vec![pair[0].at, pair[1].at], lines: vec![0] });
    }
    let graph = graph::build(&net).unwrap();
    (net, graph, map)
}

fn check(net: &Network, graph: &Graph, map: &Map, expected: &[&str]) {
    let mut wrong = Vec::new();
    for station in &net.stations {
        let label = map.labels.iter().find(|l| l.station == station.id).unwrap();
        // The only breaks in this fixture replace either zero or two spaces.
        let spellings = [label.text.concat(), label.text.join("  ")];
        let mut names = std::iter::once(&station.name).chain(station.names.values());
        if !names.any(|name| spellings.contains(name)) {
            wrong.push(station.id.as_str());
        }
    }
    assert_eq!(wrong, expected, "{:?}", map.labels);

    let mut reordered = map.clone();
    reordered.labels.rotate_left(2);
    for drawing in [map, &reordered] {
        let report = measure_network(net, graph, drawing);
        assert_eq!(report.labelled, net.stations.len());
        assert_eq!(report.wrong_labels, wrong.len(), "wrong at {wrong:?}, labels: {:?}", drawing.labels);
    }
}

#[test]
fn punctuation_survives_line_breaks() {
    let (net, graph, mut map) = fixture();
    check(&net, &graph, &map, &[]);

    for (id, row, replacement) in [("pier", 1, "!"), ("east", 0, "？!.,"), ("bay", 0, ", ."), ("west", 0, "Lookout")] {
        let index = map.labels.iter().position(|l| l.station == id).unwrap();
        let original = std::mem::replace(&mut map.labels[index].text[row], replacement.into());
        check(&net, &graph, &map, &[id]);
        map.labels[index].text[row] = original;
        check(&net, &graph, &map, &[]);
    }
}

#[test]
fn swapping_same_symbols_in_different_orders_mislabels_both_stations() {
    let (net, graph, mut map) = fixture();
    let swap_text = |map: &mut Map| {
        let mut pair = map.labels.iter_mut().filter(|l| matches!(l.station.as_str(), "west" | "east"));
        let a = pair.next().unwrap();
        let b = pair.next().unwrap();
        std::mem::swap(&mut a.text, &mut b.text);
    };
    swap_text(&mut map);
    check(&net, &graph, &map, &["west", "east"]);
    swap_text(&mut map);
    check(&net, &graph, &map, &[]);
}
