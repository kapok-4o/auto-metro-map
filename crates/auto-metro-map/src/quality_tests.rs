use super::*;
use crate::{
    graph,
    model::{Line, MapLine, MapStation, Station, Track},
};

struct Case {
    net: Network,
    graph: Graph,
    map: Map,
}

impl Case {
    // Build the drawing directly so a change to routing or label placement
    // cannot silently change what a test is measuring.
    fn new(points: &[Point], paths: &[&[usize]]) -> Self {
        let mut net = Network::default();
        let mut map = Map::default();
        for (i, &at) in points.iter().enumerate() {
            let id = i.to_string();
            net.stations.push(Station { id: id.clone(), name: "駅A".into(), lon: at[0], lat: -at[1], ..Station::default() });
            map.stations.push(MapStation { id, at, ..MapStation::default() });
        }
        let mut hops = BTreeMap::<Pair, Vec<usize>>::new();
        for (i, path) in paths.iter().enumerate() {
            let id = i.to_string();
            net.lines.push(Line { id: id.clone(), paths: vec![path.iter().map(usize::to_string).collect()], ..Line::default() });
            map.lines.push(MapLine { id, ..MapLine::default() });
            for &s in *path {
                if map.stations[s].lines.last() != Some(&i) {
                    map.stations[s].lines.push(i);
                }
            }
            for w in path.windows(2) {
                hops.entry(pair(w[0], w[1])).or_default().push(i);
            }
        }
        let mut ends = Vec::new();
        for ([a, b], lines) in hops {
            ends.push([a, b]);
            map.tracks.push(Track { points: vec![points[a], points[b]], lines });
        }
        // Built by hand, so these cases do not depend on how the graph stage cuts track.
        let nodes = points.iter().zip(&map.stations).enumerate();
        let nodes = nodes.map(|(i, (&at, s))| graph::Node { station: Some(i), at, lines: s.lines.clone() }).collect();
        let edges = map.tracks.iter().zip(ends).map(|(t, ends)| graph::Edge { ends, lines: t.lines.clone() }).collect();
        Self { net, graph: Graph { nodes, edges, ..Graph::default() }, map }
    }

    fn straight() -> Self {
        Self::new(&[[0., 0.], [2., 0.], [4., 0.]], &[&[0, 1, 2]])
    }

    fn label(&mut self, id: usize, at: Point) {
        self.map.labels.push(Label { station: id.to_string(), text: vec!["駅A".into()], at, ..Label::default() });
    }

    fn report(&self) -> Report {
        measure_network(&self.net, &self.graph, &self.map)
    }

    fn paper(&self, page_cells: Point) -> PaperMetrics {
        let before = serde_json::to_vec(&self.map).unwrap();
        let size = page_cells.map(|d| d * crate::svg::DEFAULT_SCALE);
        let metrics = Centre::from_graph(&self.net, &self.graph).measure(&self.map, size);
        assert_eq!(serde_json::to_vec(&self.map).unwrap(), before);
        metrics
    }
}

fn clean_report(stations: usize, hops: usize) -> Report {
    Report { stations, hops, labelled: stations, horizontal_ratio: 1., worst_detour: 1., spacing: 1., ..Report::default() }
}

#[test]
fn each_hard_error_has_one_key_and_costs_a_thousand_points() {
    type Inject = fn(&mut Report);
    let cases: &[(&str, Inject)] = &[
        ("missing_stations", |r| r.missing_stations = 1),
        ("duplicate_stations", |r| r.duplicate_stations = 1),
        ("extra_stations", |r| r.extra_stations = 1),
        ("wrong_station_lines", |r| r.wrong_station_lines = 1),
        ("wrong_labels", |r| r.wrong_labels = 1),
        ("missing_hops", |r| r.missing_hops = 1),
        ("extra_hops", |r| r.extra_hops = 1),
        ("off_axis_segments", |r| r.off_axis_segments = 1),
        ("station_hits", |r| r.station_hits = 1),
        ("track_overlaps", |r| r.track_overlaps = 1),
        ("false_crossings", |r| r.false_crossings = 1),
        ("touching_corners", |r| r.touching_corners = 1),
        ("label_track_overlaps", |r| r.label_track_overlaps = 1),
        ("label_marker_overlaps", |r| r.label_marker_overlaps = 1),
        ("label_label_overlaps", |r| r.label_label_overlaps = 1),
        ("ambiguous_labels", |r| r.ambiguous_labels = 1),
        ("ambiguous_continuations", |r| r.ambiguous_continuations = 1),
        ("acute_angles", |r| r.acute_angles = 1),
        ("wrong_station_order", |r| r.wrong_station_order = 1),
    ];
    let mut clean = clean_report(3, 2);
    clean.finish();
    assert_eq!(clean.score, 100.);
    assert_eq!(clean.hard_errors().next(), None);

    for &(key, inject) in cases {
        let mut r = clean.clone();
        inject(&mut r);
        r.finish();
        assert_eq!(r.hard_errors().collect::<Vec<_>>(), [(key, 1)], "{key}");
        assert_eq!(r.hard_violations, 1, "{key}");
        assert_eq!(clean.score - r.score, 1000., "{key}");
    }
}

#[test]
fn hard_penalties_count_occurrences_across_categories() {
    let mut r = Report { missing_hops: 2, extra_hops: 1, ..clean_report(3, 2) };
    r.finish();
    assert_eq!(r.hard_violations, 3);
    assert_eq!(r.score, -2900.);
}

#[test]
fn bends_transfers_missing_names_and_lane_changes_have_separate_costs() {
    let mut r = Report { bends: 6, bends_at_interchanges: 4, labelled: 7, parallel_crossings: 3, ..clean_report(10, 12) };
    r.finish();
    // The four transfer bends are already in the six bends, and incur a surcharge.
    // 100 - 18 × 6/18 - 4 × 4/16 - 10 × 3/10 - 4 × 3/15 = 89.2.
    assert!((r.score - 89.2).abs() < 1e-10, "score = {}", r.score);
}

#[test]
fn detours_ring_spacing_and_direction_use_their_own_scales() {
    let mut r = Report {
        worst_detour: 2.,
        detours_over_1_5: 2,
        ring_error: 22.5,
        spacing: 2.,
        direction_error: 60.,
        ..clean_report(8, 8)
    };
    r.finish();
    // 100 - 6 × 1/2 - 6 × 2/10 - 15 × 1/3 - 14 × 1/2 - 12 × 60/180 = 79.8.
    assert!((r.score - 79.8).abs() < 1e-10, "score = {}", r.score);
}

#[test]
fn tilted_names_are_weighted_by_coverage_and_flips_by_hops() {
    let mut r = Report { labelled: 6, horizontal_ratio: 4. / 6., label_flips: 2, ..clean_report(8, 6) };
    r.finish();
    // Two missing names, two tilted names and two flips cost 2.5, 0.75 and 0.5.
    assert!((r.score - 96.25).abs() < 1e-10, "score = {}", r.score);
}

#[test]
fn diagnostics_do_not_change_the_score() {
    let mut base = Report { bends: 2, ..clean_report(3, 2) };
    base.finish();
    for (key, mut r) in [
        ("ring_symmetry", Report { ring_symmetry: 0.25, ..base.clone() }),
        ("ring_centres", Report { ring_centres: 1., ..base.clone() }),
        ("short_bends", Report { short_bends: 1, ..base.clone() }),
        ("near_parallel", Report { near_parallel: 1.5, ..base.clone() }),
        ("added_crossings", Report { added_crossings: 1, ..base.clone() }),
    ] {
        r.finish();
        assert_eq!(r.score, base.score, "{key}");
        assert_eq!(r.hard_violations, 0, "{key}");
        assert_eq!(r.hard_errors().next(), None, "{key}");
    }
}

#[test]
fn score_is_finite_without_stations_or_hops() {
    let mut r = Report::default();
    r.finish();
    assert!(r.score.is_finite());
    assert_eq!(r.score, 100.);
}

