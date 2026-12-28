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
            net.stations.push(Station { id: id.clone(), lon: at[0], lat: -at[1], ..Station::default() });
            map.stations.push(MapStation { id, at, ..MapStation::default() });
        }
        let mut hops = BTreeMap::<Pair, Vec<usize>>::new();
        for (i, path) in paths.iter().enumerate() {
            let id = i.to_string();
            net.lines.push(Line { id: id.clone(), paths: vec![path.iter().map(usize::to_string).collect()], ..Line::default() });
            map.lines.push(MapLine { id, ..MapLine::default() });
            for &s in *path {
                map.stations[s].lines.push(i);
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
    assert_eq!(c.report().parallel_crossings, 1);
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
    assert_eq!(row.half, [0.5, 0.2]);
    let mut c = Case::straight();
    c.label(0, [0.5, 0.36]);
    assert_eq!(c.report().label_track_overlaps, 0);
    assert_eq!(measure_with_text_size(&c.net, &c.graph, &c.map, 0.4).label_track_overlaps, 1);
}
