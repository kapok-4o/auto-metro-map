use auto_metro_map::{
    graph::{self, Graph},
    label,
    model::{Label, MapLine, MapStation, Track},
    order, quality,
    route::Routed,
    Map, Network, Options,
};
use serde_json::json;

const HARBOUR: &str = "مَحَطَّة  الميناء Cafe\u{301}\u{2003}  תַּחֲנַת  הַנָּמֵל 港口";

fn network() -> Network {
    // Station order differs from travel order, including the two namesakes.
    serde_json::from_value(json!({
        "name": "Bay",
        "stations": [
            {"id":"east", "name":"Central", "lon":0.03, "lat":0., "names":{"ar":"المركز الشرقي", "he":"מרכז מזרח"}},
            {"id":"park", "name":"גן  公園", "lon":0., "lat":0., "names":{"ar":" \t\u{2003}", "he":"הַגַּן", "":"Park"}},
            {"id":"pier", "name":"Pier", "lon":0.02, "lat":0., "names":{"ar":HARBOUR}},
            {"id":"west", "name":"Central", "lon":0.01, "lat":0., "names":{"ar":"المركز الغربي", "he":"מרכז מערב"}},
            {"id":"hill", "name":"Cafe\u{301}  山", "lon":0.04, "lat":0.}
        ],
        "lines": [
            {"id":"A", "name":"A", "color":"#0077aa", "paths":[["park","west","pier","east","hill"]]}
        ]
    }))
    .unwrap()
}

fn place(net: &Network, graph: &Graph, options: &Options) -> Map {
    // Leave room for every station, with the long harbour name spanning two rows.
    let at: Vec<_> = (0..graph.nodes.len()).map(|i| [8. * i as f64, 0.]).collect();
    let paths = graph.edges.iter().map(|edge| edge.ends.map(|n| at[n]).to_vec()).collect();
    let routed = Routed { at, paths };
    let order = order::bundle(graph, &routed);
    let labels = label::place(net, graph, &routed, &order, options);
    let stations = graph
        .nodes
        .iter()
        .zip(routed.at)
        .map(|(node, at)| MapStation { id: net.stations[node.station.unwrap()].id.clone(), at, lines: node.lines.clone() })
        .collect();
    let tracks = routed.paths.into_iter().zip(order).map(|(points, lines)| Track { points, lines }).collect();
    let lines = vec![MapLine { id: net.lines[0].id.clone(), ..MapLine::default() }];
    Map { lines, stations, tracks, labels, ..Map::default() }
}

fn check_label(label: &Label, expected: &str, options: &Options) {
    let id = &label.station;
    assert!(label.at.into_iter().all(f64::is_finite) && label.angle.is_finite(), "{id}");
    let size = options.text_size * label.font_scale.unwrap_or(1.);
    let mut restored = String::new();
    for (i, row) in label.text.iter().enumerate() {
        assert!(!row.trim().is_empty(), "{id} row {i}");
        let width = label::text_width(row, size);
        assert!(width.is_finite() && width > 0., "{id} row {i}: {width}");
        if i > 0 {
            // A break can consume several different spaces, or none at all.
            let tail =
                expected.strip_prefix(&restored).unwrap_or_else(|| panic!("{id}: {restored:?} is not a prefix of {expected:?}"));
            restored.extend(tail.chars().take_while(|c| c.is_whitespace()));
        }
        restored.push_str(row);
    }
    assert!(restored.chars().eq(expected.chars()), "{id} ({}) got {restored:?}, expected {expected:?}", options.language);
}

#[test]
fn each_station_keeps_its_translation_or_its_main_name() {
    let net = network();
    let graph = graph::build(&net).unwrap();
    for language in ["ar", "he", "", "fr"] {
        let options = Options { language: language.into(), text_size: 0.72, ..Options::default() };
        let map = place(&net, &graph, &options);
        assert_eq!(map.labels.len(), net.stations.len(), "{language}");
        for station in &net.stations {
            let id = station.id.as_str();
            let label = map.labels.iter().find(|l| l.station == id).unwrap_or_else(|| panic!("missing {id} ({language})"));
            let expected = match (id, language) {
                ("west", "ar") => "المركز الغربي",
                ("east", "ar") => "المركز الشرقي",
                ("pier", "ar") => {
                    assert!(label.text.len() > 1, "expected the harbour name to wrap");
                    HARBOUR
                }
                ("west", "he") => "מרכז מערב",
                ("east", "he") => "מרכז מזרח",
                ("park", "he") => "הַגַּן",
                _ => &station.name,
            };
            check_label(label, expected, &options);
        }
        let report = quality::measure_with_text_size(&net, &graph, &map, options.text_size);
        assert_eq!(report.labelled, net.stations.len(), "{language}");
        assert_eq!(report.wrong_labels, 0, "{language}");
    }
}

#[test]
fn changing_one_combining_mark_flags_only_its_label() {
    let net = network();
    let graph = graph::build(&net).unwrap();
    let options = Options { language: "ar".into(), text_size: 0.72, ..Options::default() };
    let map = place(&net, &graph, &options);
    let original = serde_json::to_vec(&map).unwrap();
    let wrong = |map| quality::measure_with_text_size(&net, &graph, map, options.text_size).wrong_labels;
    assert_eq!(wrong(&map), 0);

    let mut changed = map.clone();
    let pier = changed.labels.iter_mut().find(|l| l.station == "pier").unwrap();
    let row = pier.text.iter_mut().find(|s| s.contains('\u{301}')).unwrap();
    *row = row.replacen('\u{301}', "\u{300}", 1);
    assert_eq!(wrong(&changed), 1);
    assert_eq!(serde_json::to_vec(&map).unwrap(), original);
}
