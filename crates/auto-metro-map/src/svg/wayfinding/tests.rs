use super::*;
use crate::Style;

fn straight(n: usize, length: f64, step: f64) -> Map {
    let mut map = Map { style: Style::Schematic, ..Map::default() };
    let scale = 0.16 / 1.25;
    for i in 0..n {
        let id = (i + 1).to_string();
        map.lines.push(MapLine { id, color: ["#008000", "#0000ff", "#fc0000"][i].into(), ..Default::default() });
        let y = i as f64 * step * scale;
        let points = vec![[0., y], [length * scale, y]];
        for &at in &points {
            map.stations.push(MapStation { id: map.stations.len().to_string(), at, lines: vec![i] });
        }
        map.tracks.push(Track { points, lines: vec![i] });
    }
    map
}

fn rectangles(svg: &str) -> Vec<Rect> {
    let Some((_, group)) = svg.split_once(r#"<g id="wayfinding">"#) else { return vec![] };
    group
        .split("<rect ")
        .skip(1)
        .map(|tag| {
            let attr = |name: &str| {
                tag.split_once(&format!(r#" {name}=""#)).unwrap().1.split('"').next().unwrap().parse::<f64>().unwrap()
            };
            let min = [attr("x"), attr("y")];
            Rect { min, max: along(min, [attr("width"), attr("height")], 1.) }
        })
        .collect()
}

#[test]
fn straight_uses_the_small_terminal_artwork_and_a_single_sign() {
    let map = straight(1, 260., 0.);
    let report = measure(&map);
    let line = &report.lines[0];
    assert_eq!(line.added, 1);
    assert!((line.before.unwrap() - 130.).abs() < 0.01);
    assert!((line.after.unwrap() - 65.).abs() < 0.01);
    let theme = Theme::default();
    let svg = render(&map, &theme);
    let rect = rectangles(&svg)[0];
    assert!(((rect.max[1] - rect.min[1]) / report.width - 0.8 * 2.7).abs() < 0.002);
    assert!((0.4..=1.).contains(&(rect.nearest([rect.center()[0], 0.])[1].abs() / report.width - 0.5)));
    assert!(svg.contains(r#"aria-label="1""#));
    assert!(!svg.contains(">Line number</text>"));
    let opt: RenderOptionsWithLegend = serde_json::from_str(r#"{"midline_badges":false}"#).unwrap();
    let old = render_with(&map, &theme, &opt);
    let view = |xml: &str| xml.split_once("viewBox=\"").unwrap().1.split('"').next().unwrap().to_owned();
    assert_eq!(view(&old), view(&svg));
    assert!(!old.contains("wayfinding") && !old.contains(">Line number</text>"));
    assert_eq!(render_with(&map, &theme, &opt.with_midline_badges(true)), svg);
}

#[test]
fn short_or_already_covered_lines_get_nothing() {
    for len in [2., 80., 179.] {
        let map = straight(1, len, 0.);
        assert_eq!(measure(&map).lines[0].added, 0);
    }
    let map = straight(1, 990., 0.);
    assert_eq!(measure(&map).lines[0].added, 3);
}

#[test]
fn three_parallel_lanes_keep_their_order_and_clearances() {
    let map = straight(3, 240., 6.);
    let svg = render(&map, &Theme::default());
    let rects = rectangles(&svg);
    assert_eq!(rects.len(), 3);
    for (i, r) in rects.iter().enumerate() {
        assert!((r.center()[0] - rects[0].center()[0]).abs() < 0.02);
        if i > 0 {
            assert!(r.min[1] > rects[i - 1].max[1]);
        }
        for j in 0..3 {
            let p = [r.center()[0], j as f64 * 6. * 5.12];
            let gap = distance(p, r.nearest(p)) / 5.12 - 0.5;
            if i == j {
                assert!((0.4..=1.).contains(&gap))
            } else {
                assert!(gap >= 1.5)
            }
        }
    }
}

#[test]
fn three_services_on_one_strand_form_an_ordered_row() {
    let mut map = straight(1, 260., 0.);
    for id in ["2", "3"] {
        map.lines.push(MapLine { id: id.into(), ..map.lines[0].clone() });
    }
    map.tracks[0].lines = vec![0, 1, 2];
    for station in &mut map.stations {
        station.lines = vec![0, 1, 2];
    }
    let svg = render(&map, &Theme::default());
    let rects = rectangles(&svg);
    assert_eq!(rects.len(), 3);
    for pair in rects.windows(2) {
        assert!(pair[0].max[0] < pair[1].min[0] && pair[1].min[0] - pair[0].max[0] < 5.12);
        assert!((pair[0].min[1] - pair[1].min[1]).abs() < 0.02);
    }
}

#[test]
fn a_name_blocks_one_side_and_is_never_moved() {
    let mut map = straight(1, 260., 0.);
    map.labels.push(Label {
        station: "0".into(),
        at: [260. * 0.064, 0.38],
        text: vec!["Adjacent".into()],
        anchor: Anchor::Middle,
        ..Default::default()
    });
    let theme = Theme::default();
    let old = render_with(&map, &theme, &RenderOptions::default().with_midline_badges(false));
    let svg = render(&map, &theme);
    let labels = |s: &str| s.split_once("id=\"labels\"").unwrap().1.split_once("</g>").unwrap().0.to_owned();
    assert_eq!(labels(&old), labels(&svg));
    let badges = rectangles(&svg);
    assert_eq!(badges.len(), 1);
    assert!(badges[0].max[1] < 0.);
}

#[test]
fn a_straight_must_hold_the_full_badge() {
    let mut map = straight(1, 200., 0.);
    map.lines[0].short = "X".repeat(256);
    assert_eq!(measure(&map).lines[0].added, 0);
}

#[test]
fn crossing_distances_follow_the_lane_and_lab_is_d65() {
    assert!((delta_e(lab(Color([0; 3])), lab(Color([255; 3]))) - 100.).abs() < 0.001);
    let mut map = straight(2, 260., 6.);
    map.lines[1].color = "#008100".into();
    let mid = 130. * 0.128;
    for i in 0..2 {
        let at = [mid, if i == 0 { -mid } else { mid }];
        map.stations[i + 2].at = at;
        map.tracks[1].points[i] = at;
    }
    let report = measure(&map);
    let e = report.pairs[0].encounter.as_ref().unwrap();
    assert!(e.gap < 0.001);
    assert!(e.before.iter().all(|d| d.unwrap() > 129.));
    assert!(e.after.iter().all(|d| d.unwrap() <= 30.));
}

#[test]
fn ring_without_termini_counts_the_closing_arc() {
    let mut map = straight(1, 80., 0.);
    let d = 80. * 0.128;
    map.tracks[0].points = vec![[0., 0.], [d, 0.], [d, d], [0., d], [0., 0.]];
    let report = measure(&map);
    let l = &report.lines[0];
    assert_eq!(l.before, None);
    assert!(l.length > 310. && l.length < 320.);
    assert_eq!(l.added, 2);
    assert!(l.after.unwrap() <= 90.);
}

#[test]
fn branch_paths_meet_at_the_junction_and_ignore_unconnected_crossings() {
    let mut routes = Vec::new();
    let a = [0., 0.];
    let b = [100., 0.];
    let c = [100., 80.];
    let d = [180., 0.];
    for ends in [[a, b], [b, c], [b, d]] {
        let mut path = Trace::new(&ends, ends[0]);
        path.record(ends[1], 0.);
        path.finish(&mut routes, &[0]);
    }
    let route = &mut routes[0];
    route.terminal(key(a));
    let base = route.coverage(&[]);
    assert_eq!(route.worst(&base), 180.);
    let extra = route.coverage(&[Site { edge: 1, offset: 10. }]);
    assert_eq!(route.worst(&extra), 90.);
    let ends = [[50., -10.], [50., 10.]];
    let mut path = Trace::new(&ends, ends[0]);
    path.record(ends[1], 0.);
    path.finish(&mut routes, &[0]);
    assert!(routes[0].worst(&routes[0].coverage(&[])).is_infinite());
}
