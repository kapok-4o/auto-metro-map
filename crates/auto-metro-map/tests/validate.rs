use auto_metro_map::{
    lay_out,
    model::{Line, Station},
    svg, validate,
    water::{Geometry, Water},
    Network, Options, MAX_VALIDATION_ERRORS,
};
use std::fs;

fn network() -> Network {
    serde_json::from_str(
        r##"{
            "name": "Harbour",
            "stations": [
                {"id": "a", "name": "East", "lon": 1, "lat": 0},
                {"id": "b", "name": "West", "lon": 0, "lat": 0}
            ],
            "lines": [{"id": "R", "name": "Red", "color": "#DE003a", "paths": [["a", "b"]]}]
        }"##,
    )
    .unwrap()
}

fn check(net: &Network, expected: &[(&str, &str)]) {
    let errors = validate(net);
    let fields: Vec<_> = errors.iter().map(|e| (e.code, e.path.as_str())).collect();
    assert_eq!(fields, expected);
}

#[test]
fn reports_original_call_and_walk_indices_and_the_unserved_station() {
    let mut net = network();
    net.lines[0].paths.push(vec!["b".into(), "a".into(), "missing".into()]);
    net.stations.push(Station { id: "c".into(), ..Station::default() });
    net.links.push(["c".into(), "missing".into()]);
    net.links.push(["absent".into(), "b".into()]);
    check(
        &net,
        &[
            ("unknown", "lines[0].paths[1][2]"),
            ("unknown", "links[0][1]"),
            ("unknown", "links[1][0]"),
            ("orphan", "stations[2].id"),
        ],
    );
}

#[test]
fn station_and_line_ids_are_nonblank_and_unique_within_their_own_lists() {
    let mut net = network();
    net.lines[0].id = "a".into();
    check(&net, &[]);
    net.stations.push(net.stations[0].clone());
    net.stations.push(Station { id: "\u{feff} \t".into(), ..Station::default() });
    net.lines.push(net.lines[0].clone());
    net.lines.push(Line { id: "\u{3000}".into(), ..net.lines[0].clone() });
    check(
        &net,
        &[("duplicate", "stations[2].id"), ("string", "stations[3].id"), ("duplicate", "lines[1].id"), ("string", "lines[2].id")],
    );
}

#[test]
fn checks_both_axes_including_the_limits() {
    let mut net = network();
    net.stations[0].lon = -180.;
    net.stations[0].lat = 90.;
    net.stations[1].lon = 180.;
    net.stations[1].lat = -90.;
    check(&net, &[]);
    net.stations[0].lon = f64::NAN;
    net.stations[0].lat = f64::INFINITY;
    net.stations[1].lon = -180.01;
    net.stations[1].lat = 90.01;
    check(
        &net,
        &[
            ("coordinate", "stations[0].lon"),
            ("coordinate", "stations[0].lat"),
            ("coordinate", "stations[1].lon"),
            ("coordinate", "stations[1].lat"),
        ],
    );
}

#[test]
fn colors_need_a_hash_and_six_ascii_hex_digits() {
    let mut net = network();
    for color in ["", "#123", "1234567", "#12345G", "#abcdef00", "#123456\n", "#abcdé"] {
        net.lines[0].color = color.into();
        check(&net, &[("color", "lines[0].color")]);
    }
}

#[test]
fn single_stops_are_served_but_only_a_real_hop_supplies_track() {
    let mut net = network();
    net.stations.push(Station { id: "c".into(), ..Station::default() });
    net.lines.push(Line { id: "S".into(), paths: vec![vec!["c".into()]], ..net.lines[0].clone() });
    net.links.push(["c".into(), "a".into()]);
    check(&net, &[]);
    net.lines[0].paths = vec![vec![], vec!["a".into(), "a".into()], vec!["b".into()]];
    check(&net, &[("empty", "lines")]);
    net.lines[0].paths[1].extend(["unknown".into(), "b".into()]);
    check(&net, &[("unknown", "lines[0].paths[1][2]"), ("empty", "lines")]);
    check(&Network::default(), &[("empty", "lines")]);
}

fn water(geometry: Geometry) -> Water {
    Water { name: "Bay".into(), names: Default::default(), geometry }
}

