use auto_metro_map::{lay_out, model::Point, Cut, Map, Network, Options};
use serde_json::json;

fn network(english: Option<&str>) -> Network {
    let names = match english {
        Some(name) => json!({"en": name}),
        None => json!({}),
    };
    serde_json::from_value(json!({
        "name": "Harbour",
        "stations": [
            {"id":"west",   "name":"西门", "lon":0.00, "lat":0.00},
            {"id":"port",   "name":"港口", "lon":0.01, "lat":0.00, "names":names},
            {"id":"bridge", "name":"桥头", "lon":0.02, "lat":0.00},
            {"id":"east",   "name":"东门", "lon":0.04, "lat":0.01},
            {"id":"end",    "name":"湖畔", "lon":0.05, "lat":0.01},
            {"id":"north",  "name":"北站", "lon":0.01, "lat":0.02},
            {"id":"south",  "name":"南站", "lon":0.03, "lat":-0.02}
        ],
        "lines": [
            {"id":"A", "name":"Coast", "color":"#116699", "paths":[["west","port","bridge","east","end"]]},
            {"id":"B", "name":"River", "color":"#993322", "paths":[["north","port","bridge","south","east"]]},
            {"id":"C", "name":"Bay", "color":"#119944", "paths":[["south","port","east"]]}
        ]
    }))
    .unwrap()
}

fn draw_pair(net: &Network, mut options: Options) -> (Map, Map) {
    let mono = lay_out(net, &options).unwrap();
    options.bilingual = true;
    let dual = lay_out(net, &options).unwrap();
    assert!(mono.aspect.is_none() && dual.aspect.is_none());
    assert!(mono.labels.iter().all(|l| !l.bilingual));
    (mono, dual)
}

fn assert_bilingual_port(map: &Map) {
    assert!(map.stations.iter().any(|s| s.id == "port" && s.lines.len() > 1));
    let label = map.labels.iter().find(|l| l.station == "port").unwrap();
    assert!(label.bilingual);
    assert_eq!(label.text, ["港口", "Port"]);
}

fn assert_point(before: Point, after: Point, factor: f64, at: impl std::fmt::Display) {
    let expected = before.map(|v| v * factor);
    assert!(
        (after[0] - expected[0]).abs() <= 1e-8 && (after[1] - expected[1]).abs() <= 1e-8,
        "expected {expected:?} at {at}, got {after:?}"
    );
}

fn assert_geometry(mono: &Map, dual: &Map, factor: f64) {
    assert!(mono.lines.iter().map(|l| &l.id).eq(dual.lines.iter().map(|l| &l.id)));
    assert_eq!(mono.stations.len(), dual.stations.len());
    for (a, b) in mono.stations.iter().zip(&dual.stations) {
        assert_eq!(a.id, b.id);
        assert_eq!(a.lines, b.lines);
        assert_point(a.at, b.at, factor, &a.id);
    }
    assert_eq!(mono.tracks.len(), dual.tracks.len());
    for (i, (a, b)) in mono.tracks.iter().zip(&dual.tracks).enumerate() {
        assert_eq!(a.lines, b.lines, "track {i}");
        assert_eq!(a.points.len(), b.points.len(), "track {i}");
        for (j, (&p, &q)) in a.points.iter().zip(&b.points).enumerate() {
            assert_point(p, q, factor, format_args!("track {i} point {j}"));
        }
    }
}

#[test]
fn bilingual_labels_scale_every_station_and_track_point() {
    let (mono, dual) = draw_pair(&network(Some("Port")), Options::transit());
    assert!(mono.continuations.is_empty() && dual.continuations.is_empty());
    assert_bilingual_port(&dual);
    assert!(mono.tracks.iter().any(|t| t.lines.len() == 2));
    let is_bend = |&[[x1, y1], [x2, y2], [x3, y3]]: &[Point; 3]| ((x2 - x1) * (y3 - y2) - (y2 - y1) * (x3 - x2)).abs() > 1e-8;
    assert!(mono.tracks.iter().any(|t| t.points.array_windows().any(is_bend)), "need a bend between stations");
    assert_geometry(&mono, &dual, 1.75);
}

#[test]
fn unusable_translations_leave_the_route_unchanged() {
    for translation in [Some(" \t "), Some("港口"), None] {
        let (mono, dual) = draw_pair(&network(translation), Options::transit());
        assert!(dual.labels.iter().all(|l| !l.bilingual), "{translation:?}");
        assert_geometry(&mono, &dual, 1.);
    }
}

#[test]
fn continuation_keeps_the_route_at_its_original_scale() {
    let cut = Cut { line: "A".into(), station: "east".into(), toward: "end".into() };
    let (mono, dual) = draw_pair(&network(Some("Port")), Options { cuts: vec![cut], ..Options::transit() });
    for map in [&mono, &dual] {
        assert!(map.stations.iter().all(|s| s.id != "end"));
        assert_eq!(map.continuations.len(), 1);
        let arrow = &map.continuations[0];
        assert_eq!((arrow.station.as_str(), arrow.toward.as_str()), ("east", "end"));
        assert_eq!(map.lines[arrow.line].id, "A");
    }
    assert_bilingual_port(&dual);
    assert_geometry(&mono, &dual, 1.);
}