#[test]
fn clean_map_and_reordered_tracks() {
    let mut c = Case::straight();
    for i in 0..3 {
        c.label(i, [2.0 * i as f64, 1.0]);
    }
    c.map.stations.reverse();
    c.map.tracks.reverse();
    c.map.tracks[0].points.reverse();
    let r = c.report();
    assert_eq!(r.hard_violations, 0);
    assert_eq!((r.hops, r.bends, r.labelled), (2, 0, 3));
    assert_eq!((r.horizontal_ratio, r.on_axis, r.spacing, r.worst_detour, r.score), (1., 1., 1., 1., 100.));
}

#[test]
fn missing_station_even_at_equal_count() {
    let mut c = Case::straight();
    c.map.stations[1].id = "0".into();
    assert_eq!(c.report().missing_stations, 1);
}

#[test]
fn missing_hop_even_if_graph_drops_it() {
    let mut c = Case::straight();
    c.graph.edges.clear();
    c.map.tracks.pop();
    assert_eq!(c.report().missing_hops, 1);
}

#[test]
fn extra_hop_in_place_of_another() {
    let mut c = Case::straight();
    c.map.tracks[1] = c.map.tracks[0].clone();
    let r = c.report();
    assert_eq!((r.missing_hops, r.extra_hops), (1, 1));
}

#[test]
fn off_axis_segment() {
    let c = Case::new(&[[0., 0.], [2., 1.]], &[&[0, 1]]);
    assert_eq!(c.report().off_axis_segments, 1);
    assert!(c.report().score < 0.);
}

#[test]
fn station_hit_includes_the_whole_bundle() {
    let mut c = Case::new(&[[0., 0.], [4., 0.], [2., 0.35], [2., 2.]], &[&[0, 1], &[0, 1], &[2, 3]]);
    assert_eq!(c.report().station_hits, 1);
    c.map.stations[2].at[1] = 0.37;
    c.map.tracks[1].points[0] = c.map.stations[2].at;
    assert_eq!(c.report().station_hits, 0);
}

#[test]
fn express_lanes_share_a_platform_only_with_their_own_bundle() {
    let mut c = Case::new(&[[0., 0.], [2., 0.], [4., 0.]], &[&[0, 1, 2], &[0, 1, 2]]);
    c.net.lines[1].paths[0].remove(1);
    c.graph.nodes[1].lines.pop();
    c.map.stations[1].lines.pop();
    assert_eq!(c.report().station_hits, 0);
    assert_eq!(measure(&c.graph, &c.map).station_hits, 0);
    c.map.tracks.push(Track { lines: vec![1], points: vec![[0., 0.], [4., 0.]] });
    assert_eq!(c.report().station_hits, 1);
}

#[test]
fn a_nearer_station_counts_once_per_name_and_ties_are_allowed() {
    let mut c = Case::straight();
    c.label(0, [1., 1.]);
    c.map.labels[0].anchor = Anchor::Middle;
    let good = c.report();
    assert_eq!(good.ambiguous_labels, 0);
    c.map.labels[0].at[0] += 0.01;
    let bad = c.report();
    assert_eq!((bad.ambiguous_labels, bad.hard_violations), (1, 1));
    assert_eq!(good.score - bad.score, HARD);
    c.map.labels[0].text.push("ABC".into());
    assert_eq!(c.report().ambiguous_labels, 1);
}

#[test]
fn an_intervening_track_can_confuse_a_name_without_touching_it() {
    let mut c = Case::new(&[[0., 0.], [4., 0.], [-4., 1.], [4., 1.]], &[&[0, 1], &[2, 3]]);
    c.label(0, [0., 2.]);
    let r = c.report();
    assert_eq!((r.ambiguous_labels, r.label_track_overlaps, r.label_marker_overlaps), (1, 0, 0));
    c.map.labels[0].at[1] = -2.;
    assert_eq!(c.report().ambiguous_labels, 0);
}

#[test]
fn the_owners_track_is_not_an_intervening_line() {
    let mut c = Case::new(&[[0., 0.], [4., 0.]], &[&[0, 1]]);
    c.label(0, [1., 0.]);
    let r = c.report();
    assert_eq!((r.ambiguous_labels, r.label_track_overlaps), (0, 1));
    c.map.tracks[0].points.insert(1, [0.5, 0.]);
    assert_eq!(c.report().ambiguous_labels, 0);
}

#[test]
fn an_intervening_marker_counts_once_without_touching_the_name() {
    let mut c = Case::new(&[[0., 0.], [4., 0.], [0., 0.45]], &[&[0, 1]]);
    c.label(0, [0., 1.]);
    c.map.labels[0].anchor = Anchor::Middle;
    let r = c.report();
    assert_eq!((r.ambiguous_labels, r.label_marker_overlaps), (1, 0));
}

#[test]
fn flips_compare_neighbours_on_one_straight_stretch() {
    let mut c = Case::straight();
    c.label(0, [0., 1.]);
    c.label(1, [2., 1.]);
    c.label(2, [4., 1.]);
    let good = c.report();
    c.map.labels[1].at[1] = -1.;
    let changed = c.report();
    assert_eq!((changed.label_flips, changed.hard_violations), (2, 0));
    assert!(changed.score < good.score);
    c.map.labels[1].angle = 45.;
    assert_eq!(c.report().label_flips, 2);
    c.map.labels[1].at[1] = 1.;
    c.map.tracks[0].points.reverse();
    assert_eq!(c.report().label_flips, 2);
    c.net.links.push(["1".into(), "2".into()]);
    assert_eq!(c.report().label_flips, 0);
}

#[test]
fn flips_stop_at_a_corner_or_a_missing_label() {
    let mut c = Case::new(&[[0., 0.], [2., 0.], [2., 2.]], &[&[0, 1, 2]]);
    c.label(0, [0., 1.]);
    c.label(1, [3., -1.]);
    c.label(2, [1., 2.]);
    assert_eq!(c.report().label_flips, 0);
    let mut c = Case::straight();
    c.label(0, [0., 1.]);
    c.label(2, [4., -1.]);
    assert_eq!(c.report().label_flips, 0);
}

#[test]
fn only_through_bends_at_transfers_get_an_extra_cost() {
    let points = [[0., 0.], [2., 0.], [2., 2.], [4., 0.]];
    let c = Case::new(&points, &[&[0, 1, 2], &[1, 3]]);
    let r = c.report();
    assert_eq!((r.bends, r.bends_at_interchanges), (1, 1));
    let ordinary = Case::new(&points[..3], &[&[0, 1, 2]]).report();
    assert_eq!((ordinary.bends, ordinary.bends_at_interchanges), (1, 0));
    let shared = Case::new(&points[..3], &[&[0, 1, 2], &[0, 1, 2]]).report();
    assert_eq!(shared.bends_at_interchanges, 1);
    assert!(shared.score < ordinary.score);
    let straight = Case::new(&points, &[&[0, 1, 3], &[1, 2]]).report();
    assert_eq!(straight.bends_at_interchanges, 0);
}

#[test]
fn overlapping_tracks() {
    let c = Case::new(&[[0., 0.], [4., 0.], [1., 0.], [3., 0.]], &[&[0, 1], &[3, 2]]);
    assert_eq!(c.report().track_overlaps, 1);
}

#[test]
fn added_services_do_not_excuse_unrelated_crossings() {
    let mut c = Case::new(&[[0., 0.], [6., 0.], [2., -2.], [2., 2.], [4., -2.], [4., 2.]], &[&[0, 1], &[2, 3], &[4, 5]]);
    // Both vertical services are north of the horizontal one in the input.
    c.graph.nodes[3].at[1] = -1.;
    c.graph.nodes[5].at[1] = -1.;
    assert_eq!(c.report().false_crossings, 2);
    c.map.lines[2].added = true;
    c.map = serde_json::from_slice(&serde_json::to_vec(&c.map).unwrap()).unwrap();
    c.map.tracks.reverse();
    let strict = c.report();
    assert_eq!((strict.added_crossings, strict.false_crossings, strict.hard_violations), (0, 2, 2));
    c.map.lines[2].added = false;
    let r = measure_preview(&c.net, &c.graph, &c.map, 0.3, &["2"]);
    assert_eq!((r.added_crossings, r.false_crossings, r.hard_violations), (1, 1, 1));
}

