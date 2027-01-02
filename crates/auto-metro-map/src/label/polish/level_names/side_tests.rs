use super::*;
use crate::{
    graph::{Edge, Node},
    model::{Line, MapLine, MapStation, Track},
};

// Start with a complete typeset sheet and known left/right offsets. Keep
// routing, station spacing and the font independent of the search upstream.
fn network(stops: &[[f64; 3]], paths: &[&[usize]], horizontal: bool) -> (Network, Graph, Map) {
    let mut graph = Graph::default();
    let mut net = Network::default();
    let mut map = Map::default();
    let word = if horizontal { "MMMMMM" } else { "M" };
    for (i, &[x, y, delta]) in stops.iter().enumerate() {
        let at = [x, y];
        let id = i.to_string();
        net.stations.push(Station { id: id.clone(), name: word.into(), ..Default::default() });
        graph.nodes.push(Node { at, station: Some(i), lines: vec![] });
        graph.node_of.push(Some(i));
        map.stations.push(MapStation { at, id: id.clone(), lines: vec![] });
        let (at, anchor) = if horizontal {
            ([x, y + delta + 0.09], Anchor::Middle)
        } else {
            ([x + delta, y + 0.09], if delta < 0. { Anchor::End } else { Anchor::Start })
        };
        map.labels.push(Label { station: id, at, anchor, text: vec![word.into()], ..Default::default() });
    }
    for (line, path) in paths.iter().enumerate() {
        let id = format!("L{line}");
        net.lines.push(Line { id: id.clone(), paths: vec![path.iter().map(usize::to_string).collect()], ..Default::default() });
        map.lines.push(MapLine { id, ..Default::default() });
        for &i in *path {
            graph.nodes[i].lines.push(line);
            map.stations[i].lines.push(line);
        }
        for &[a, b] in path.array_windows() {
            graph.edges.push(Edge { ends: [a, b], lines: vec![line] });
            map.tracks.push(Track { points: vec![map.stations[a].at, map.stations[b].at], lines: vec![line] });
        }
    }
    (net, graph, map)
}

fn finish_sheet(stops: &[[f64; 3]], paths: &[&[usize]], horizontal: bool) -> Map {
    let (net, graph, map) = network(stops, paths, horizontal);
    let word = &net.stations[0].name;
    let options = Options::classic();
    let report = quality::measure_geometry(&net, &graph, &map, options.text_size);
    assert_eq!(report.hard_violations, 0, "{report:?}");
    let mut best = Candidate { map, report, lost: vec![], crowded: vec![] };
    finish(&net, &graph, &mut best, &options, None);
    let checked = quality::measure_geometry(&net, &graph, &best.map, options.text_size);
    assert_eq!((checked.hard_violations, checked.labelled), (0, stops.len()));
    assert!(best.map.labels.iter().all(|l| l.size(options.text_size) == options.text_size && l.text == [word.as_str()]));
    best.map
}

#[test]
fn short_tail_keeps_one_side() {
    let map = finish_sheet(&[[0., 0., 0.25], [0., 2., -0.25], [0., 4., 0.25]], &[&[0, 1, 2]], false);
    assert!(map.labels.iter().all(|l| l.anchor == map.labels[0].anchor));
}

#[test]
fn crowded_level_row_alternates_even_across_a_wide_interval() {
    let map = finish_sheet(&[[0., 0., 0.37], [3., 0., 0.37], [4., 0., -0.37]], &[&[0, 1, 2]], true);
    assert!(map.labels.iter().all(|l| l.angle == 0.));
    assert!(map.labels.windows(2).all(|p| p[0].at[1] * p[1].at[1] < 0.));
}

#[test]
fn same_gap_and_optical_centre_on_straight_and_diagonal_tracks() {
    for dx in [-2., 0., 2.] {
        let map = finish_sheet(&[[0., 0., 0.29], [dx, 2., 0.31], [2. * dx, 4., 0.30]], &[&[0, 1, 2]], false);
        let gap = map.labels[0].at[0];
        for (l, s) in map.labels.iter().zip(&map.stations) {
            assert!((l.at[0] - s.at[0] - gap).abs() < 1e-8);
            assert!((ink(l, 0.3)[0].center[1] - s.at[1]).abs() < 1e-8);
        }
    }
}

