use auto_metro_map::model::{Line, Station};
use auto_metro_map::{export_route, lay_out_detailed, lay_out_with_route, svg, Network, Options, RouteError, RouteSkeleton};
use std::collections::BTreeMap;

fn tiny() -> Network {
    serde_json::from_str(include_str!("../../../examples/tiny.json")).unwrap()
}

fn exported() -> RouteSkeleton {
    export_route(&tiny(), &Options::default()).unwrap()
}

// The graph and geographic metadata come from the public example. Only
// the edited positions and the single turn on each bent edge are fixtures.
#[derive(serde::Deserialize)]
struct Geometry {
    nodes: Vec<[f64; 2]>,
    bends: BTreeMap<usize, [f64; 2]>,
}

fn route_reading(network: &Network, route: &mut RouteSkeleton, geometry: &str) -> (f64, usize) {
    let Geometry { nodes, mut bends } = serde_json::from_str(geometry).unwrap();
    assert_eq!(route.nodes.len(), nodes.len());
    for node in &mut route.nodes {
        node.at = nodes[node.id];
    }
    for edge in &mut route.edges {
        edge.path = edge.ends.map(|i| nodes[i]).to_vec();
        if let Some(bend) = bends.remove(&edge.id) {
            edge.path.insert(1, bend);
        }
    }
    assert!(bends.is_empty());
    let options = Options { language: "zh-Hans".into(), ..Options::default() };
    let result = lay_out_with_route(network, route, &options).unwrap();
    let r = &result.report;
    assert_eq!((r.hard_violations, r.crowded_name_pairs, r.labelled), (0, 0, network.stations.len()));
    let theme = svg::Theme::default();
    assert!(svg::walk_metrics(&result.map, &theme).iter().all(|walk| walk.names == 0));
    let drawing = svg::render(&result.map, &theme);
    let view = drawing.split_once("viewBox=\"").unwrap().1.split('"').next().unwrap();
    let view: Vec<f64> = view.split_ascii_whitespace().map(|value| value.parse().unwrap()).collect();
    let mut sizes = BTreeMap::new();
    for label in &result.map.labels {
        *sizes.entry(label.font_scale.unwrap_or(1.).to_bits()).or_insert(0usize) += 1;
    }
    let (scale, count) = sizes.into_iter().max_by_key(|(_, count)| *count).unwrap();
    assert!(count >= r.labelled - r.labelled / 40);
    let size = f64::from_bits(scale) * theme.text_size * theme.scale;
    (1000. * size / (view[2] * view[3]).sqrt(), r.short_bends)
}

#[test]
fn imported_routes_keep_type_large_and_bends_away_from_stations() {
    let network: Network = serde_json::from_str(include_str!("../../../examples/london.json")).unwrap();
    let mut route = export_route(&network, &Options::default()).unwrap();
    for (case, geometry, limit) in
        [("spacing", include_str!("routes/london-spacing.json"), 18), ("walk", include_str!("routes/london-walk.json"), 15)]
    {
        let (reading, short) = route_reading(&network, &mut route, geometry);
        assert!(reading >= 5., "{case} reading size {reading:.2}");
        assert!(short <= limit, "{case} has {short} short bends");
    }
}

#[test]
fn exported_route_can_be_loaded_without_searching_again() {
    let network = tiny();
    let skeleton = exported();
    let bytes = serde_json::to_vec(&skeleton).unwrap();
    let reloaded: RouteSkeleton = serde_json::from_slice(&bytes).unwrap();
    let imported = lay_out_with_route(&network, &reloaded, &Options::default()).unwrap();
    let direct = lay_out_detailed(&network, &Options::default()).unwrap();
    assert_eq!(serde_json::to_value(&imported.map).unwrap(), serde_json::to_value(&direct.map).unwrap());
}

#[test]
fn a_non_octilinear_segment_reports_its_edge() {
    let mut skeleton = exported();
    let edge = skeleton.edges.iter_mut().find(|edge| edge.path.len() == 2).unwrap();
    let start = edge.path[0];
    let end = edge.path[1];
    edge.path.insert(1, [(start[0] + end[0]) * 0.5 + 0.123, (start[1] + end[1]) * 0.5 + 0.071]);
    let error = lay_out_with_route(&tiny(), &skeleton, &Options::default()).unwrap_err();
    assert!(matches!(error, RouteError::Invalid(message) if message.contains("edge")));
}