#[test]
fn only_one_real_crossing_is_allowed() {
    let mut c = Case::new(&[[0., 1.], [4., 1.], [1., 0.], [3., 2.]], &[&[0, 1], &[2, 3]]);
    assert_eq!(c.report().hard_violations, 0);
    c.map.tracks[1].points = vec![[1., 0.], [1., 2.], [2., 2.], [2., 0.], [3., 0.], [3., 2.]];
    assert_eq!(c.report().false_crossings, 2);
    for n in &mut c.graph.nodes {
        if n.station == Some(3) {
            n.at[1] = 0.;
        }
    }
    assert_eq!(c.report().false_crossings, 3);
}

#[test]
fn label_on_track() {
    let mut c = Case::straight();
    c.label(0, [1., 0.31]);
    assert_eq!(c.report().label_track_overlaps, 1);
    c.map.labels[0].at[1] = 0.33;
    assert_eq!(c.report().label_track_overlaps, 0);
}

#[test]
fn label_on_marker() {
    let mut c = Case::straight();
    c.label(0, [-0.6, 0.]);
    assert_eq!(c.report().label_marker_overlaps, 1);
}

#[test]
fn rotated_labels_touch_only_on_second_row() {
    let mut c = Case::straight();
    c.label(0, [0., 2.]);
    c.label(1, [0.8, 2.2]);
    c.map.labels[1].anchor = Anchor::End;
    c.map.labels[1].angle = 90.;
    assert_eq!(c.report().label_label_overlaps, 0);
    c.map.labels[1].text.push("B".into());
    let r = c.report();
    assert_eq!(r.label_label_overlaps, 1);
    assert_eq!(r.horizontal_ratio, 0.5);
}

#[test]
fn sharp_turn_at_a_station() {
    let c = Case::new(&[[0., 0.], [2., 0.], [1., 1.]], &[&[0, 1, 2]]);
    let r = c.report();
    assert_eq!((r.bends, r.bends_over_90, r.acute_angles), (1, 1, 1));
}

#[test]
fn reversed_cyclic_order() {
    let mut c = Case::new(&[[0., 0.], [1., 0.], [0., 1.], [-1., 0.]], &[&[1, 0, 2], &[0, 3]]);
    assert_eq!(c.report().hard_violations, 0);
    c.map.stations[2].at = [0., -1.];
    c.map.tracks[1].points[1] = [0., -1.];
    assert_eq!(c.report().wrong_station_order, 1);
}

#[test]
fn lanes_are_compared_in_direction_of_travel() {
    let mut c = Case::new(&[[0., 0.], [2., 0.], [4., 0.]], &[&[0, 1, 2], &[2, 1, 0]]);
    c.map.tracks[1].points.reverse();
    let r = c.report();
    assert_eq!((r.parallel_crossings, r.station_swaps, r.between_station_swaps), (1, 1, 0));
    c.map.tracks[1].lines.reverse();
    assert_eq!(c.report().parallel_crossings, 0);
    c.map.tracks[1].lines.pop();
    assert_eq!(c.report().missing_hops, 1);
}

#[test]
fn bad_geometry_and_indices_do_not_panic() {
    let mut c = Case::straight();
    c.map.tracks[0].points.clear();
    c.map.tracks[1].lines = vec![usize::MAX];
    c.map.stations[1].at[0] = f64::NAN;
    c.graph.edges[0].ends = [usize::MAX, 0];
    assert!(c.report().hard_violations > 0);
    assert!(measure(&c.graph, &c.map).hard_violations > 0);
    assert!(measure(&Graph::default(), &Map::default()).score.is_finite());
}

#[test]
fn lanes_at_a_fork_follow_their_exits() {
    let mut c = Case::new(&[[0., 0.], [2., 0.], [3., -1.], [3., 1.]], &[&[0, 1, 2], &[0, 1, 3]]);
    assert_eq!(c.report().parallel_crossings, 0);
    c.map.tracks[0].lines.reverse();
    assert_eq!(c.report().parallel_crossings, 1);
    c.map.tracks[0].points.reverse();
    assert_eq!(c.report().parallel_crossings, 0);
}

#[test]
fn paper_longest_tenth_rounds_up_after_ten_distinct_hops() {
    let points = [0., 1., 2., 4., 7., 11., 16., 22., 29., 37., 46., 65.].map(|x| [x, 0.]);
    let path = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
    let sorted = [1., 2., 3., 4., 5., 6., 7., 8., 9., 11., 19.];
    // Ten hops: 11 / ((5 + 6) / 2). Eleven hops: ((19 + 11) / 2) / 6.
    for (hops, middle, ratio) in [(10, 5.5, 2.), (11, 6., 2.5)] {
        assert_eq!(median(&sorted[..hops]), Some(middle));
        let mut c = Case::new(&points[..=hops], &[&path[..=hops], &[1, 0]]);
        // The first course is 5 + 1 + 5, despite its one-cell chord.
        c.map.tracks[0].points = vec![[0., 0.], [0., 5.], [1., 5.], [1., 0.]];
        assert_eq!(c.paper([80., 20.]).long_hop_ratio, ratio, "{hops} hops");

        // A longer return course (10 + 1 + 10) must neither replace the
        // shorter one nor contribute another hop, in either track order.
        c.map.tracks[0].lines = vec![0];
        c.map.tracks.push(Track { points: vec![[1., 0.], [1., -10.], [0., -10.], [0., 0.]], lines: vec![1] });
        assert_eq!(c.paper([80., 20.]).long_hop_ratio, ratio, "{hops} hops plus return");
        c.map.tracks.reverse();
        assert_eq!(c.paper([80., 20.]).long_hop_ratio, ratio, "{hops} hops reversed");
    }
}

#[test]
fn paper_has_no_ratio_without_finite_hop_lengths() {
    assert_eq!(median(&[]), None);
    let mut c = Case::new(&[[0., 0.], [1., 0.]], &[&[0, 1]]);
    // Both legs are finite, but their sum overflows.
    c.map.tracks[0].points.insert(1, [0., f64::MAX]);
    assert_eq!(c.paper([8., 6.]).long_hop_ratio, 0.);
}

#[test]
fn paper_triangle_share_uses_both_page_dimensions() {
    let [a, b, c] = [[1., 1.], [3., 4.], [5., 1.]];
    let triangle = Case::new(&[a, b, c], &[]);
    // Base 4 and height 3 give six square cells.
    assert_eq!(triangle.paper([4., 3.]).centre_area, 0.5);
    assert_eq!(triangle.paper([8., 3.]).centre_area, 0.25);
    assert_eq!(triangle.paper([8., 6.]).centre_area, 0.125);
    assert_eq!(triangle.paper([2., 2.]).centre_area, 1.);
    assert_eq!(triangle.paper([0., 6.]).centre_area, 0.);

    let duplicate = Case::new(&[b, c, a, b], &[]);
    assert_eq!(duplicate.paper([8., 6.]).centre_area, 0.125);
    let collinear = Case::new(&[a, b, [5., 7.]], &[]);
    assert_eq!(collinear.paper([8., 6.]).centre_area, 0.);
}

#[test]
fn paper_centre_uses_station_ids_for_ties_and_filters_at_three_transfers() {
    let points = [4., 3., 0., -1., -3., -4.].map(|x| [x, 0.]);
    let local = [0, 1, 2, 3, 4, 5];
    // With two transfers all six stops compete for five places. Stations
    // 2 and 3 tie at radius 4. From 2, stations 0 and 5 tie for last place.
    let check = |c: &Case, expected: &[&str]| {
        let centre = Centre::from_graph(&c.net, &c.graph);
        assert_eq!((centre.at, centre.radius), (points[2], 4.));
        let mut ids: Vec<_> = centre.indices(&c.map).into_iter().map(|i| c.map.stations[i].id.as_str()).collect();
        ids.sort_unstable();
        assert_eq!(ids, expected);
    };
    let cases: &[(&[usize], &[&str])] = &[(&[0, 5], &["0", "1", "2", "3", "4"]), (&[0, 2, 5], &["0", "2", "5"])];
    for &(express, expected) in cases {
        let mut c = Case::new(&points, &[&local, express]);
        check(&c, expected);
        c.graph.nodes.reverse();
        for edge in &mut c.graph.edges {
            edge.ends = edge.ends.map(|i| points.len() - 1 - i);
        }
        c.map.stations.reverse();
        check(&c, expected);
    }
}

