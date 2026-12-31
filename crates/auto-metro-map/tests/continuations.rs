use auto_metro_map::{lay_out, lay_out_detailed, svg, Cut, Error, Network, Options};
use serde_json::json;

fn network() -> Network {
    serde_json::from_value(json!({
        "name": "Bay",
        "stations": [
            {"id":"a", "name":"West", "lon":0., "lat":0.},
            {"id":"b", "name":"Junction", "lon":0.01, "lat":0.},
            {"id":"c", "name":"East", "lon":0.02, "lat":0.},
            {"id":"d", "name":"Harbour", "names":{"en":"Port & Pier"}, "lon":0.03, "lat":0.},
            {"id":"n", "name":"North", "lon":0.01, "lat":0.01},
            {"id":"s", "name":"South", "lon":0.01, "lat":-0.01}
        ],
        "lines": [
            {"id":"A", "name":"A", "color":"#0077aa", "paths":[["a","b","c","d"],["d","c","b","a"]]},
            {"id":"B", "name":"B", "color":"#bb4400", "paths":[["s","b","c"]]},
            {"id":"C", "name":"C", "color":"#229966", "paths":[["n","b"]]}
        ]
    }))
    .unwrap()
}

fn cut(station: &str, toward: &str) -> Cut {
    Cut { line: "A".into(), station: station.into(), toward: toward.into() }
}