#[test]
fn crossing_edges_report_both_edge_ids() {
    let network = Network {
        stations: [
            Station { id: "a".into(), name: "A".into(), lon: 0., lat: 0., ..Default::default() },
            Station { id: "b".into(), name: "B".into(), lon: 1., lat: 1., ..Default::default() },
            Station { id: "c".into(), name: "C".into(), lon: 0., lat: 2., ..Default::default() },
            Station { id: "d".into(), name: "D".into(), lon: 1., lat: 2., ..Default::default() },
        ]
        .into(),
        lines: [
            Line { id: "red".into(), paths: vec![vec!["a".into(), "b".into()]], ..Default::default() },
            Line { id: "blue".into(), paths: vec![vec!["c".into(), "d".into()]], ..Default::default() },
        ]
        .into(),
        ..Default::default()
    };
    let mut skeleton = export_route(&network, &Options::default()).unwrap();
    let points = [[0., 0.], [4., 4.], [0., 4.], [4., 0.]];
    for (node, point) in skeleton.nodes.iter_mut().zip(points) {
        node.at = point;
    }
    for edge in &mut skeleton.edges {
        edge.path = edge.ends.map(|node| skeleton.nodes[node].at).to_vec();
    }
    let error = lay_out_with_route(&network, &skeleton, &Options::default()).unwrap_err();
    assert!(matches!(error, RouteError::Invalid(message) if message.contains("edge 0") && message.contains("edge 1")));
}

#[test]
fn reversed_rotation_reports_the_node() {
    let mut skeleton = exported();
    let (node, row) = skeleton.rotation.iter_mut().enumerate().find(|(_, row)| row.len() > 1).unwrap();
    row.reverse();
    let error = lay_out_with_route(&tiny(), &skeleton, &Options::default()).unwrap_err();
    assert!(
        matches!(error, RouteError::Invalid(message) if message.contains(&format!("node {node}")) && message.contains("rotation"))
    );
}

fn vienna() -> Network {
    serde_json::from_str(include_str!("../../../examples/vienna.json")).unwrap()
}

#[test]
fn vienna_round_trip_accepts_diagonals_meeting_at_a_station() {
    let network = vienna();
    let options = Options::default();
    let skeleton = export_route(&network, &options).unwrap();
    let json = serde_json::to_vec(&skeleton).unwrap();
    let loaded = serde_json::from_slice(&json).unwrap();
    let layout = lay_out_with_route(&network, &loaded, &options).unwrap();
    assert_eq!(layout.report.labelled, layout.report.stations);
    assert_eq!(layout.report.hard_violations, 0);
}

#[test]
fn shifting_ordinary_stations_along_a_vienna_straight_preserves_bends() {
    let network = vienna();
    let options = Options::default();
    let mut route = export_route(&network, &options).unwrap();
    let original = lay_out_with_route(&network, &route, &options).unwrap();
    for (station, offset) in [("s50", 0.25), ("s51", -0.25), ("s52", 0.5)] {
        let node = route.nodes.iter_mut().find(|n| n.stations == [station]).unwrap();
        let incident = &route.rotation[node.id];
        assert_eq!(incident.len(), 2);
        node.at[0] += offset;
        for &id in incident {
            let edge = &mut route.edges[id];
            assert_eq!(edge.lines.len(), 1);
            assert_eq!(edge.path.len(), 2);
            assert_eq!(edge.path[0][1], edge.path[1][1]);
            edge.path[usize::from(edge.ends[1] == node.id)] = node.at;
        }
    }
    let edited = lay_out_with_route(&network, &route, &options).unwrap();
    assert_eq!(edited.report.hard_violations, 0);
    assert_eq!(edited.report.labelled, edited.report.stations);
    assert_eq!(edited.report.bends, original.report.bends);
    assert_eq!(edited.report.bends_at_interchanges, original.report.bends_at_interchanges);
}

fn crossing_network() -> Network {
    Network {
        stations: [("a", -1., 0.), ("b", 1., 0.), ("c", 0., -1.), ("d", 0., 1.)]
            .into_iter()
            .map(|(id, lon, lat)| Station { id: id.into(), name: id.into(), lon, lat, ..Default::default() })
            .collect(),
        lines: [
            Line { id: "red".into(), paths: vec![vec!["a".into(), "b".into()]], ..Default::default() },
            Line { id: "blue".into(), paths: vec![vec!["c".into(), "d".into()]], ..Default::default() },
        ]
        .into(),
        ..Default::default()
    }
}

#[test]
fn stationless_crossing_can_move_with_the_two_tracks() {
    let network = crossing_network();
    let options = Options::default();
    let mut route = export_route(&network, &options).unwrap();
    let crossing = route.nodes.iter().find(|node| node.crossing).unwrap().id;
    assert_eq!(route.rotation[crossing].len(), 4);
    let [x, y] = route.nodes[crossing].at;
    for (node, at) in
        route.nodes.iter_mut().zip([[x - 6., y + 1.], [x + 8., y + 1.], [x + 2., y - 6.], [x + 2., y + 8.], [x + 2., y + 1.]])
    {
        node.at = at;
    }
    for edge in &mut route.edges {
        edge.path = edge.ends.map(|node| route.nodes[node].at).to_vec();
    }
    let result = lay_out_with_route(&network, &route, &options).unwrap();
    assert_eq!(result.report.hard_violations, 0);
    assert_eq!(result.report.stations, 4);

    // Keep the recorded IDs and rotation but make the lines turn away.
    let (left, right) = route.nodes.split_at_mut(2);
    std::mem::swap(&mut left[1].at, &mut right[0].at);
    for edge in &mut route.edges {
        edge.path = edge.ends.map(|node| route.nodes[node].at).to_vec();
    }
    let error = lay_out_with_route(&network, &route, &options).unwrap_err();
    assert!(matches!(error, RouteError::Invalid(message) if message.contains(&format!("crossing node {crossing}"))));
}