#[test]
fn paper_centre_rounds_half_of_eleven_transfers_up_to_six() {
    let points = [0., 1., 2., 3., 4., 5., 20., 40., 60., 80., 100.].map(|x| [x, 0.]);
    let local = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
    let c = Case::new(&points, &[&local, &local]);
    let centre = Centre::from_graph(&c.net, &c.graph);
    assert_eq!(centre.indices(&c.map), [0, 1, 2, 3, 4, 5]);
    assert_eq!(centre.radius, 3.);
}

#[test]
fn paper_centre_includes_walk_transfers_but_excludes_distant_ordinary_stops() {
    let points = [[0., 0.], [1., -1.], [3., -1.], [4., 0.], [20., 3.]];
    let mut c = Case::new(&points, &[&[0, 1, 2, 3, 4]]);
    c.graph.links = vec![[0, 1], [2, 3]];
    assert_eq!(Centre::from_graph(&c.net, &c.graph).indices(&c.map), [0, 1, 2, 3]);
    // The trapezoid has parallel sides 4 and 2, one cell apart.
    assert_eq!(c.paper([6., 4.]).centre_area, 0.125);
}

#[test]
fn detours_and_spacing_use_whole_hops() {
    let mut c = Case::straight();
    c.map.tracks[0].points = vec![[0., 0.], [0., 1.], [2., 1.], [2., 0.]];
    let r = c.report();
    assert_eq!((r.worst_detour, r.detours_over_1_5, r.spacing), (2., 1, 2.));
    assert_eq!((r.bends, r.acute_angles), (3, 0));
    c.map.tracks[0].points = vec![[0., 0.], [0., 0.5], [2., 0.5], [2., 0.]];
    assert_eq!(c.report().detours_over_1_5, 0);
    let c = Case::new(&[[0., 0.], [2., 1.]], &[&[0, 1]]);
    assert_eq!(c.report().worst_detour, 1.);
}

#[test]
fn transfer_bearings_skip_ordinary_stations() {
    let mut c = Case::new(&[[0., 0.], [1., 0.], [2., 0.], [0., 1.], [2., 1.]], &[&[0, 1, 2], &[0, 3], &[2, 4]]);
    for s in &mut c.map.stations {
        s.at = [-s.at[1], s.at[0]];
    }
    for t in &mut c.map.tracks {
        for p in &mut t.points {
            *p = [-p[1], p[0]];
        }
    }
    let r = c.report();
    assert_eq!(r.hard_violations, 0);
    assert_eq!(r.direction_error, 90.);
}

#[test]
fn ring_turns_include_the_closure_in_both_directions() {
    let points = [[1., 0.], [3., 0.], [4., 1.], [4., 3.], [3., 4.], [1., 4.], [0., 3.], [0., 1.]];
    let c = Case::new(&points, &[&[0, 7, 6, 5, 4, 3, 2, 1, 0]]);
    let r = c.report();
    assert_eq!((r.bends, r.ring_error, r.hard_violations), (8, 0., 0));
    assert_eq!(measure(&c.graph, &c.map).ring_error, 0.);
    let square = Case::new(&[[0., 0.], [2., 0.], [2., 2.], [0., 2.]], &[&[0, 1, 2, 3, 0]]);
    assert_eq!(square.report().ring_error, 45.);
}

#[test]
fn a_loop_with_a_return_trip_has_no_turn_at_its_terminus() {
    let points = [[-2., 0.], [0., 0.], [2., 0.], [2., 2.], [0., 2.]];
    let mut c = Case::new(&points, &[&[0, 1, 2, 3, 4, 1, 0]]);
    // The same service uses the tail twice but occupies a single lane.
    c.map.tracks[0].lines.dedup();
    let r = c.report();
    assert_eq!((r.bends, r.acute_angles, r.hard_violations), (4, 0, 0));
    // Keep the actual reversal in the middle of an out-and-back service.
    let back = Case::new(&points[..3], &[&[0, 1, 2, 1, 0]]);
    assert_eq!(back.report().acute_angles, 1);
}

#[test]
fn a_tail_is_excluded_from_ring_lengths() {
    let points = [[-5., 0.], [0., 0.], [4., 0.], [4., 2.], [0., 2.], [0., -2.]];
    let loop_only = Case::new(&points, &[&[1, 2, 3, 4, 1]]).report();
    let with_tail = Case::new(&points, &[&[0, 1, 4, 3, 2, 1, 5]]).report();
    assert!(loop_only.ring_error > 45.);
    assert_eq!(with_tail.ring_error, loop_only.ring_error);
    assert_eq!(Case::new(&points, &[&[0, 1, 2, 1, 0]]).report().ring_error, 0.);
}

#[test]
fn unequal_sides_cost_more_even_with_unit_station_intervals() {
    let points = [[0., 0.], [1., 0.], [2., 0.], [2., 1.], [1., 1.], [0., 1.]];
    let mut c = Case::new(&points, &[&[0, 1, 2, 3, 4, 5, 0]]);
    // Four right angles cost 45. Sides of 2, 1, 2, 1 have relative
    // deviation 1/3. Subdividing a track adds neither a corner nor a stop.
    assert_eq!(c.report().ring_error, 45. + 22.5 / 3.);
    c.map.tracks[0].points.insert(1, [0.25, 0.]);
    assert_eq!(c.report().ring_error, 45. + 22.5 / 3.);
}

#[test]
fn uneven_stop_spacing_costs_more_on_identical_sides() {
    let mut points = [[1., 0.], [2., 0.], [2., 1.], [2., 2.], [1., 2.], [0., 2.], [0., 1.], [0., 0.]];
    let paths: &[&[usize]] = &[&[0, 1, 2, 3, 4, 5, 6, 7, 0]];
    let even = Case::new(&points, paths).report();
    assert_eq!(even.ring_error, 45.);
    points[0][0] = 0.5;
    // Moving the first station changes two intervals by half a cell each.
    assert_eq!(Case::new(&points, paths).report().ring_error, even.ring_error + 22.5 / 8.);
}

#[test]
fn a_crossing_node_is_not_a_station_or_a_break_in_a_hop() {
    let mut c = Case::new(&[[0., 1.], [2., 1.], [1., 0.], [1., 2.]], &[&[0, 1], &[2, 3]]);
    let center = [1., 1.];
    c.graph.nodes.push(graph::Node { at: center, ..Default::default() });
    for i in 0..2 {
        let mut edge = c.graph.edges[i].clone();
        c.graph.edges[i].ends[1] = 4;
        edge.ends[0] = 4;
        c.graph.edges.push(edge);
        let mut track = c.map.tracks[i].clone();
        c.map.tracks[i].points[1] = center;
        track.points[0] = center;
        track.points.reverse();
        c.map.tracks.push(track);
    }
    // The crossing is explicit even if the geographic chords miss each other.
    c.graph.nodes[2].at = [3., 0.];
    c.graph.nodes[3].at = [3., 2.];
    for r in [c.report(), measure(&c.graph, &c.map)] {
        assert_eq!((r.hard_violations, r.stations, r.hops, r.bends), (0, 4, 2, 0));
        assert_eq!(r.spacing, 1.);
    }
}

#[test]
fn self_crossing_and_reversal_are_not_ordinary_bends() {
    let mut c = Case::new(&[[0., 0.], [2., 0.]], &[&[0, 1]]);
    c.map.tracks[0].points = vec![[0., 0.], [2., 2.], [0., 2.], [2., 0.]];
    assert_eq!(c.report().false_crossings, 1);
    c.map.tracks[0].points = vec![[0., 0.], [3., 0.], [3., 0.], [2., 0.]];
    let r = c.report();
    assert_eq!((r.acute_angles, r.track_overlaps), (1, 1));
}

