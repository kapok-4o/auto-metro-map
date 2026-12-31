use super::*;

fn fixture() -> Map {
    serde_json::from_value(serde_json::json!({
        "style":"schematic", "name":"東京", "attribution":"A & B",
        "legend":{"english":"Tokyo","date":"2026-04-01"},
        "lines":[
            {"id":"1","name":"Line 1","short":"1","mode":"metro","color":"#ff0"},
            {"id":"2","name":"Line 2","short":"2","mode":"metro","color":"#FFFF00"},
            {"id":"3","name":"Line 3","short":"3","mode":"metro","color":"#000011"},
            {"id":"4","name":"Line 4","short":"4","mode":"metro","color":"#ff0"}
        ],
        "stations":[
            {"id":"a","at":[0,0],"lines":[0,1,2,3]},
            {"id":"b","at":[4,0],"lines":[0]},
            {"id":"c","at":[10,0],"lines":[0,1,2,3]},
            {"id":"d","at":[10,5],"lines":[2]}
        ],
        "tracks":[{"points":[[0,0],[4,0],[10,0]],"lines":[0,1,2,3]},
                  {"points":[[10,0],[10,5]],"lines":[2]}],
        "labels":[{"station":"a","text":["みなと"],"at":[0,0.55],"anchor":"middle","angle":0},
                  {"station":"b","text":["West"],"at":[4,-0.5],"anchor":"middle","angle":0}]
    }))
    .unwrap()
}