#[test]
fn continue_past_a_transfer_without_moving_its_name() {
    let map = finish_sheet(
        &[[0., 0., -0.25], [0., 2., -0.25], [0., 4., 0.3], [0., 6., 0.25], [0., 8., 0.25], [-3., 4., -0.25]],
        &[&[0, 1, 2, 3, 4], &[2, 5]],
        false,
    );
    assert_eq!(map.labels[2].at, [0.3, 4.09]);
    assert!([1, 3, 4].iter().all(|&i| map.labels[i].anchor == map.labels[0].anchor));
}

#[test]
fn parallel_tails_face_outward() {
    let map = finish_sheet(
        &[[0., 0., -0.25], [0., 2., 0.25], [0., 4., -0.25], [2., 0., 0.25], [2., 2., -0.25], [2., 4., 0.25]],
        &[&[0, 1, 2], &[5, 4, 3]],
        false,
    );
    assert!(map.labels[..3].iter().all(|l| l.anchor == Anchor::End));
    assert!(map.labels[3..].iter().all(|l| l.anchor == Anchor::Start));
}

#[test]
fn keep_every_name_at_full_size_beside_an_obstruction() {
    // The short track blocks the right of stop 1. Leave all names
    // and both tracks intact while regularising the rest of the column.
    let map = finish_sheet(
        &[[0., 0., 0.25], [0., 2., -0.25], [0., 4., 0.25], [0.55, 1., 0.25], [0.55, 3., 0.25]],
        &[&[0, 1, 2], &[3, 4]],
        false,
    );
    assert!(map.labels[..3].iter().all(|l| l.anchor == Anchor::End));
}

fn clarify_sheet(net: Network, graph: Graph, map: Map) -> Map {
    let options = Options::classic();
    let report = quality::measure_geometry(&net, &graph, &map, options.text_size);
    assert_eq!(report.hard_violations, 0, "{report:?}");
    let mut best = Candidate { map, report, lost: vec![], crowded: vec![] };
    clarify(&net, &graph, &mut best, &options);
    let report = quality::measure_geometry(&net, &graph, &best.map, options.text_size);
    assert_eq!((report.hard_violations, report.labelled), (0, net.stations.len()));
    assert!(best.map.labels.iter().all(|l| l.font_scale.is_none()));
    best.map.style = Style::Schematic;
    best.map
}

#[test]
fn attribution_terminal_moves_without_disturbing_clear_names() {
    let (net, graph, map) =
        network(&[[0., 0., 0.32], [0., 2., -0.25], [1., 0., 0.25], [1., -2., 0.25]], &[&[0, 1], &[2, 3]], false);
    let others = serde_json::to_value(&map.labels[1..]).unwrap();
    let result = clarify_sheet(net, graph, map);
    assert_ne!(result.labels[0].at, [0.32, 0.09]);
    assert_eq!(svg::name_stats(&result)["ambiguous_count"], 0);
    assert_eq!(result.labels[0].angle, 0.);
    assert_eq!(others, serde_json::to_value(&result.labels[1..]).unwrap());
}

#[test]
fn attribution_ordinary_stop_keeps_side_below_severe_threshold() {
    let (net, graph, map) = network(
        &[[0., -2., 0.25], [0., 0., 0.32], [0., 2., 0.25], [1., 0., 0.25], [1., 2., 0.25]],
        &[&[0, 1, 2], &[3, 4]],
        false,
    );
    let result = clarify_sheet(net, graph, map);
    assert_eq!(result.labels[1].anchor, Anchor::Start);
    assert!(result.labels[1].at[0] < 0.32);
    assert_eq!(svg::name_stats(&result)["ambiguous_count"], 0);
}