#[test]
fn blank_and_duplicate_labels_do_not_raise_coverage() {
    let mut c = Case::straight();
    c.label(0, [0., 1.]);
    c.label(0, [0., 2.]);
    c.label(1, [0., 3.]);
    c.map.labels[2].text = vec!["  ".into()];
    c.label(99, [0., 4.]);
    assert_eq!(c.report().labelled, 1);
}

#[test]
fn matching_uses_line_ids_and_checks_each_shared_service() {
    let mut c = Case::new(&[[0., 0.], [1., 0.], [2., 0.]], &[&[0, 1, 2], &[0, 1]]);
    c.map.lines.reverse();
    for s in &mut c.map.stations {
        for i in &mut s.lines {
            *i = 1 - *i;
        }
    }
    for t in &mut c.map.tracks {
        for id in &mut t.lines {
            *id = 1 - *id;
        }
    }
    assert_eq!(c.report().hard_violations, 0);
    c.map.tracks[1].lines[0] = 0;
    let r = c.report();
    assert_eq!((r.missing_hops, r.extra_hops), (1, 1));
}

#[test]
fn a_spurious_service_cannot_displace_the_correct_hop() {
    let mut c = Case::straight();
    let mut copy = c.map.tracks[0].clone();
    copy.lines.push(usize::MAX);
    c.map.tracks.push(copy);
    for _ in 0..2 {
        let report = c.report();
        assert_eq!((report.missing_hops, report.extra_hops), (0, 1));
        c.map.tracks.reverse();
    }
}

#[test]
fn labels_for_missing_stations_do_not_count() {
    let mut c = Case::straight();
    c.label(2, [4., 1.]);
    c.map.stations.pop();
    assert_eq!((c.report().labelled, c.report().missing_stations), (0, 1));
}

#[test]
fn text_size_and_mixed_widths_follow_the_baseline_anchor() {
    let l = Label { text: vec!["東A京".to_string()], anchor: Anchor::Middle, at: [0., 0.], angle: -45., ..Default::default() };
    let row = Row::new(&l, 0, &l.text[0], 0.4).unwrap();
    assert_eq!(row.half, [0.54, 0.2]);
    let mut c = Case::straight();
    c.label(0, [0.5, 0.36]);
    assert_eq!(c.report().label_track_overlaps, 0);
    assert_eq!(measure_with_text_size(&c.net, &c.graph, &c.map, 0.4).label_track_overlaps, 1);
}

#[test]
fn short_return_to_heading_across_stations_counts_once_per_course() {
    let make = |gap| Case::new(&[[0., 0.], [1., 0.], [1., gap], [3., gap]], &[&[0, 1, 2, 3], &[3, 2, 1, 0]]);
    let mut c = make(3.);
    c.map.tracks[1].points.insert(1, [1., 1.]);
    assert_eq!(c.report().kinks, 1);
    assert_eq!(measure(&c.graph, &c.map).kinks, 1);
    assert_eq!(make(3.01).report().kinks, 0);
    let mut c = Case::new(&[[0., 0.], [3., 1.]], &[&[0, 1]]);
    c.map.tracks[0].points = vec![[0., 0.], [1., 0.], [2., 1.], [3., 1.]];
    assert_eq!(c.report().kinks, 1);
    c.map.tracks[0].points = vec![[0., 0.], [4., 0.], [4., 1.], [3., 1.]];
    assert_eq!(c.report().kinks, 0);
}

#[test]
fn tangencies_are_hard_even_at_a_reference_crossing() {
    let mut c = Case::new(&[[-3., 0.], [3., 0.], [-2., 2.], [2., 2.]], &[&[0, 1], &[2, 3]]);
    c.map.tracks[0].points.insert(1, [0., 0.]);
    c.map.tracks[1].points.insert(1, [0., 0.]);
    let r = c.report();
    assert_eq!((r.touching_corners, r.false_crossings, r.hard_violations), (1, 0, 1));
    c.graph.nodes[3].at[1] = -2.;
    assert_eq!(c.report().touching_corners, 1);
    c.map.tracks[1].points[2][1] = -2.;
    c.map.stations[3].at[1] = -2.;
    assert_eq!(c.report().hard_violations, 0);
    let c = Case::new(&[[-1., 0.], [0., 0.], [1., 1.], [0., -1.]], &[&[0, 1, 2], &[1, 3]]);
    assert_eq!(c.report().touching_corners, 0);
}

#[test]
fn walk_loops_use_only_distinct_drawn_edges() {
    let mut c = Case::new(&[[0., 0.], [2., 0.], [2., 2.], [0., 2.]], &[&[0, 1, 2, 3]]);
    c.map.links = vec![[0, 1], [1, 2], [2, 3], [1, 0], [3, 3], [2, usize::MAX]];
    assert_eq!(c.report().walk_triangles, 0);
    c.map.links.push([3, 0]);
    assert_eq!(c.report().walk_triangles, 1);
    c.map.links.push([0, 2]);
    assert_eq!(c.report().walk_triangles, 2);
    let mut c = Case::straight();
    c.map.links = vec![[0, 1], [1, 2], [2, 0]];
    assert_eq!(c.report().walk_triangles, 0);
}

#[test]
fn missing_names_separate_transfers_and_termini_from_ordinary_stops() {
    let mut c = Case::straight();
    assert_eq!((c.report().missing_important_names, c.report().missing_ordinary_names), (2, 1));
    c.net.links.push(["0".into(), "1".into()]);
    c.label(0, [0., 1.]);
    c.label(2, [4., 1.]);
    assert_eq!((c.report().missing_important_names, c.report().missing_ordinary_names), (1, 0));
    c.label(1, [2., 1.]);
    assert_eq!(c.report().missing_important_names, 0);
    let ring = Case::new(&[[0., 0.], [2., 0.], [2., 2.], [0., 2.]], &[&[0, 1, 2, 3, 0]]);
    assert_eq!(ring.report().missing_important_names, 0);
    let transfer = Case::new(&[[0., 0.], [2., 0.], [4., 0.], [2., 2.], [2., -2.]], &[&[0, 1, 2], &[3, 1, 4]]);
    assert_eq!(transfer.report().missing_important_names, 5);
}

#[test]
fn slanted_names_require_vertical_track_and_side_changes_ignore_angle() {
    let mut c = Case::new(&[[0., 0.], [0., 2.], [0., 4.]], &[&[0, 1, 2]]);
    for i in 0..3 {
        c.label(i, [1., 2. * i as f64]);
    }
    assert_eq!(c.report().slanted_on_vertical, 0);
    c.map.labels[1].angle = -45.;
    let r = c.report();
    assert_eq!((r.slanted_on_vertical, r.side_switches, r.label_flips), (1, 0, 2));
    c.map.tracks[1].points.reverse();
    c.map.labels[1].at[0] = -2.;
    assert_eq!(c.report().side_switches, 2);
    c.map.labels.remove(1);
    assert_eq!(c.report().side_switches, 0);
    let mut c = Case::straight();
    c.label(1, [2., -1.]);
    c.map.labels[0].angle = 45.;
    assert_eq!(c.report().slanted_on_vertical, 0);
}

#[test]
fn previous_strokes_skip_distant_pairs_and_keep_both_search_margins() {
    let stroke = |x, y, radius| {
        let segment = Segment([x - 2., y], [x + 2., y]);
        Stroke { run: 0, part: 0, segment, radius, bounds: segment.bounds(radius) }
    };
    let mut strokes: Vec<_> = (0..128).map(|i| stroke(i as f64 * 8., 0., 0.125)).collect();
    // The first query just touches the one-cell search box. The next
    // bundle reaches farther than one cell, all the way to the first stroke.
    strokes.extend([stroke(0., 1.125, 0.125), stroke(0., 1.375, 1.25)]);
    let mut index = StrokeIndex::new(&strokes);
    for i in 0..128 {
        assert_eq!(index.previous(i).count(), 0);
    }
    assert_eq!(index.previous(128).collect::<Vec<_>>(), [0]);
    assert_eq!(index.previous(129).collect::<Vec<_>>(), [0, 128]);
}

