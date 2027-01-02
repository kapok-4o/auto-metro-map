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
    let map = Map { stop_marker: crate::StopMarker::Tick, ..fixture() };
    let light = render(&map, &Theme::light());
    let dark = render(&map, &Theme::dark());
    for svg in [&light, &dark] {
        assert!(svg.contains(r#"data-merged="1" fill="none" stroke-width="5.12""#));
        assert!(svg.contains(r##"data-line="1 2" stroke="#ff0" d="M0 -6.4"##));
        assert!(svg.contains(r##"data-line="4" stroke="#ff0" d="M0 6.4"##));
        let stations = svg.split_once(r#"id="stations""#).unwrap().1.split_once(r#"id="termini""#).unwrap().0;
        assert!(!stations.contains("<rect"));
        assert!(stations.contains(r##"d="M160 -6.4L160 -14.08" stroke="#ff0""##));
        assert!(stations.contains(r#"cx="0" cy="0" r="5.25""#));
        assert!(stations.contains(r#"stroke-width="1.79""#));
        assert!(svg.contains("Hiragino Sans"));
        assert!(svg.contains("路線図　TOKYO　2026-04-01"));
        assert!(svg.contains("A &amp; B"));
        assert!(!svg.contains("textLength"));
        assert!(svg.contains(r#"font-weight="600""#));
        assert!(svg.contains(r#"font-weight="500""#));
        assert!(!svg.contains(r#"id="water""#));
    }
    let dots = Map { stop_marker: crate::StopMarker::Dot, ..map };
    assert!(render(&dots, &Theme::light()).contains(r##"cx="160" cy="-6.4" r="2.51" fill="#ffffff" stroke="#1b2430""##));
    assert!(light.contains("#f6f4ee") && !light.contains("#77818e"));
    assert!(dark.contains("#14181f") && dark.contains("#77818e"));
    assert!(dark.contains(r##"data-line="3" stroke="#000011""##));
}

#[test]
fn water_is_under_routes_and_walks_use_one_stroke() {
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
    assert!(!svg.contains(r#"stroke-dasharray="0 5.12""#));
    assert!(svg.contains(r#"stroke-width="2.2""#));
    assert!(!svg.contains(r#"class="ends""#));
    let plain = render_with(&map, &Theme::default(), &RenderOptions::default().with_legend(LegendPosition::Hidden));
    assert!(!plain.contains(r#"id="legend""#));
    assert!(plain.contains("A &amp; B"));
}

#[test]
fn bent_walks_are_open_and_unfilled_in_one_pass() {
    let mut out = Markup::default();
    let bend = vec![[0., 0.], [1., 1.], [2., 0.]];
    let walks = [walking::Link { ends: [0, 1], points: bend, trial_radius: None }];
    markers::paint(&mut out, &Map::default(), &[], &[], &walks, Palette::new(&Theme::default()), 1.);
    let svg = out.0.unwrap();
    assert_eq!(svg.matches(r#"<path d="M0 0L1 1L2 0" fill="none""#).count(), 1);
    assert!(!svg.contains("stroke-dasharray"));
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
    assert!(svg.contains(r#"data-station="b"><circle cx="197.96" cy="2.04" r="5.25""#));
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
    assert!(!path.contains("stroke-dasharray"));
}

#[test]
fn unavoidable_crossing_is_perpendicular_and_ends_are_at_both_centres() {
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
        assert!((w.length - w.station_gap).abs() < 1e-6);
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

mod ticks {
    use super::*;

    fn line(a: Point, c: Point) -> Map {
        serde_json::from_value(serde_json::json!({
            "style":"schematic", "stop_marker":"tick", "name":"Test", "attribution":"",
            "lines":[{"id":"1","short":"1","name":"Rail","mode":"metro","color":"#004488"}],
            "stations":[{"id":"a","at":a,"lines":[0]}, {"id":"b","at":[0,0],"lines":[0]},
                        {"id":"c","at":c,"lines":[0]}],
            "tracks":[{"points":[a,[0,0],c],"lines":[0]}],
            "labels":[{"station":"b","text":["Bay"],"at":[0.21,-0.6],"anchor":"middle","angle":0}]
        }))
        .unwrap()
    }

    fn horizontal() -> Map {
        line([-5., 0.], [5., 0.])
    }

    fn stop(svg: &str) -> &str {
        svg.split_once(r#"data-station="b">"#).unwrap().1.split_once("</g>").unwrap().0
    }

    fn number(tag: &str, attr: &str) -> f64 {
        tag.split_once(&format!(r#"{attr}=""#)).unwrap().1.split('"').next().unwrap().parse().unwrap()
    }

    fn name(svg: &str) -> &str {
        svg.split_once(r#"id="labels""#).unwrap().1.split_once("<text ").unwrap().1
    }

    fn tick(svg: &str) -> [Point; 2] {
        let tag = stop(svg);
        assert!(tag.contains("<path"), "{tag}");
        let d = tag.split_once(r#" d="M"#).unwrap().1.split('"').next().unwrap();
        let (a, b) = d.split_once('L').unwrap();
        [a, b].map(|s| {
            let (x, y) = s.split_once(' ').unwrap();
            [x.parse().unwrap(), y.parse().unwrap()]
        })
    }

    #[test]
    fn dot_centres_the_name_on_a_vertical_line() {
        let mut map = line([0., -5.], [0., 5.]);
        map.stop_marker = crate::StopMarker::Dot;
        map.labels[0].anchor = Anchor::Start;
        map.labels[0].at = [0.7, 0.25];
        let svg = render(&map, &Theme::light());
        assert!(stop(&svg).contains("<circle"));
        let em = number(&svg, "font-size");
        let centre = number(name(&svg), "y") - 0.3 * em;
        assert!((centre - number(stop(&svg), "cy")).abs() <= 0.25 * em);
    }

    #[test]
    fn dots_are_the_default_on_the_map_and_key() {
        assert_eq!(crate::Options::default().stop_marker, crate::StopMarker::Dot);
        let mut value = serde_json::to_value(horizontal()).unwrap();
        value.as_object_mut().unwrap().remove("stop_marker");
        let map: Map = serde_json::from_value(value).unwrap();
        let svg = render(&map, &Theme::dark());
        assert!(stop(&svg).contains("<circle"));
        assert!(!svg.contains(r#"class="tick""#));
        assert_eq!(number(name(&svg), "x"), number(stop(&svg), "cx"));
    }

    #[test]
    fn normal_and_outside_bisector_use_route_pen() {
        let theme = Theme::light();
        let u = theme.line_width * theme.scale / 1.25;
        let svg = render(&horizontal(), &theme);
        let [a, b] = tick(&svg);
        assert_eq!(a, [0., 0.]);
        assert!(b[0] == 0. && (b[1] / u + 1.5).abs() < 0.01);
        assert!(stop(&svg).contains(r##"stroke="#004488""##));
        assert!((number(stop(&svg), "stroke-width") / u - 0.6).abs() < 0.01);
        assert!(svg.contains(r#"data-station="a"><circle"#));
        let svg = render(&line([-5., 0.], [0., 5.]), &theme);
        let [a, b] = tick(&svg);
        assert!(a[0] < 0. && a[1] > 0. && b[0] > a[0] && (b[0] - a[0] + b[1] - a[1]).abs() < 0.02);
    }

    #[test]
    fn centre_the_ink_and_start_diagonal_names_by_the_tip() {
        let theme = Theme::light();
        let svg = render(&horizontal(), &theme);
        assert_eq!(number(name(&svg), "x"), 0.);
        let mut map = line([0., -5.], [0., 5.]);
        map.labels[0].at = [0.7, 0.25];
        map.labels[0].anchor = Anchor::Start;
        let svg = render(&map, &theme);
        assert!((number(name(&svg), "y") - 3.6).abs() < 0.01);
        assert!(tick(&svg)[1][0] > 0.);
        let mut map = line([-5., -5.], [5., 5.]);
        map.labels[0].anchor = Anchor::Start;
        let svg = render(&map, &theme);
        let tip = tick(&svg)[1];
        assert!(tip[0] > 0. && (tip[0] + tip[1]).abs() < 0.01);
        assert!((number(name(&svg), "y") - 3.6 - tip[1]).abs() < 0.1);
        assert!((number(name(&svg), "x") - tip[0]).abs() < 6.);
    }

    #[test]
    fn reconsider_a_position_vacated_by_the_next_name() {
        let mut map = horizontal();
        map.labels[0].anchor = Anchor::Start;
        let mut other = map.labels[0].clone();
        other.station = "d".into();
        other.at = [0., -0.32];
        map.labels.push(other);
        map.stations.push(MapStation { id: "d".into(), at: [1.5, 0.], lines: vec![0] });
        map.tracks[0].points.insert(2, [1.5, 0.]);
        map.tracks.push(Track { points: vec![[-1., 0.2], [1., 0.2]], lines: vec![0] });
        let svg = render(&map, &Theme::light());
        assert!(tick(&svg)[1][1] < 0.);
        assert_eq!(number(name(&svg), "x"), 0.);
        assert!(name(&svg).starts_with(r#"x="0" y=""#));
        assert!(name(&svg).split_once('>').unwrap().0.contains(r#"text-anchor="middle""#));
    }

    #[test]
    fn passing_lanes_force_the_outer_side_or_a_dot() {
        let mut map = Map { stop_marker: crate::StopMarker::Tick, ..fixture() };
        map.labels[1].at[1] = 0.8;
        let svg = render(&map, &Theme::light());
        let [a, b] = tick(&svg);
        assert_eq!(a, [160., -6.4]);
        assert!(b[1] < a[1]);
        assert!(svg.contains(r#"data-station="a"><circle cx="0" cy="0" r="5.25""#));
        map.stations[1].lines = vec![2];
        assert!(stop(&render(&map, &Theme::light())).contains("<circle"));
    }

    #[test]
    fn switch_name_and_tick_together_or_keep_the_dot() {
        let mut map = horizontal();
        map.lines.push(map.lines[0].clone());
        map.lines[1].id = "2".into();
        for y in [-0.2, 0.2] {
            map.tracks.push(Track { points: vec![[-1., y], [1., y]], lines: vec![1] });
            let svg = render(&map, &Theme::light());
            if y < 0. {
                assert!(tick(&svg)[1][1] > 0. && number(name(&svg), "y") > 0.);
            } else {
                assert!(stop(&svg).contains("<circle"));
            }
        }
        let mut map = horizontal();
        let mut blocker = map.labels[0].clone();
        blocker.station = "c".into();
        blocker.at = [0., -0.2];
        map.labels.push(blocker);
        let svg = render(&map, &Theme::light());
        assert!(tick(&svg)[1][1] > 0.);
        assert_eq!(name(&svg).matches(">Bay</text>").count(), 2);
    }

    #[test]
    fn dark_portrait_bilingual_and_key_use_the_same_mark() {
        let mut map = line([0., -5.], [0., 5.]);
        map.labels[0].at = [0.8, 0.25];
        map.labels[0].anchor = Anchor::Start;
        map.labels[0].text = vec!["湾".into(), "Bay".into()];
        map.labels[0].bilingual = true;
        map.aspect = Some(crate::AspectFit::new(0.72, 0.72));
        let svg = render(&map, &Theme::dark());
        assert!(svg.split_once(r#"id="legend""#).unwrap().1.contains(r#"class="tick""#));
        assert!(tick(&svg)[1][0] > 0.);
        let mut spans = name(&svg).split("<tspan ").skip(1);
        let a = spans.next().unwrap();
        let b = spans.next().unwrap();
        assert!((number(a, "y") - 0.8 * 12. + number(b, "y") + 0.2 * number(b, "font-size")).abs() < 0.02);
    }

    #[test]
    fn saved_marker_choice_only_affects_schematics() {
        let mut map = serde_json::to_value(horizontal()).unwrap();
        let paint = |value: &serde_json::Value| render(&serde_json::from_value(value.clone()).unwrap(), &Theme::light());
        for style in ["classic", "transit", "schematic"] {
            map["style"] = style.into();
            map["stop_marker"] = "dot".into();
            let dots = paint(&map);
            map["stop_marker"] = "tick".into();
            let ticks = paint(&map);
            if style == "schematic" {
                assert!(stop(&dots).contains("<circle") && !dots.contains(r#"class="tick""#));
                assert!(stop(&ticks).contains("<path"));
            } else {
                assert_eq!(ticks, dots);
            }
        }
    }
}

mod two_circles {
    use super::*;

    fn symbol<'a>(svg: &'a str, id: &str) -> &'a str {
        svg.split_once(&format!(r#"data-station="{id}">"#)).unwrap().1.split_once("</g>").unwrap().0
    }

    fn circle(tag: &str, u: f64, large: bool, dark: bool) {
        let (outer, width) = if large { (1.2, 0.35) } else { (0.6, 0.22) };
        let (face, edge) = if dark { ("#14181f", "#eceae4") } else { ("#ffffff", "#1b2430") };
        assert!(tag.starts_with("<circle ") && tag.matches("/>").count() == 1, "{tag}");
        for attr in [
            format!(r#"r="{}""#, Num((outer - width / 2.) * u)),
            format!(r#"stroke-width="{}""#, Num(width * u)),
            format!(r#"fill="{face}""#),
            format!(r#"stroke="{edge}""#),
        ] {
            assert!(tag.contains(&attr), "{attr} missing in {tag}");
        }
    }

    #[test]
    fn ordinary_stops_ignore_line_lightness() {
        for color in ["#ffff00", "#112233"] {
            let mut map = fixture();
            map.lines[0].color = color.into();
            let svg = render(&map, &Theme::light());
            circle(symbol(&svg, "b"), 5.12, false, false);
        }
    }

    #[test]
    fn dark_rings_share_the_paper_and_light_outline() {
        let svg = render(&fixture(), &Theme::dark());
        for (id, large) in [("a", true), ("b", false), ("d", true)] {
            circle(symbol(&svg, id), 5.12, large, true);
        }
    }

    #[test]
    fn centred_on_two_three_and_four_lanes_in_any_direction() {
        for n in 2..=4 {
            for end in [[5., 0.], [0., 5.], [5., 5.], [-5., 5.]] {
                let mut map = fixture();
                map.labels.clear();
                map.stations.truncate(2);
                map.stations[1].at = end;
                let lines: Vec<_> = (0..n).collect();
                for s in &mut map.stations {
                    s.lines.clone_from(&lines);
                }
                for (i, line) in map.lines.iter_mut().enumerate() {
                    line.color = format!("#11223{i}");
                }
                map.tracks = vec![Track { points: vec![[0., 0.], end], lines }];
                let svg = render(&map, &Theme::light());
                let a = symbol(&svg, "a");
                circle(a, 5.12, true, false);
                assert!(a.contains(r#"cx="0" cy="0""#), "{a}");
            }
        }
    }

    #[test]
    fn ticks_change_only_ordinary_stops() {
        let mut map = fixture();
        map.stop_marker = crate::StopMarker::Tick;
        let svg = render(&map, &Theme::light());
        assert!(symbol(&svg, "b").contains(r#"class="tick""#));
        for id in ["a", "c", "d"] {
            circle(symbol(&svg, id), 5.12, true, false);
        }
    }

    #[test]
    fn walks_run_once_below_both_centres_even_when_touching() {
        for x in [0.25, 0.3072, 1., 3.] {
            let mut map = passage();
            map.stations[1].at[0] = x;
            for point in &mut map.tracks[1].points {
                point[0] = x;
            }
            for marker in [crate::StopMarker::Dot, crate::StopMarker::Tick] {
                map.stop_marker = marker;
                let svg = render(&map, &Theme::light());
                let layer = svg.split_once(r#"id="stations""#).unwrap().1.split_once(r#"id="termini""#).unwrap().0;
                assert_eq!(layer.matches("<path ").count(), 1);
                assert!(layer.find("<path ").unwrap() < layer.find("<circle ").unwrap());
                assert!(!layer.contains("dasharray"));
                for attr in
                    [format!(r#"d="M0 0L{} 0""#, Num(40. * x)), r##"stroke="#1b2430""##.into(), r#"stroke-width="2.2""#.into()]
                {
                    assert!(layer.contains(&attr), "{layer}");
                }
                for id in ["a", "b"] {
                    circle(symbol(layer, id), 5.12, true, false);
                }
            }
        }
    }

    #[test]
    fn keys_show_only_station_interchange_and_walk() {
        for (name, words) in [
            ("Metro", ["Station", "Interchange", "Walking transfer"]),
            ("地铁", ["车站", "换乘站", "步行换乘"]),
            ("みなと", ["駅", "乗換駅", "徒歩連絡"]),
            ("Метро", ["Станция", "Пересадка", "Пешеходный переход"]),
        ] {
            let mut map = passage();
            map.name = name.into();
            let svg = render(&map, &Theme::light());
            let legend = svg.split_once(r#"id="legend""#).unwrap().1;
            for word in words {
                assert!(legend.contains(&format!(">{word}</text>")));
            }
            for word in ["终点站", "終点", "Terminus", "Конечная"] {
                assert!(!legend.contains(&format!(">{word}</text>")));
            }
            let icons: Vec<_> = legend
                .match_indices("<circle ")
                .map(|(i, _)| legend[i..].split_once("/>").unwrap().0.to_owned() + "/>")
                .collect();
            assert_eq!(icons.len(), 4);
            for (i, icon) in icons.iter().enumerate() {
                circle(icon, 7.68, i != 0, false);
            }
        }
    }

    #[test]
    fn a_heavy_pen_keeps_the_key_circles_apart() {
        let mut map = passage();
        map.ink_scale = Some(2.2);
        let svg = render(&map, &Theme::light());
        let legend = svg.split_once(r#"id="legend""#).unwrap().1;
        let number = |tag: &str, key: &str| {
            let (_, rest) = tag.split_once(&format!(r#" {key}=""#)).unwrap();
            rest.split_once('"').unwrap().0.parse::<f64>().unwrap()
        };
        let circles: Vec<_> = legend
            .match_indices("<circle ")
            .map(|(i, _)| legend[i..].split_once("/>").unwrap().0)
            .map(|tag| (number(tag, "cy"), number(tag, "r") + number(tag, "stroke-width") / 2.))
            .collect();
        for pair in circles[..3].array_windows() {
            let [(a, r), (b, s)] = *pair;
            assert!(b - a > r + s, "{circles:?}");
        }
    }

    #[test]
    fn name_clearance_uses_the_outer_edge_including_rotated_rows() {
        let mut map = fixture();
        let paint = StationInk::new(&mut map, 0.3);
        for (i, r) in [(0, 1.2), (1, 0.6), (3, 1.2)] {
            for angle in [0., -45.] {
                let mut l = map.labels[1].clone();
                l.at = map.stations[i].at;
                l.angle = angle;
                l.anchor = Anchor::Start;
                paint.adjust(i, &mut l);
                let d = crate::label::row_ink(&l, 0.3)[0].distance2(paint.center(i)).sqrt() / 0.128;
                assert!(d >= r && d <= r + 0.55, "{i} {angle} {d}");
            }
        }
    }
}

fn attribution_map() -> Map {
    let mut map = fixture();
    map.stations.truncate(2);
    map.stations[0].lines = vec![0];
    map.tracks.clear();
    map.labels.truncate(1);
    map.labels[0].text = vec!["東西".into()];
    map.labels[0].at = [1.8, 0.09];
    map
}

#[test]
fn attribution_measures_ink_ratio_even_when_owner_is_nearer() {
    let mut map = attribution_map();
    let stats = name_stats(&map);
    assert_eq!(stats["ambiguous_count"], 1);
    let item = &stats["ambiguous"][0];
    assert_eq!(item["station"], "a");
    assert_eq!(item["other"], "b");
    assert!((item["ratio"].as_f64().unwrap() - 1.5 / 1.9).abs() < 1e-6);
    assert_eq!(stats["unclear"], serde_json::json!([]));
    map.labels[0].at[0] = 1.5;
    assert_eq!(name_stats(&map)["ambiguous_count"], 0);
}

#[test]
fn attribution_excludes_walks_and_split_platforms() {
    let mut map = attribution_map();
    map.labels[0].at[0] = 2.0;
    map.links.push([1, 0]);
    assert_eq!(name_stats(&map)["unclear"], serde_json::json!([]));
    assert_eq!(name_stats(&map)["ambiguous_count"], 0);
    map.links.clear();
    map.station_groups.push(vec![0, 1]);
    assert_eq!(name_stats(&map)["ambiguous_count"], 0);
}

#[test]
fn attribution_checks_level_midpoint_along_a_diagonal() {
    let mut map = attribution_map();
    map.stations[1].at = [2., 2.];
    map.tracks.push(crate::model::Track { points: vec![[0., 0.], [2., 2.]], lines: vec![0] });
    map.labels[0].text = vec!["東西南北東西南北東西南北".into()];
    map.labels[0].at = [2., 0.49];
    let stats = name_stats(&map);
    assert_eq!(stats["ambiguous"][0]["along"], "b");
    assert!(stats["ambiguous"][0]["ratio"].as_f64().unwrap() < 0.62);
}