#[test]
fn attribution_wraps_before_tilting_in_a_narrow_corridor() {
    let (mut net, graph, mut map) = network(
        &[[0., -0.68, 0.25], [0., 0., 0.211], [0., 0.68, 0.25], [1.65, 0., 0.25], [1.65, 2., 0.25]],
        &[&[0, 1, 2], &[3, 4]],
        false,
    );
    net.stations[1].name = "东城公园".into();
    map.labels[1].text = vec![net.stations[1].name.clone()];
    let result = clarify_sheet(net, graph, map);
    let l = &result.labels[1];
    assert_eq!(l.angle, 0.);
    assert_eq!(l.anchor, Anchor::Start);
    assert_eq!(l.text, ["东城", "公园"]);
}

#[test]
fn attribution_severe_ordinary_stop_can_leave_its_column() {
    let (net, graph, map) = network(
        &[[0., -2., -0.25], [0., 0., 0.31], [0., 2., -0.25], [0.95, 0., 0.25], [0.95, 2., 0.25]],
        &[&[0, 1, 2], &[3, 4]],
        false,
    );
    let result = clarify_sheet(net, graph, map);
    assert!(result.labels[1].at[0] < 0.);
    assert_eq!(result.labels[1].angle, 0.);
}

#[test]
fn attribution_interchange_takes_priority_over_its_column() {
    let (net, graph, map) = network(
        &[[0., -2., 0.25], [0., 0., 0.30], [0., 2., 0.25], [0.99, 0., 0.25], [0.99, 2., 0.25], [-2., -2., -0.25]],
        &[&[0, 1, 2], &[3, 4], &[5, 1]],
        false,
    );
    let result = clarify_sheet(net, graph, map);
    assert_ne!(result.labels[1].at, [0.30, 0.09]);
    assert_eq!(svg::name_stats(&result)["ambiguous_count"], 0);
}

#[test]
fn attribution_moves_at_most_one_blocker_and_leaves_it_clear() {
    let (net, graph, map) = network(
        &[[0., 0., 0.31], [0., 2., 0.25], [0.95, 0., 0.25], [0.95, 2., 0.25], [-1., 0., 0.24], [-1., 2., -0.25]],
        &[&[0, 1], &[2, 3], &[4, 5]],
        false,
    );
    let old = map.labels.clone();
    let result = clarify_sheet(net, graph, map);
    assert_ne!(result.labels[0].at, old[0].at);
    let changed: Vec<_> = (1..old.len()).filter(|&i| result.labels[i].at != old[i].at).collect();
    assert!(changed.len() <= 1);
    assert!(changed.is_empty() || changed == [4]);
    assert_eq!(svg::name_stats(&result)["ambiguous_count"], 0);
}

#[test]
fn a_folded_line_keeps_its_names_in_place_when_a_move_would_widen_the_page() {
    let stops = [[0., 0., 0.36], [1., 0., -0.6], [1.8, 0.8, -0.6]];
    let (mut net, graph, mut map) = network(&stops, &[&[0, 1, 2]], true);
    for (station, label) in net.stations.iter_mut().zip(&mut map.labels) {
        station.name = "M".into();
        label.text = vec![station.name.clone()];
    }
    map.lines[0].name = "Loop".into();
    map.labels[0].at[0] = 0.4;
    let options = Options::classic();
    let size = options.text_size;
    let width = |m: &Map| svg::page_details(m, size, None).size[0];
    let run = |map: Map| {
        let report = quality::measure_geometry(&net, &graph, &map, size);
        assert_eq!(report.hard_violations, 0);
        let mut best = Candidate { map, report, lost: vec![], crowded: vec![] };
        clarify(&net, &graph, &mut best, &options);
        best.map
    };

    // Moving the first name closer to its stop displaces the classic legend.
    let wider = run(map.clone());
    assert_ne!(wider.labels[0].at, map.labels[0].at);
    assert!(width(&wider) > 1.03 * width(&map));

    map.folded_arms.push(["0".into(), "1".into(), "2".into()]);
    let folded = run(map.clone());
    assert_eq!(width(&folded), width(&map));
    for (before, after) in map.labels.iter().zip(&folded.labels) {
        assert_eq!(before.at, after.at);
        assert_eq!(before.size(size), after.size(size));
    }
}