#[test]
fn runs_resolve_both_markers_of_a_split_station() {
    let mut c = Case::straight();
    // The incoming track ends at the first marker and the outgoing one starts at the second.
    c.map.tracks[1].points[0] = [3., 0.];
    let markers = vec![(0, [0., 0.]), (1, [2., 0.]), (2, [4., 0.]), (1, [3., 0.])];
    let runs = runs(&c.map, &[0], &Lines::new(), markers, &mut Report::default());
    let hops: BTreeSet<_> = runs.iter().filter_map(Run::hop).collect();
    assert_eq!(hops, BTreeSet::from([[0, 1], [1, 2]]));
}

// The fixtures below have one run per hop and only straight, two-point
// tracks. Check every pair without the index, in the original run order.
fn check_track_pairs(c: &Case, preview: &[usize]) -> Report {
    let added: Lines = preview.iter().copied().collect();
    let ids: Vec<_> = preview.iter().map(|&i| c.net.lines[i].id.as_str()).collect();
    let actual = measure_preview(&c.net, &c.graph, &c.map, 0.3, &ids);
    let reference = Reference::new(Some(&c.net), &c.graph, &c.map);
    let markers = c.map.stations.iter().enumerate().map(|(i, s)| (i, s.at)).collect();
    let lines = line_indices(Some(&c.net), &c.map);
    let runs = runs(&c.map, &lines, &added, markers, &mut Report::default());
    let strokes = measure_courses(&runs, 1., &mut Report::default());
    let mut index = StrokeIndex::new(&strokes);
    let mut expected = Report::default();
    for (j, s) in c.map.stations.iter().enumerate() {
        let marker = Segment(s.at, s.at).bounds(MARKER);
        let mut candidates = Vec::new();
        for (i, a) in strokes.iter().enumerate() {
            if marker.intersects(a.bounds) {
                candidates.push(i);
                if !runs[a.run].ends.contains(&Some(j)) && a.segment.distance(s.at) <= MARKER + a.radius + EPS {
                    expected.station_hits += 1;
                }
            }
        }
        assert_eq!(index.query(marker, strokes.len()).collect::<Vec<_>>(), candidates);
    }
    for (i, &a) in strokes.iter().enumerate() {
        let left = &runs[a.run];
        let mut candidates = Vec::new();
        for (j, &b) in strokes[..i].iter().enumerate() {
            let nearby = a.segment.bounds(1.).intersects(b.bounds);
            if nearby || a.bounds.intersects(b.bounds) {
                candidates.push(j);
            }
            if nearby {
                expected.near_parallel += parallel_length(a, b);
            }
            if !a.bounds.intersects(b.bounds) {
                continue;
            }
            let right = &runs[b.run];
            match a.segment.contact(b.segment, a.radius + b.radius) {
                Contact::None => {}
                Contact::Overlap => expected.track_overlaps += 1,
                Contact::Point(_) if left.ends.iter().any(|s| right.ends.contains(s)) => {}
                Contact::Point(p) if touching(left, a.part, right, b.part, p) => expected.touching_corners += 1,
                Contact::Point(_) if left.added || right.added => expected.added_crossings += 1,
                Contact::Point(_) => expected.false_crossings += usize::from(!real_crossing(&reference, left, right)),
            }
        }
        assert_eq!(index.previous(i).collect::<Vec<_>>(), candidates);
    }
    assert_eq!(actual.station_hits, expected.station_hits);
    assert_eq!(actual.track_overlaps, expected.track_overlaps);
    assert_eq!(actual.touching_corners, expected.touching_corners);
    assert_eq!(actual.added_crossings, expected.added_crossings);
    assert_eq!(actual.false_crossings, expected.false_crossings);
    assert_eq!(actual.near_parallel.to_bits(), expected.near_parallel.to_bits());
    actual
}

#[test]
fn indexed_pairs_match_naive_contacts_and_preview_crossings() {
    let points = [[-8., 0.], [8., 0.], [8., 3.], [-1., 0.], [-2., 0.], [4., -1.], [4., 1.], [2., 0.], [2., 2.]];
    let mut c = Case::new(&points, &[&[0, 1], &[1, 2], &[3, 4], &[5, 6], &[7, 8]]);
    c.graph.nodes[6].at[1] = -0.5;
    let r = check_track_pairs(&c, &[]);
    assert_eq!((r.track_overlaps, r.touching_corners, r.false_crossings), (1, 1, 1));
    let r = check_track_pairs(&c, &[3]);
    assert_eq!((r.added_crossings, r.false_crossings), (1, 0));
}

#[test]
fn indexed_pairs_match_naive_parallel_sum_at_ink_and_cell_boundaries() {
    for gap in [LINE_WIDTH - EPS, LINE_WIDTH, LINE_WIDTH + 2. * EPS, 1. - 2. * EPS, 1., 1. + EPS] {
        let points = [[-10., 0.], [10., 0.], [5.3, gap], [-3.1, gap], [-6., 0.48], [1.2, 0.48], [-9.1, -0.6], [0.1, -0.6]];
        let mut c = Case::new(&points, &[&[0, 1], &[2, 3], &[4, 5], &[6, 7]]);
        for _ in 0..4 {
            check_track_pairs(&c, &[]);
            c.map.tracks.rotate_left(1);
        }
    }
}

#[test]
fn parallel_length_clips_reversed_and_split_tracks_and_excludes_touching_ink() {
    let make = |gap| Case::new(&[[0., 0.], [4., 0.], [6., gap], [1., gap]], &[&[0, 1], &[2, 3]]);
    let mut c = make(0.5);
    c.map.tracks[1].points.insert(1, [2., 0.5]);
    assert_eq!(c.report().near_parallel, 3.);
    for gap in [0., 0.1, LINE_WIDTH, 1., 2.] {
        assert_eq!(make(gap).report().near_parallel, 0.);
    }
    let shared = Case::new(&[[0., 0.], [4., 0.]], &[&[0, 1], &[1, 0]]);
    assert_eq!(shared.report().near_parallel, 0.);
}

#[test]
fn line_spacing_weights_lines_equally_and_uses_distance_along_track() {
    let mut c = Case::new(&[[0., 0.], [2., 0.], [4., 0.], [0., 4.], [1., 4.], [6., 4.]], &[&[0, 1, 2], &[3, 4, 5]]);
    let r = c.report();
    assert_eq!((r.spacing_median, r.spacing_worst), (3., 5.));
    c.map.tracks[2].points = vec![[0., 4.], [0., 6.], [1., 6.], [1., 4.]];
    let r = c.report();
    assert_eq!((r.spacing_median, r.spacing_worst), (1., 1.));
}

#[test]
fn sample_centers_keep_the_original_rounding() {
    for (origin, step) in [(-19.3, 0.13), (-0.125, 7.0 / 160.)] {
        let centers: [f64; 160] = sample_centers(origin, step);
        for (i, center) in centers.into_iter().enumerate() {
            let expected = origin + (i as f64 + 0.5) * step;
            assert_eq!(center.to_bits(), expected.to_bits(), "sample {i}");
        }
    }
}

// These drawings have known bounds and single-line tracks. Check every
// sample against the drawing without clipping ranges or reusing coordinates.
fn naive_empty_area(map: &Map, lo: Point, hi: Point) -> f64 {
    let step = scale(sub(hi, lo), 1. / 160.);
    let mut rows = Vec::new();
    for label in &map.labels {
        let size = label.size(Options::default().text_size);
        for (i, text) in label.text.iter().enumerate() {
            rows.push(Row::new(label, i, text, size).unwrap());
        }
    }
    let mut empty = 0;
    for y in 0..160 {
        for x in 0..160 {
            let p = [lo[0] + (x as f64 + 0.5) * step[0], lo[1] + (y as f64 + 0.5) * step[1]];
            if map.stations.iter().all(|s| norm(sub(p, s.at)) - MARKER > 2.)
                && map
                    .tracks
                    .iter()
                    .all(|t| t.points.array_windows().all(|&[a, b]| Segment(a, b).distance(p) - LINE_WIDTH / 2. > 2.))
                && rows.iter().all(|r| r.distance(p) > 2.)
                && map.links.iter().all(|&[a, b]| Segment(map.stations[a].at, map.stations[b].at).distance(p) > 2.)
            {
                empty += 1;
            }
        }
    }
    empty as f64 / (160. * 160.)
}