#[test]
fn terminal_badges_follow_station_type_even_at_a_shared_end() {
    let mut map = fixture();
    map.ink_scale = Some(0.7);
    for scale in [1., 1.65, 2.1] {
        for l in &mut map.labels {
            l.font_scale = Some(scale);
        }
        let svg = render(&map, &Theme::light());
        let ends = svg.split_once(r#"id="termini">"#).unwrap().1.split_once("</g>").unwrap().0;
        let font = |text: &str| text.split_once(r#"font-size=""#).unwrap().1.split('"').next().unwrap().parse::<f64>().unwrap();
        let labels = svg.split_once(r#"id="labels""#).unwrap().1.split_once("</g>").unwrap().0;
        let em = if labels.contains("font-size=") { font(labels) } else { font(&svg) };
        assert_eq!(ends.matches("data-badge=").count(), 8);
        let mut rects = vec![];
        for end in ends.split("<rect ").skip(1) {
            let value =
                |key: &str| end.split_once(&format!(r#"{key}=""#)).unwrap().1.split('"').next().unwrap().parse::<f64>().unwrap();
            let fs = font(end);
            assert!(fs + 1e-8 >= 0.9 * em, "{fs} vs {em}");
            let [x, y, w, h] = ["x", "y", "width", "height"].map(value);
            assert!((h - fs * 2.7 / 1.84).abs() < 0.02 && w >= h);
            let rect = Rect::between([x, y], [x + w, y + h]);
            assert!(rects.iter().all(|&other| !rect.overlaps(other)));
            rects.push(rect);
        }
    }
}

#[test]
fn every_station_name_is_painted_once() {
    let svg = render(&fixture(), &Theme::light());
    let layer = svg.split_once(r#"id="labels""#).unwrap().1.split_once("</g>").unwrap().0;
    for name in ["みなと", "West"] {
        assert_eq!(svg.matches(&format!(">{name}<")).count(), 1, "{name}");
        assert!(layer.contains(name));
    }
}

#[test]
fn only_adjacent_equal_colours_share_a_lane() {
    let map = fixture();
    let light = render(&map, &Theme::light());
    let dark = render(&map, &Theme::dark());
    for svg in [&light, &dark] {
        assert!(svg.contains(r#"data-merged="1" fill="none" stroke-width="5.12""#));
        assert!(svg.contains(r##"data-line="1 2" stroke="#ff0" d="M0 -6.4"##));
        assert!(svg.contains(r##"data-line="4" stroke="#ff0" d="M0 6.4"##));
        let stations = svg.split_once(r#"id="stations""#).unwrap().1.split_once(r#"id="termini""#).unwrap().0;
        assert!(!stations.contains("<rect"));
        assert!(stations.contains(r##"cx="160" cy="-6.4" r="1.69" fill="#1b2430""##));
        assert!(stations.contains(r#"d="M0 -6.4L0 6.4""#));
        assert!(stations.contains(r##"stroke="#000011" stroke-width="2.36""##));
        assert!(svg.contains("Hiragino Sans"));
        assert!(svg.contains("路線図　TOKYO　2026-04-01"));
        assert!(svg.contains("A &amp; B"));
        assert!(!svg.contains("textLength"));
        assert!(svg.contains(r#"font-weight="600""#));
        assert!(svg.contains(r#"font-weight="500""#));
        assert!(!svg.contains(r#"id="water""#));
    }
    assert!(light.contains("#f6f4ee") && !light.contains("#77818e"));
    assert!(dark.contains("#14181f") && dark.contains("#77818e"));
    assert!(dark.contains(r##"data-line="3" stroke="#000011""##));
}

#[test]
fn water_is_under_routes_and_walks_have_a_common_face_pass() {
    use crate::water::{Geometry, Water};
    let mut map = fixture();
    map.stations[1].at = [1., 0.];
    map.tracks[0].points[1] = map.stations[1].at;
    map.links = vec![[0, 1], [2, 3]];
    // Preserve the longer walk even though another interchange exists.
    map.protected_walks = vec![[2, 3]];
    map.water.push(Water {
        name: "River".into(),
        names: Default::default(),
        geometry: Geometry::River { points: vec![[0., 2.], [5., 2.], [7., 4.]], width_m: None },
    });
    let svg = render(&map, &Theme::default());
    assert!(svg.find(r#"id="water""#).unwrap() < svg.find(r#"id="tracks""#).unwrap());
    assert!(svg.contains(r##"stroke="#d9e9ee" stroke-width="16.384""##));
    assert_eq!(svg.matches(r#"class="walk""#).count(), 2);
    assert!(svg.contains(r#"stroke-dasharray="0 5.12""#));
    assert!(svg.contains(r#"stroke-width="2.25""#));
    assert!(svg.contains(r#"<g class="ends"></g>"#));
    let plain = render_with(&map, &Theme::default(), &RenderOptions::default().with_legend(LegendPosition::Hidden));
    assert!(!plain.contains(r#"id="legend""#));
    assert!(plain.contains("A &amp; B"));
}

#[test]
fn bent_walks_are_open_and_unfilled_on_both_passes() {
    let mut out = Markup::default();
    let bend = vec![[0., 0.], [1., 1.], [2., 0.]];
    let walks = [(bend.clone(), 0.5), (bend, 0.23)];
    let walks = walks.map(|(points, radius)| walking::Link { ends: [0, 1], points, dotted: radius < 0.4 });
    markers::paint(&mut out, &Map::default(), &[], &[], &walks, Palette::new(&Theme::default()), 1.);
    let svg = out.0.unwrap();
    assert_eq!(svg.matches(r#"<path d="M0 0L1 1L2 0" fill="none""#).count(), 3);
    assert!(svg.contains("stroke-dasharray"));
}

#[test]
fn river_names_keep_the_water_ground_after_marker_placement() {
    use crate::water::{Geometry, Water, Width};
    let mut map = fixture();
    map.water.push(Water {
        name: "Stream".into(),
        names: Default::default(),
        geometry: Geometry::Channel {
            points: vec![[1., -0.6], [9., -0.6]],
            width: Width::Narrow,
            source_index: Some(0),
            trim: None,
        },
    });
    for (theme, colour) in [(Theme::light(), "#d9e9ee"), (Theme::dark(), "#1d3442")] {
        let svg = render(&map, &theme);
        assert!(svg.contains(&format!(r#"stroke="{colour}" stroke-width="11.26400""#)));
        let names = svg.split_once(r#"id="labels""#).unwrap().1.split_once("</g>").unwrap().0;
        assert_eq!(names.matches(&format!(r#"stroke="{colour}""#)).count(), 1);
        assert!(names.split("<text ").find(|s| s.contains(">West<")).unwrap().contains(colour));
    }
}

#[test]
fn long_heading_and_bottom_key_stay_within_the_foreground_width() {
    let mut map = fixture();
    let width = |m: &Map| {
        let svg = render(m, &Theme::default());
        svg.split_once("viewBox=\"").unwrap().1.split_ascii_whitespace().nth(2).unwrap().parse::<f64>().unwrap()
    };
    let before = width(&map);
    map.name = "Metropolitan Railway ".repeat(12);
    map.legend.english = "Regional transport ".repeat(20);
    map.attribution = "Regional survey ".repeat(30);
    map.lines[0].name = "Express and regional services ".repeat(6);
    assert_eq!(width(&map), before);
}

#[test]
fn a_tie_at_the_end_of_a_row_does_not_identify_the_station() {
    let mut map = fixture();
    map.stations.truncate(2);
    map.tracks.clear();
    map.labels.truncate(1);
    let name = &mut map.labels[0];
    name.at = [2., 1.];
    name.text = vec!["West".into(), "Long station name on the second row".into()];
    // Both markers project inside the longer row and are equidistant
    // from the shorter one. Moving the name left makes the owner unique.
    let stats = name_stats(&map);
    assert_eq!(stats["unclear"][0][1], "b");
    map.labels[0].at[0] = 0.;
    assert_eq!(name_stats(&map)["unclear"], serde_json::json!([]));
}

#[test]
fn rotated_rows_reserve_the_full_advance() {
    let mut map = fixture();
    let name = &mut map.labels[1];
    name.angle = -45.;
    name.font_scale = Some(1.25);
    name.text = vec!["West".into(), "Park".into()];
    let width = crate::text::text_width("West", 15.);
    let rows = crate::label::row_ink(name, 12.);
    assert_eq!(rows[0].half, [width / 2., 7.5]);
    let svg = render(&map, &Theme::default());
    assert!(!svg.contains("textLength"));
    let stats = name_stats(&map);
    assert_eq!(stats["up"], 1);
    assert_eq!(stats["wrapped"], 1);
    assert_eq!(stats["bad_angle"], serde_json::json!([]));
}

#[test]
fn a_stop_on_a_merged_bend_follows_the_painted_arc() {
    let mut map = fixture();
    map.lines.resize(6, map.lines[0].clone());
    for (i, line) in map.lines.iter_mut().enumerate() {
        line.id = i.to_string();
        line.color = "#ff0".into();
    }
    map.labels.clear();
    map.stations.truncate(3);
    let points = vec![[0., 0.], [5., 0.], [5., 5.]];
    let lines: Vec<_> = (0..6).collect();
    for (station, &at) in map.stations.iter_mut().zip(&points) {
        station.at = at;
        station.lines.clone_from(&lines);
    }
    map.tracks = vec![Track { points, lines }];
    let svg = render(&map, &Theme::default());
    // The six services share a single yellow arc. Its painted midpoint is
    // (200-r+r/sqrt(2), r-r/sqrt(2)), far from the old six-lane fillet.
    assert!(svg.contains("M0 0L193.05 0A6.95 6.95 0 0 1 200 6.95L200 200"));
    assert!(svg.contains(r#"data-station="b"><circle cx="197.96" cy="2.04" r="5.63""#));
}

fn passage() -> Map {
    serde_json::from_value(serde_json::json!({
       "style":"schematic", "name":"Port", "attribution":"",
       "lines":[{"id":"A","name":"A","short":"A","mode":"metro","color":"#cc0000"},{"id":"B","name":"B","short":"B","mode":"metro","color":"#009900"},{"id":"X","name":"X","short":"X","mode":"metro","color":"#0000ee"}],
       "stations":[{"id":"a","at":[0,0],"lines":[0]},{"id":"b","at":[2,0],"lines":[1]}],
       "tracks":[{"points":[[0,0],[0,2]],"lines":[0]},{"points":[[2,0],[2,2]],"lines":[1]}],
       "links":[[0,1]],"labels":[]
    })).unwrap()
}

#[test]
fn walk_skirts_the_unrelated_line_with_one_open_elbow() {
    let mut map = passage();
    map.tracks.push(Track { points: vec![[1., -0.15], [1., 0.15]], lines: vec![2] });
    let t = Theme::default();
    let w = &walk_metrics(&map, &t)[0];
    assert_eq!(w.points.len(), 3);
    assert_eq!(w.crossings, 0);
    let [a, c, b] = w.points[..] else { unreachable!() };
    assert!(dot(delta(a, c), delta(b, c)) <= 0.);
    assert!(distance(a, c) + distance(c, b) <= 1.3 * distance(a, b));
    let svg = render(&map, &t);
    let path = svg.split_once(r#"<g class="walk">"#).unwrap().1.split_once("</g>").unwrap().0;
    assert!(!path.contains('Z'));
    assert!(path.contains("pathLength"));
}

#[test]
fn unavoidable_crossing_is_perpendicular_and_ends_are_on_both_rims() {
    let mut map = passage();
    map.tracks.push(Track { points: vec![[1., -3.], [1., 3.]], lines: vec![2] });
    for scale in [20., 40., 80.] {
        let theme = Theme { scale, ..Theme::default() };
        let w = &walk_metrics(&map, &theme)[0];
        assert_eq!(w.crossings, 1);
        assert_eq!(w.points.len(), 2);
        assert_eq!(w.points[0][1], w.points[1][1]);
        assert!(w.edge_error.iter().all(|e| e.abs() < 1e-6));
        assert!(w.angles.into_iter().all(|a| a.unwrap() > 89.99));
        assert!((w.length - w.station_gap + 2.2).abs() < 1e-6);
    }
}

#[test]
fn label_clears_the_whole_walk_and_the_description_includes_the_omitted_side() {
    let mut map = passage();
    map.stations.push(MapStation { id: "c".into(), at: [0., 1.], lines: vec![0] });
    map.links.extend([[2, 0], [1, 2]]);
    let label: Label = serde_json::from_value(
        serde_json::json!({"station":"a","text":["West & Pier"],"at":[0.3,0.1],"anchor":"start","angle":0}),
    )
    .unwrap();
    map.labels.push(label);
    let theme = Theme::default();
    let links = walk_metrics(&map, &theme);
    assert_eq!(links.len(), 2);
    assert!(links.iter().all(|w| w.ends != [1, 2] && w.names == 0));
    let svg = render(&map, &theme);
    let desc = svg.split_once("<desc>").unwrap().1.split_once("</desc>").unwrap().0;
    assert_eq!(desc.matches("Walking transfer").count(), 3);
    assert!(desc.contains("West &amp; Pier ↔ b") && desc.contains("b ↔ c"));
}

#[test]
fn clear_walks_keep_the_direct_bearing() {
    let mut map = passage();
    map.stations[1].at[1] = 0.3;
    map.tracks[1].points[0] = map.stations[1].at;
    let w = &walk_metrics(&map, &Theme::default())[0];
    assert_eq!(w.points.len(), 2);
    let [x, y] = delta(w.points[1], w.points[0]);
    assert!((y / x - 0.15).abs() < 1e-8);
    assert_eq!(w.attached, [true, true]);
}

#[test]
fn schematic_audit_can_measure_a_classic_layout_candidate() {
    let mut map = passage();
    let theme = Theme::default();
    let expected = walk_metrics(&map, &theme);
    map.style = crate::Style::Classic;
    let measured = walk_metrics(&map, &theme);
    assert_eq!(expected[0].points, measured[0].points);
    assert_eq!(map.style, crate::Style::Classic);
}