fn invalid_message(route: &RouteSkeleton) -> String {
    let RouteError::Invalid(message) = lay_out_with_route(&tiny(), route, &Options::default()).unwrap_err() else {
        panic!("expected a skeleton validation error");
    };
    message
}

#[test]
fn reports_multiple_bad_coordinates_and_survives_missing_nodes() {
    let mut route = exported();
    route.edges[0].path[0] = [12.25, 34.75];
    route.edges[1].path[0] = [56.25, 78.75];
    let message = invalid_message(&route);
    for (edge, point) in [(0, "[12.25, 34.75]"), (1, "[56.25, 78.75]")] {
        let node = route.edges[edge].ends[0];
        assert!(message.lines().any(|line| line.contains(&format!("edge {edge}"))
            && line.contains(point)
            && line.contains(&format!("node {node}"))
            && line.contains(&format!("{:?}", route.nodes[node].at))));
    }
    route.nodes.pop();
    route.edges[0].ends = [usize::MAX, usize::MAX];
    let message = invalid_message(&route);
    assert!(message.contains("missing node") && message.contains("edge 0 ends"));
}

#[test]
fn reports_at_most_fifty_problems() {
    let mut route = exported();
    route.edges[0].path = vec![[0., 0.]; 100];
    assert_eq!(invalid_message(&route).lines().count(), 50);
}

#[test]
fn adjacent_segments_cannot_double_back_over_one_another() {
    let mut route = exported();
    let path = &mut route.edges[0].path;
    let [a, b] = [path[0], path[1]];
    path.splice(1..1, [b, a]);
    assert!(invalid_message(&route).contains("overlaps edge 0"));
}

#[test]
fn six_decimal_vienna_route_preserves_bends() {
    let network: Network = serde_json::from_str(include_str!("../../../examples/vienna.json")).unwrap();
    let options = Options::default();
    let mut route = export_route(&network, &options).unwrap();
    let original = lay_out_with_route(&network, &route, &options).unwrap();
    let round = |point: &mut [f64; 2]| {
        for coordinate in point {
            *coordinate = (*coordinate * 1e6).round() / 1e6;
        }
    };
    for node in &mut route.nodes {
        round(&mut node.at);
        round(&mut node.geographic_at);
    }
    for edge in &mut route.edges {
        edge.path.iter_mut().for_each(round);
    }
    let rounded = lay_out_with_route(&network, &route, &options).unwrap();
    assert_eq!(rounded.report.hard_violations, 0);
    assert_eq!(rounded.report.bends, original.report.bends);
    assert_eq!(rounded.report.bends_at_interchanges, original.report.bends_at_interchanges);
}

#[test]
fn out_of_tolerance_segments_report_edge_and_deviation() {
    let mut route = exported();
    let edge = route.edges.iter_mut().find(|e| e.path[0][1] == e.path[1][1]).unwrap();
    let id = edge.id;
    let [a, b] = [edge.path[0], edge.path[1]];
    edge.path.insert(1, [(a[0] + b[0]) / 2., a[1]]);
    for (offset, expected) in [(0.05, "0.050"), (0.001001, "0.001001")] {
        route.edges[id].path[1][1] = a[1] + offset;
        let message = invalid_message(&route);
        for segment in 0..2 {
            let label = format!("edge {id} segment {segment}");
            assert!(message.lines().any(|line| line.contains(&label) && line.contains(expected)), "{message}");
        }
    }
}

// The sample maps in the README start from these files.
#[test]
fn prepared_routes_keep_every_name_and_straighten_interchanges() {
    for (network, route) in [
        (include_str!("../../../examples/vienna.json"), include_str!("../../../examples/routes/vienna.json")),
        (include_str!("../../../examples/london.json"), include_str!("../../../examples/routes/london.json")),
        (include_str!("../../../examples/chengdu.json"), include_str!("../../../examples/routes/chengdu.json")),
    ] {
        let network: Network = serde_json::from_str(network).unwrap();
        let skeleton = serde_json::from_str(route).unwrap();
        let own = lay_out_detailed(&network, &Options::default()).unwrap().report;
        let prepared = lay_out_with_route(&network, &skeleton, &Options::default()).unwrap().report;
        assert_eq!(prepared.hard_violations, 0, "{}", network.name);
        assert_eq!(prepared.labelled, prepared.stations, "{}", network.name);
        assert!(prepared.bends_at_interchanges * 4 < own.bends_at_interchanges * 3, "{}", network.name);
    }
}