#[test]
fn empty_area_matches_full_grid_on_thin_drawings() {
    for hi in [[472., -4.], [-4., 472.]] {
        let lo = [-12., -12.];
        let c = Case::new(&[add(lo, [MARKER; 2]), sub(hi, [MARKER; 2])], &[&[0, 1]]);
        assert_eq!(c.report().empty.to_bits(), naive_empty_area(&c.map, lo, hi).to_bits());
    }
}

#[test]
fn empty_area_matches_full_grid_with_slanted_rows_and_a_walk() {
    let mut c = Case::new(&[[-9.8, -9.8], [9.8, 9.8], [-6., 0.0625], [6., 0.0625]], &[]);
    c.label(0, [-6., -4.]);
    c.map.labels[0].angle = -45.;
    c.map.labels[0].text = vec!["West End".into(), "駅".into()];
    c.map.links.push([2, 3]);
    // The grid runs from -10 to 10 at intervals of 1/8. The centre
    // (0.0625, 2.0625) is exactly two cells above the walking link.
    let check = |c: &Case| {
        let actual = c.report().empty;
        assert_eq!(actual.to_bits(), naive_empty_area(&c.map, [-10.; 2], [10.; 2]).to_bits());
        actual
    };
    let at_limit = check(&c);
    for station in &mut c.map.stations[2..] {
        station.at[1] -= 1e-10;
    }
    assert!(check(&c) > at_limit);
}

#[test]
fn a_long_tail_opens_up_large_empty_areas() {
    let make = |x| Case::new(&[[0., 0.], [0., 10.], [3., 10.], [3., 0.], [x, 0.]], &[&[0, 1, 2, 3, 4]]);
    assert_eq!(make(3.5).report().empty, 0.);
    let r = make(50.).report();
    assert!(r.empty > 0.6 && r.empty < 1.);
    assert_eq!(measure(&Graph::default(), &Map::default()).empty, 0.);
}

#[test]
fn a_service_must_continue_straight_on_its_own_line() {
    let mut c = Case::new(&[[-2., 0.], [0., 0.], [0., 2.], [2., 0.]], &[&[0, 1, 2], &[1, 3]]);
    c.label(0, [-2., 1.]);
    c.label(1, [0., -1.]);
    assert_eq!(c.report().side_switches, 0);
    let mut c = Case::new(&[[-2., 0.], [0., 0.], [0., 2.], [2., 0.]], &[&[0, 1, 3], &[1, 2]]);
    c.label(0, [-2., 1.]);
    c.label(1, [0., -1.]);
    assert_eq!(c.report().side_switches, 1);
    assert_eq!(c.report().label_flips, 0);
}

#[test]
fn a_local_train_does_not_split_a_fast_trains_interval() {
    let mut c = Case::straight();
    assert_eq!(c.report().spacing_worst, 1.);
    c.net.lines[0].paths.push(vec!["0".into(), "2".into()]);
    assert_eq!(c.report().spacing_worst, 2.);
    c.map.tracks.pop();
    assert_eq!(c.report().spacing_worst, 1.);
}

#[test]
fn turning_at_a_crossing_is_not_enough_to_call_it_a_touch() {
    let mut c = Case::new(&[[-2., -2.], [2., 2.], [2., 0.], [0., 2.]], &[&[0, 1], &[2, 3]]);
    for track in &mut c.map.tracks {
        track.points.insert(1, [0., 0.]);
    }
    assert_eq!(c.report().hard_violations, 0);
    c.map.tracks[1].points[2] = [0., -2.];
    c.map.stations[3].at = [0., -2.];
    for track in &mut c.map.tracks {
        track.points.reverse();
    }
    assert_eq!(c.report().touching_corners, 1);
}

#[test]
fn parallel_diagonals_use_perpendicular_distance_and_along_track_length() {
    let c = Case::new(&[[0., 0.], [4., 4.], [2., 3.], [3., 4.]], &[&[0, 1], &[2, 3]]);
    assert!((c.report().near_parallel - 2f64.sqrt()).abs() < EPS);
}

#[test]
fn coincident_ends_need_a_real_transfer() {
    let c = Case::new(&[[-2., 0.], [0., 0.], [0., 0.], [2., 0.]], &[&[0, 1], &[2, 3]]);
    assert_eq!(c.report().touching_corners, 1);
    let c = Case::new(&[[-2., 0.], [0., 0.], [2., 0.]], &[&[0, 1], &[1, 2]]);
    assert_eq!(c.report().touching_corners, 0);
}

#[test]
fn station_multiplicity_and_stop_sets_are_independent_of_hops() {
    let mut c = Case::straight();
    c.map.stations.push(c.map.stations[1].clone());
    let r = c.report();
    assert_eq!((r.duplicate_stations, r.hard_violations), (1, 1));
    c.map.stations[3].id = "unknown".into();
    c.map.stations[3].at = [40., 10.];
    let r = c.report();
    assert_eq!((r.extra_stations, r.hard_violations), (1, 1));
    c.map.stations.pop();
    for lines in [vec![], vec![0, 0], vec![usize::MAX], vec![0, 1]] {
        c.map.stations[1].lines = lines;
        let r = c.report();
        assert_eq!((r.wrong_station_lines, r.hard_violations), (1, 1));
    }
}

#[test]
fn translated_and_wrapped_names_must_still_spell_the_station_name() {
    let mut c = Case::straight();
    c.net.stations[0].name = " West  End ".into();
    c.net.stations[0].names.insert("zh".into(), "西区公园".into());
    c.label(0, [0., 1.]);
    for (rows, faults) in
        [(vec!["West", "End"], 0), (vec!["西区", "公园"], 0), (vec!["WestEnd"], 1), (vec!["X"], 1), (vec![" "], 1)]
    {
        c.map.labels[0].text = rows.into_iter().map(String::from).collect();
        let r = c.report();
        assert_eq!((r.wrong_labels, r.hard_violations), (faults, faults));
    }
    c.map.labels.clear();
    assert_eq!(c.report().hard_violations, 0);
}

#[test]
fn a_line_can_run_close_to_itself_with_or_without_intermediate_stops() {
    for gap in [0.3, 0.5, 0.8] {
        let points = [[0., 0.], [4., 0.], [4., gap], [0., gap]];
        let c = Case::new(&points, &[&[0, 1, 2, 3]]);
        assert_eq!(c.report().near_parallel, 4.);
        let mut c = Case::new(&[points[0], points[3]], &[&[0, 1]]);
        c.map.tracks[0].points = points.to_vec();
        assert_eq!(c.report().near_parallel, 4.);
    }
}

#[test]
fn short_bends_use_whole_arms_and_count_the_corner_once() {
    let mut c = Case::new(&[[0., 0.], [0.5, 0.], [0.5, 0.5]], &[&[0, 1, 2], &[2, 1, 0]]);
    c.map.tracks[0].points.insert(1, [0.4, 0.]);
    assert_eq!(c.report().short_bends, 0);
    c.map.tracks[0].points[0] = [0.1, 0.];
    c.map.stations[0].at = [0.1, 0.];
    assert_eq!(c.report().short_bends, 1);
    let mut c = Case::new(&[[0., 0.], [0.4, 0.4]], &[&[0, 1]]);
    c.map.tracks[0].points.insert(1, [0.4, 0.]);
    let r = c.report();
    assert_eq!((r.short_bends, r.hard_violations), (1, 0));
}