#[test]
fn checks_every_shoreline_river_and_coordinate() {
    let mut net = network();
    net.water = vec![
        water(Geometry::River { points: vec![[180.1, f64::NEG_INFINITY]], width_m: Some(0.) }),
        water(Geometry::Area { rings: vec![] }),
        water(Geometry::Area { rings: vec![vec![[0., 0.]; 3], vec![[0., 0.], [f64::NAN, -90.1]]] }),
    ];
    check(
        &net,
        &[
            ("water", "water[0].width_m"),
            ("water", "water[0].points"),
            ("coordinate", "water[0].points[0][0]"),
            ("coordinate", "water[0].points[0][1]"),
            ("water", "water[1].rings"),
            ("water", "water[2].rings[1]"),
            ("coordinate", "water[2].rings[1][1][0]"),
            ("coordinate", "water[2].rings[1][1][1]"),
        ],
    );
}

#[test]
fn river_width_is_optional_but_must_be_finite_and_positive() {
    let mut net = network();
    for width_m in [None, Some(0.01), Some(-1.), Some(f64::NAN), Some(f64::INFINITY)] {
        net.water = vec![water(Geometry::River { points: vec![[-180., -90.], [180., 90.]], width_m })];
        if matches!(width_m, None | Some(0.01)) {
            check(&net, &[]);
        } else {
            check(&net, &[("water", "water[0].width_m")]);
        }
    }
}

#[test]
fn names_and_translation_keys_and_values_must_survive_xml() {
    let mut net = network();
    net.names.insert("local".into(), "港\t&\n<🚇>\r".into());
    net.water.push(water(Geometry::Area { rings: vec![vec![[0., 0.], [1., 0.], [1., 1.]]] }));
    check(&net, &[]);
    net.names.insert("en".into(), "Stop\0".into());
    net.stations[0].names.insert("bad\u{b}".into(), "bad key".into());
    net.stations[1].names.insert("zh-Hant".into(), "河\u{ffff}".into());
    net.lines[0].short = "\u{1f}".into();
    net.water[0].names.insert("en".into(), "\u{fffe}".into());
    check(
        &net,
        &[
            ("string", "names.en"),
            ("string", "stations[0].names"),
            ("string", "stations[1].names.zh-Hant"),
            ("string", "lines[0].short"),
            ("string", "water[0].names.en"),
        ],
    );
}

#[test]
fn invalid_text_is_reported_without_echoing_the_contents() {
    let mut net = network();
    net.name = "bad\0".into();
    net.attribution = "\u{c}".into();
    net.stations[0].name = "\u{1}".into();
    net.lines[0].name = "\u{8}".into();
    net.lines[0].paths[0].push("\u{e}".into());
    net.links.push(["a".into(), "\0".into()]);
    check(
        &net,
        &[
            ("string", "name"),
            ("string", "attribution"),
            ("string", "stations[0].name"),
            ("string", "lines[0].name"),
            ("string", "lines[0].paths[0][2]"),
            ("string", "links[0][1]"),
        ],
    );
}

#[test]
fn errors_are_a_bounded_repeatable_prefix_in_input_order() {
    let mut net = network();
    net.lines[0].paths.push(vec!["missing".into(); 1000]);
    let errors = validate(&net);
    assert_eq!(errors.len(), MAX_VALIDATION_ERRORS);
    assert_eq!(errors, validate(&net));
    for (i, error) in errors.iter().enumerate() {
        assert_eq!(error.code, "unknown");
        assert_eq!(error.path, format!("lines[0].paths[1][{i}]"));
    }
}

#[test]
fn all_example_networks_pass() {
    let mut count = 0;
    for entry in fs::read_dir("../../examples").unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|ext| ext == "json") {
            let net: Network = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            assert_eq!(validate(&net), [], "{path:?}");
            count += 1;
        }
    }
    assert!(count > 0);
}

#[test]
fn preflight_is_optional_and_does_not_change_map_or_svg_bytes() {
    let mut net: Network = serde_json::from_str(include_str!("../../../examples/tiny.json")).unwrap();
    let draw = |net: &Network| {
        let map = lay_out(net, &Options::default()).unwrap();
        (serde_json::to_vec(&map).unwrap(), svg::render(&map, &svg::Theme::light()))
    };
    let original = draw(&net);
    net.links.push([net.stations[0].id.clone(), "missing".into()]);
    let endpoint = format!("links[{}][1]", net.links.len() - 1);
    check(&net, &[("unknown", &endpoint)]);
    assert!(original == draw(&net));
}
