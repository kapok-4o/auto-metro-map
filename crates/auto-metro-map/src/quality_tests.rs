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