#[test]
fn wide_names_use_the_same_width_and_leading_as_placement() {
    for name in ["WWWW", "iii ", "West End", "e\u{301}", "東京 A", "역", "🚆", "a\u{200b}b"] {
        assert_eq!(text::text_width(name, 0.3), crate::label::text_width(name, 0.3));
    }
    let mut c = Case::straight();
    for i in 0..2 {
        c.net.stations[i].name = "WWWW".into();
        c.label(i, [i as f64, -0.5]);
        c.map.labels[i].text = vec!["WWWW".into()];
        c.map.labels[i].anchor = Anchor::Middle;
    }
    for gap in [0.8, 0.9, 1.0] {
        c.map.labels[1].at[0] = gap;
        assert_eq!(c.report().label_label_overlaps, 1);
    }
    c.map.labels[1].at[0] = 1.128;
    assert_eq!(c.report().label_label_overlaps, 0);
    let row = Row::new(&c.map.labels[0], 1, "WWWW", 0.3).unwrap();
    assert!((row.center[1] - (-0.5 + 0.3 * (1.15 - 0.3))).abs() < EPS);
}

#[test]
fn horizontal_name_collisions_at_five_measured_baselines() {
    // Keep the baseline difference and alignment from each pair. Move
    // the right anchor to a gap between the old and new width thresholds.
    // The last column is the expected overlap in cells at size 0.3.
    for (left, right, anchor, dx, dy, overlap) in [
        ("Naturkundemuseum", "Rosenthaler Platz", Anchor::End, 5.151, -0.114378, 0.201),
        ("Northwood Hills", "Harrow & Wealdstone", Anchor::End, 5.196, 0.029594, 0.096),
        ("Saint-Ouen", "Porte de Clignancourt", Anchor::End, 4.692, 0.016806, 0.042),
        ("Museumsquartier", "Stadtpark", Anchor::Start, 2.370, 0.165, 0.120),
        ("Naka-okachimachi", "Shin-okachimachi", Anchor::Start, 2.499, 0.175903, 0.099),
    ] {
        let mut c = Case::new(&[[0., 0.], [dx, 0.]], &[&[0, 1]]);
        for (i, text) in [left, right].into_iter().enumerate() {
            c.net.stations[i].name = text.into();
            c.label(i, [dx * i as f64, -1. + dy * i as f64]);
            c.map.labels[i].text = vec![text.into()];
        }
        c.map.labels[1].anchor = anchor;
        let r = c.report();
        assert_eq!((r.label_label_overlaps, r.hard_violations), (1, 1), "{left}");
        c.map.labels[1].at[0] += overlap;
        assert_eq!(c.report().label_label_overlaps, 0, "{left}");
        c.map.labels[1].at[0] -= 0.0001;
        assert_eq!(c.report().label_label_overlaps, 1, "{left}");
    }
}

#[test]
fn original_track_in_a_preview_bundle_still_needs_a_real_crossing() {
    let mut c = Case::new(&[[0., 0.], [4., 0.], [2., -2.], [2., 2.]], &[&[0, 1], &[2, 3], &[2, 3]]);
    c.graph.nodes[3].at[1] = -1.;
    c.map.lines[1].added = true;
    c.map.lines[2].added = true;
    let r = measure_preview(&c.net, &c.graph, &c.map, 0.3, &["2"]);
    assert_eq!((r.false_crossings, r.added_crossings, r.hard_violations), (1, 0, 1));
    let r = measure(&c.graph, &c.map);
    assert_eq!((r.false_crossings, r.added_crossings), (1, 0));
}

#[test]
fn a_return_along_the_same_track_counts_only_the_interior_reversal() {
    let mut c = Case::new(&[[0., 0.], [3., 0.]], &[&[0, 1, 0]]);
    c.map.tracks[0].lines.dedup();
    let r = c.report();
    assert_eq!((r.acute_angles, r.bends_over_90, r.hard_violations), (1, 1, 1));
    c.net.lines[0].paths = vec![vec!["0".into(), "1".into()], vec!["1".into(), "0".into()]];
    assert_eq!(c.report().hard_violations, 0);
}

#[test]
fn preview_keeps_appended_stops_separate_from_merged_platforms() {
    let mut c = Case::new(&[[0., 0.], [4., 0.], [0., 0.], [2., -2.], [2., 2.]], &[&[0, 1], &[3, 4]]);
    // The original graph has two platforms at the first station.
    // Only the perpendicular service and its stops are new.
    c.net.lines[0].paths[0].insert(1, "2".into());
    c.graph.nodes.truncate(2);
    c.graph.edges.truncate(1);
    c.graph.node_of = vec![Some(0), Some(1), Some(0)];
    c.map.stations.remove(2);
    let strict = measure_preview(&c.net, &c.graph, &c.map, 0.3, &[]);
    assert_eq!((strict.stations, strict.false_crossings, strict.hard_violations), (4, 1, 1));
    let explicit = measure_preview(&c.net, &c.graph, &c.map, 0.3, &["1"]);
    for report in [explicit, c.report()] {
        assert_eq!((report.stations, report.added_crossings, report.hard_violations), (4, 1, 0));
    }
}

#[test]
fn an_unmarked_cut_is_measured_separately_from_a_station_swap() {
    let mut c = Case::new(&[[0., 0.], [4., 0.], [2., -2.], [2., 2.]], &[&[0, 1], &[0, 1], &[0, 1], &[2, 3]]);
    for i in 0..2 {
        let mut half = c.map.tracks[i].clone();
        c.map.tracks[i].points[1] = [2., 0.];
        half.points[0] = [2., 0.];
        half.lines.reverse();
        c.map.tracks.push(half);
    }
    let report = c.report();
    assert_eq!((report.between_station_swaps, report.station_swaps), (3, 0));
    c.map.tracks[2].lines.reverse();
    assert_eq!(c.report().between_station_swaps, 0);
}

#[test]
fn ring_diagnostics_use_the_outline_and_worst_pair() {
    // The inner square is shifted by (3,4) relative to the outer one.
    // The third ring is a right triangle. Either reflection overlaps
    // half its area, making the intersection one third of the union.
    let points = [
        [2., 3.],
        [4., 3.],
        [4., 5.],
        [2., 5.],
        [-10., -10.],
        [10., -10.],
        [10., 10.],
        [-10., 10.],
        [-1., -1.],
        [3., -1.],
        [-1., 3.],
    ];
    let report = Case::new(&points, &[&[0, 1, 2, 3, 0], &[4, 5, 6, 7, 4], &[8, 9, 10, 8]]).report();
    assert_eq!(report.ring_shapes.len(), 3);
    assert!((report.ring_symmetry - 1. / 3.).abs() < EPS);
    assert!((report.ring_centres - 2.5).abs() < EPS);
    let straight = Case::straight().report();
    assert_eq!((straight.ring_symmetry, straight.ring_centres), (1., 0.));
}

#[test]
fn reflected_fill_includes_interstation_bends_but_excludes_the_spur() {
    // A four by four square with a two by one notch in the top.
    // Left-right reflection is exact. Top-bottom excludes both notches.
    let points = [[0., 0.], [4., 0.], [4., 4.], [0., 4.], [-8., 0.]];
    let mut c = Case::new(&points, &[&[4, 0, 1, 2, 3, 0]]);
    c.map.tracks[0].points = vec![points[0], [1., 0.], [1., 1.], [3., 1.], [3., 0.], points[1]];
    let report = c.report();
    assert_eq!(report.ring_shapes[0].centre, [2., 2.]);
    assert_eq!(report.ring_centres, 0.);
    assert!((report.ring_symmetry - 12. / 16.).abs() < EPS);
}

#[test]
fn two_circles_check_each_station_radius_at_the_ink_edge() {
    let mut c = Case::straight();
    c.map.style = crate::Style::Schematic;
    for (i, r) in [(0, 1.2), (1, 0.6)] {
        for (offset, hits) in [(-0.002, 1), (0.002, 0)] {
            c.map.labels.clear();
            c.label(i, [c.map.stations[i].at[0], -0.06 - r * 0.128 - offset]);
            assert_eq!(c.report().label_marker_overlaps, hits, "{i} {offset}");
        }
    }
}