#[test]
fn the_cut_keeps_other_services_and_marks_one_destination() {
    let net = network();
    let options =
        Options { cuts: vec![cut("b", "d")], language: "en".into(), target_aspect_ratio: Some(0.72), ..Options::default() };
    let result = lay_out_detailed(&net, &options).unwrap();
    let map = result.map;
    assert_eq!(result.report.hard_violations, 0);
    assert_eq!(result.report.labelled, result.report.stations);
    assert_eq!(result.station_of[3], None);
    assert!(map.stations.iter().any(|s| s.id == "c" && s.lines == vec![1]));
    assert_eq!(map.tracks.iter().filter(|t| t.lines.contains(&0)).count(), 1);
    assert_eq!(map.continuations.len(), 1);
    let sign = &map.continuations[0];
    assert_eq!((&*sign.station, sign.line, &*sign.toward, &*sign.text), ("b", 0, "d", "往 Port & Pier"));
    let [a, b] = sign.shaft;
    let [dx, dy] = [(a[0] - b[0]).abs(), (a[1] - b[1]).abs()];
    assert!(dx < 1e-8 || dy < 1e-8 || (dx - dy).abs() < 1e-8);
    let image = svg::render(&map, &svg::Theme::default());
    assert!(image.contains(r#"<g id="continuations"><g data-toward="d">"#));
    assert!(image.contains("往 Port &amp; Pier"));
}

#[test]
fn two_ends_can_be_shortened_and_invalid_cuts_are_errors() {
    let net = network();
    let options = Options { cuts: vec![cut("b", "a"), cut("c", "d")], ..Options::default() };
    let map = lay_out(&net, &options).unwrap();
    assert_eq!(map.continuations.len(), 2);
    assert!(map.stations.iter().all(|s| s.id != "a" && s.id != "d"));
    for c in [cut("a", "c"), cut("d", "d"), cut("n", "d")] {
        let opts = Options { cuts: vec![c.clone()], ..Options::default() };
        assert!(matches!(lay_out(&net, &opts), Err(Error::InvalidCut(invalid)) if invalid == c));
    }
    let opts = Options { cuts: vec![cut("c", "a"), cut("b", "d")], ..Options::default() };
    assert!(matches!(lay_out(&net, &opts), Err(Error::InvalidCut(_))));
}

#[test]
fn legacy_tiers_use_one_size_and_bold_transfers() {
    let net = network();
    let options = Options { label_scales: vec![1., 1.2, 1.4], ..Options::default() };
    let result = lay_out_detailed(&net, &options).unwrap();
    assert_eq!(result.report.labelled, result.report.stations);
    assert_eq!(result.report.hard_violations, 0);
    let scales = |station| result.map.labels.iter().find(|l| l.station == station).unwrap().font_scale;
    assert_eq!(scales("a"), None);
    assert_eq!(scales("c"), scales("a"));
    assert_eq!(scales("b"), scales("a"));
    let image = svg::render(&result.map, &svg::Theme::default());
    let labels = image.split_once(r#"id="labels""#).unwrap().1.split_once("</g>").unwrap().0;
    assert!(!labels.contains("font-size="));
    // Every stop in this fixture is a terminus or a transfer.
    assert_eq!(labels.matches(r#"font-weight="600""#).count(), result.map.labels.len());
    assert_eq!(labels.matches(r#"stroke-width="2.87""#).count(), 1);
    assert_eq!(labels.matches("stroke-width=").count(), 1);
    let mut classic = result.map.clone();
    classic.style = auto_metro_map::Style::Classic;
    let image = svg::render(&classic, &svg::Theme::default());
    let labels = image.split_once(r#"id="labels""#).unwrap().1.split_once("</g>").unwrap().0;
    assert_eq!(labels.matches(r#"font-weight="700""#).count(), 2);
    for label_scales in [vec![0.], vec![1., 0.9], vec![f64::NAN]] {
        let options = Options { label_scales, ..Options::default() };
        assert_eq!(lay_out(&net, &options).unwrap_err(), Error::InvalidLabelScales);
    }
}

fn corridor(paths: &[&str]) -> Network {
    Network {
        name: "Bay".into(),
        stations: (b'a'..=b'g')
            .map(|c| {
                let id = char::from(c).to_string();
                auto_metro_map::model::Station { name: id.clone(), id, lon: 0.01 * f64::from(c - b'a'), ..Default::default() }
            })
            .collect(),
        lines: vec![auto_metro_map::model::Line {
            id: "A".into(),
            color: "#994070".into(),
            paths: paths.iter().map(|p| p.chars().map(|c| c.to_string()).collect()).collect(),
            ..Default::default()
        }],
        ..Default::default()
    }
}

#[test]
fn a_cut_cannot_hide_an_original_unserved_station() {
    let mut network = corridor(&["abcdefg"]);
    network.stations.push(auto_metro_map::model::Station { id: "unused".into(), ..Default::default() });
    for cuts in [vec![], vec![cut("d", "g")]] {
        let error = lay_out_detailed(&network, &Options { cuts, ..Default::default() }).unwrap_err();
        assert!(matches!(error, auto_metro_map::LayoutError::Invalid(q) if q.missing_stations == 1));
    }
}

#[test]
fn two_nearby_arrows_point_from_their_own_cut_stations() {
    let mut net = corridor(&["abcd", "defg"]);
    let options = Options { cuts: vec![cut("b", "d"), cut("f", "d")], target_aspect_ratio: Some(0.72), ..Default::default() };
    let result = lay_out_detailed(&net, &options).unwrap();
    assert_eq!(result.report.hard_violations, 0);
    assert_eq!(result.map.tracks.len(), 2);
    assert_eq!(result.map.continuations.len(), 2);
    for arrow in &result.map.continuations {
        assert_eq!(arrow.toward, "d");
        let distance = |[x, y]: [f64; 2]| {
            let dx = x - arrow.shaft[0][0];
            let dy = y - arrow.shaft[0][1];
            (dx * dx + dy * dy).sqrt()
        };
        let own = result.map.stations.iter().find(|s| s.id == arrow.station).unwrap();
        assert!(result.map.stations.iter().filter(|s| s.id != own.id).all(|s| distance(s.at) - distance(own.at) >= 0.025));
    }
    let mut map = result.map;
    map.continuations[0].shaft[0] = map.stations.iter().find(|s| s.id == "f").unwrap().at;
    net.stations.retain(|s| matches!(s.id.as_str(), "a" | "b" | "f" | "g"));
    net.lines[0].paths = vec![vec!["a".into(), "b".into()], vec!["f".into(), "g".into()]];
    let report = auto_metro_map::quality::measure_network(&net, &auto_metro_map::graph::build(&net).unwrap(), &map);
    assert_eq!(report.ambiguous_continuations, 1);
}

#[test]
fn new_names_inherit_the_existing_size() {
    use auto_metro_map::grow::{self, NewLine, Stop};
    let net = corridor(&["abcdefg"]);
    let options = Options { label_scales: vec![0.8, 1.3, 1.6], ..Default::default() };
    let map = lay_out(&net, &options).unwrap();
    let line = NewLine {
        id: "N".into(),
        short: "N".into(),
        name: "Branch".into(),
        color: "#cc9944".into(),
        stops: vec![Stop::Existing("a".into()), Stop::New { id: "z".into(), name: "New station".into() }],
    };
    let draft = grow::add_line_with_report(&map, &line, &options).unwrap();
    assert!(draft.pending_label_tiers.is_empty());
    for id in ["a", "z"] {
        assert_eq!(draft.map.labels.iter().find(|label| label.station == id).unwrap().font_scale, Some(0.8));
    }
    for scale in [1e-8, 1e10, f64::MAX] {
        let invalid = Options { label_scales: vec![scale], ..Default::default() };
        assert_eq!(lay_out(&net, &invalid).unwrap_err(), Error::InvalidLabelScales);
        assert_eq!(grow::add_line(&map, &line, &invalid).unwrap_err(), Error::InvalidLabelScales);
    }
    let hidden = lay_out(&net, &Options { text_size: 0., ..Default::default() }).unwrap();
    let coverage = hidden.label_coverage.unwrap();
    assert_eq!((coverage.labelled, coverage.stations), (0, 7));
}
