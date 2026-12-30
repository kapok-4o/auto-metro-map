use auto_metro_map::{
    svg::{render, Theme},
    Map, Style,
};
use serde_json::{json, Value};

fn legacy_map() -> Value {
    json!({
        "name": "Harbour",
        "attribution": "Harbour Transit",
        "lines": [
            {"id": "blue", "name": "Blue Line", "short": "B", "color": "#165abc", "mode": "metro"}
        ],
        "stations": [
            {"id": "pier", "at": [0.0, 0.0], "lines": [0]},
            {"id": "park", "at": [5.0, 0.0], "lines": [0]}
        ],
        "tracks": [
            {"points": [[0.0, 0.0], [5.0, 0.0]], "lines": [0]}
        ],
        "labels": [
            {"station": "pier", "text": ["Pier"], "at": [0.0, -0.5], "angle": 0.0, "anchor": "middle"},
            {"station": "park", "text": ["Park"], "at": [5.0, -0.5], "angle": 0.0, "anchor": "middle"}
        ]
    })
}

#[test]
fn legacy_map_renders_like_explicit_defaults() {
    let mut explicit = legacy_map();
    let legacy: Map = serde_json::from_value(explicit.clone()).unwrap();
    explicit["style"] = json!("classic");
    explicit["links"] = json!([]);
    explicit["water"] = json!([]);
    explicit["aspect"] = Value::Null;
    explicit["continuations"] = json!([]);
    explicit["label_coverage"] = Value::Null;
    explicit["protected_walks"] = json!([]);
    explicit["paper_omissions"] = Value::Null;
    explicit["lines"][0]["added"] = json!(false);
    for label in explicit["labels"].as_array_mut().unwrap() {
        label["font_scale"] = Value::Null;
        label["bilingual"] = json!(false);
    }
    let expected: Map = serde_json::from_value(explicit).unwrap();
    assert_eq!(legacy.style, Style::Classic);
    assert!(legacy.links.is_empty());
    assert!(legacy.water.is_empty());
    assert!(legacy.aspect.is_none());
    assert!(legacy.continuations.is_empty());
    assert!(legacy.label_coverage.is_none());
    assert!(legacy.protected_walks.is_empty());
    assert!(legacy.paper_omissions.is_none());
    assert!(!legacy.lines[0].added);
    for label in &legacy.labels {
        assert_eq!(label.font_scale, None);
        assert!(!label.bilingual);
    }
    assert_eq!(serde_json::to_value(&legacy).unwrap(), serde_json::to_value(&expected).unwrap());
    for theme in [Theme::light(), Theme::dark()] {
        let svg = render(&legacy, &theme);
        assert!(svg.contains(">Pier<") && svg.contains(">Park<"));
        assert_eq!(svg, render(&expected, &theme));
    }
}

#[test]
fn saving_a_legacy_map_omits_unused_fields() {
    let original = legacy_map();
    let map: Map = serde_json::from_value(original.clone()).unwrap();
    let saved = serde_json::to_value(map).unwrap();
    for key in ["style", "water", "aspect", "continuations", "label_coverage", "protected_walks", "paper_omissions"] {
        assert!(saved.get(key).is_none(), "unexpected {key}");
    }
    assert!(saved["lines"][0].get("added").is_none());
    for label in saved["labels"].as_array().unwrap() {
        assert!(label.get("font_scale").is_none());
        assert!(label.get("bilingual").is_none());
    }
    if let Some(links) = saved.get("links") {
        assert_eq!(links, &json!([]));
    }
    for (key, value) in original.as_object().unwrap() {
        assert_eq!(&saved[key], value, "changed {key}");
    }
}

fn transit_map() -> Value {
    json!({
        "style": "transit",
        "name": "Harbour & Hills",
        "attribution": "Harbour Transit",
        "lines": [
            {"id": "blue", "name": "Blue Line", "short": "B", "color": "#165abc", "mode": "metro"},
            {"id": "gold", "name": "Gold Line", "short": "G", "color": "#dd9900", "mode": "tram", "added": true}
        ],
        "stations": [
            {"id": "pier", "at": [0.0, 0.0], "lines": [0]},
            {"id": "park", "at": [5.0, 0.0], "lines": [0]},
            {"id": "market", "at": [5.0, 2.0], "lines": [1]},
            {"id": "mill", "at": [0.0, 2.0], "lines": [1]}
        ],
        "tracks": [
            {"points": [[0.0, 0.0], [5.0, 0.0]], "lines": [0]},
            {"points": [[0.0, 2.0], [5.0, 2.0]], "lines": [1]}
        ],
        "labels": [
            {"station": "pier", "text": ["Pier"], "at": [0.0, -0.5], "angle": 0.0, "anchor": "middle"},
            {"station": "park", "text": ["公园", "Park"], "at": [5.0, -1.0], "angle": 0.0, "anchor": "middle",
             "font_scale": 1.25, "bilingual": true},
            {"station": "market", "text": ["Market"], "at": [5.0, 2.75], "angle": 0.0, "anchor": "middle"}
        ],
        "links": [[0, 3], [1, 2]],
        "protected_walks": [[1, 2]],
        "continuations": [{
            "station": "market", "line": 1, "toward": "hill", "text": "To Hill",
            "shaft": [[5.5, 2.0], [6.5, 2.0]], "at": [7.25, 2.0]
        }],
        "water": [{"name": "Beck", "names": {}, "kind": "river", "points": [[2.0, -1.0], [2.0, 3.0]]}],
        "aspect": {"target": 2.0, "actual": 2.25, "relative_error": 0.125},
        "label_coverage": {"labelled": 3, "stations": 4},
        "paper_omissions": {"termini": [["mill", "gold"]], "walks": [["park", "market"]]}
    })
}

fn check_references(map: &Map) {
    for track in &map.tracks {
        for &line in &track.lines {
            assert!(line < map.lines.len());
            for end in [track.points.first().unwrap(), track.points.last().unwrap()] {
                let stop = map.stations.iter().find(|s| s.at == *end).unwrap();
                assert!(stop.lines.contains(&line));
            }
        }
    }

    let sign = &map.continuations[0];
    assert_eq!(map.lines[sign.line].id, "gold");
    let stop = map.stations.iter().find(|s| s.id == sign.station).unwrap();
    assert!(stop.lines.contains(&sign.line));

    let station_ids = |[a, b]: [usize; 2]| [map.stations[a].id.as_str(), map.stations[b].id.as_str()];
    assert_eq!(station_ids(map.links[0]), ["pier", "mill"]);
    assert_eq!(station_ids(map.links[1]), ["park", "market"]);
    let walk = map.protected_walks[0];
    assert!(map.links.contains(&walk));
    let omissions = map.paper_omissions.as_ref().unwrap();
    assert_eq!(omissions.walks[0], station_ids(walk));
    let [station, line] = &omissions.termini[0];
    let terminal = map.stations.iter().find(|s| s.id == *station).unwrap();
    assert!(terminal.lines.iter().any(|&i| map.lines[i].id == *line));

    let coverage = map.label_coverage.unwrap();
    assert_eq!(coverage.stations, map.stations.len());
    assert_eq!(coverage.labelled, map.labels.len());
    for label in &map.labels {
        assert!(map.stations.iter().any(|s| s.id == label.station));
    }
}

#[test]
fn transit_map_survives_two_save_and_reload_cycles() {
    let input = transit_map();
    let original: Map = serde_json::from_value(input.clone()).unwrap();
    let mut map = original.clone();
    for round in 1..=2 {
        let bytes = serde_json::to_vec(&map).unwrap();
        map = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(serde_json::to_value(&map).unwrap(), input, "round {round}");
        assert_eq!(map.style, Style::Transit);
        assert!(map.lines[1].added);
        assert!(map.labels[1].bilingual);
        assert_eq!(map.labels[1].font_scale, Some(1.25));
        check_references(&map);
        for theme in [Theme::light(), Theme::dark()] {
            let svg = render(&map, &theme);
            assert!(svg.contains(r#"data-toward="hill""#));
            assert!(svg.contains(r#"id="walks""#));
            assert_eq!(svg, render(&original, &theme), "round {round}");
        }
    }
}

#[test]
fn required_fields_cannot_be_omitted() {
    // Every field in the legacy fixture is required, including the nested ones.
    let original = legacy_map();
    for path in ["", "/lines/0", "/stations/0", "/tracks/0", "/labels/0"] {
        for key in original.pointer(path).unwrap().as_object().unwrap().keys() {
            let mut missing = original.clone();
            missing.pointer_mut(path).unwrap().as_object_mut().unwrap().remove(key);
            assert!(serde_json::from_value::<Map>(missing).is_err(), "accepted missing {path}/{key}");
        }
    }
}

#[test]
fn unknown_style_is_rejected() {
    let mut input = legacy_map();
    input["style"] = json!("future");
    assert!(serde_json::from_value::<Map>(input).is_err());
}

#[test]
fn extra_metadata_does_not_change_the_map() {
    let mut input = transit_map();
    let original: Map = serde_json::from_value(input.clone()).unwrap();
    input["metadata"] = json!({"version": 7, "style": "future"});
    input["lines"][1]["notes"] = json!(["extension"]);
    input["labels"][1]["editor"] = json!({"font_scale": 3.0});
    let loaded: Map = serde_json::from_value(input).unwrap();
    assert_eq!(serde_json::to_value(&loaded).unwrap(), transit_map());
    for theme in [Theme::light(), Theme::dark()] {
        assert_eq!(render(&loaded, &theme), render(&original, &theme));
    }
}
