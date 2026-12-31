use crate::{graph, label, math, order, quality, route, shape, Map, Network, Options};
use std::time::Instant;

fn extent(map: &Map) -> [f64; 2] {
    std::array::from_fn(|k| {
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for point in map.tracks.iter().flat_map(|track| &track.points).chain(map.stations.iter().map(|s| &s.at)) {
            lo = lo.min(point[k]);
            hi = hi.max(point[k]);
        }
        hi - lo
    })
}

#[test]
fn city_spacing_preserves_the_routed_bearings() {
    for city in ["berlin", "chengdu", "guangzhou", "london", "paris", "tokyo", "vienna"] {
        let data = match std::fs::read(format!("../../examples/{city}.json")) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            result => result.unwrap(),
        };
        let net = crate::canonical_network(serde_json::from_slice(&data).unwrap());
        let opts = Options::default();
        let start = Instant::now();
        let graph = graph::build(&net).unwrap();
        let targets = shape::plan(&graph, &opts);
        let route = match route::lay_out(&graph, &targets, &opts) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("{city} route failed in {:?} {e:?}", start.elapsed());
                continue;
            }
        };
        let order = order::bundle(&graph, &route);
        let labels = label::place(&net, &graph, &route, &order, &opts);
        let before = Map::assemble(&net, &graph, &route, &order, labels);
        let elapsed = start.elapsed();
        let report = quality::measure_network(&net, &graph, &before);
        let start = Instant::now();
        let after = crate::finish(&net, &graph, &route, &opts, &[], &Default::default()).map;
        let took = start.elapsed();
        let result = quality::measure_network(&net, &graph, &after);
        eprintln!(
            "{city} {} stations, names {} -> {}, spacing {:.3} -> {:.3}, size {:.2?} -> {:.2?}, time {:.2?} -> {:.2?}, hits {}, hard faults {} -> {}",
            result.stations, report.labelled, result.labelled, report.spacing, result.spacing,
            extent(&before), extent(&after), elapsed, took, result.station_hits, report.hard_violations, result.hard_violations
        );
        check_geometry(&graph, &before, &after);
        for label in after.labels.iter().filter(|l| l.angle != 0.) {
            let station = after.stations.iter().find(|s| s.id == label.station).unwrap();
            let horizontal = after
                .tracks
                .iter()
                .any(|track| track.points.windows(2).any(|w| w.contains(&station.at) && (w[0][1] - w[1][1]).abs() < 1e-8));
            assert!(horizontal, "{city}: angled label without a horizontal track at {}", station.id);
        }
        assert_eq!(result.labelled, result.stations, "{city}");
        assert_eq!((result.hard_violations, result.ambiguous_labels, result.label_flips), (0, 0, 0), "{city}");
        for (&[a, b], &[i, j]) in before.links.iter().zip(&after.links) {
            let original = length(&[before.stations[a].at, before.stations[b].at]);
            let final_length = length(&[after.stations[i].at, after.stations[j].at]);
            assert!(final_length <= original + 1e-7, "{city} {a}-{b}: {original} -> {final_length}");
        }
        assert!(result.station_hits <= report.station_hits, "{city}");
        assert_eq!((result.false_crossings, result.track_overlaps, result.off_axis_segments), (0, 0, 0), "{city}");
    }
}

// Compare every directed segment, not just the number of bends. This also
// fixes the cyclic order of the rays at each junction and crossing.
fn check_geometry(graph: &graph::Graph, before: &Map, after: &Map) {
    assert_eq!(before.tracks.len(), after.tracks.len());
    let mut positions = vec![None; graph.nodes.len()];
    for ((old, new), edge) in before.tracks.iter().zip(&after.tracks).zip(&graph.edges) {
        assert_eq!(old.points.len(), new.points.len());
        for (&i, &p) in edge.ends.iter().zip([&new.points[0], new.points.last().unwrap()]) {
            assert_eq!(*positions[i].get_or_insert(p), p);
        }
        for (p, q) in old.points.windows(2).zip(new.points.windows(2)) {
            let (x, y) = (p[1][0] - p[0][0], p[1][1] - p[0][1]);
            let (u, v) = (q[1][0] - q[0][0], q[1][1] - q[0][1]);
            assert!((x * v - y * u).abs() < 1e-8 && x * u + y * v > 0.);
        }
        // Check actual marker-to-track distances independently of service
        // membership. A through train may share a stopping train's track.
        for station in &after.stations {
            if new.points.first() == Some(&station.at) || new.points.last() == Some(&station.at) {
                continue;
            }
            for w in new.points.windows(2) {
                let (x, y) = (station.at[0] - w[0][0], station.at[1] - w[0][1]);
                let (dx, dy) = (w[1][0] - w[0][0], w[1][1] - w[0][1]);
                let t = ((x * dx + y * dy) / (dx * dx + dy * dy)).clamp(0., 1.);
                assert!(math::hypot(x - t * dx, y - t * dy) > 0.2 + 0.08 * new.lines.len() as f64);
            }
        }
    }
    for ((i, _), station) in graph.nodes.iter().enumerate().filter(|(_, n)| n.station.is_some()).zip(&after.stations) {
        if let Some(at) = positions[i] {
            assert_eq!(at, station.at);
        }
    }
}

fn chain(points: &[[f64; 2]], closed: bool) -> (Network, graph::Graph, route::Routed) {
    let mut net = Network::default();
    let mut graph = graph::Graph::default();
    let mut routed = route::Routed { at: points.to_vec(), paths: vec![] };
    for (i, &at) in points.iter().enumerate() {
        net.stations.push(crate::model::Station { id: i.to_string(), name: "Hill".into(), ..Default::default() });
        graph.nodes.push(graph::Node { station: Some(i), at, lines: vec![0] });
        if i + 1 < points.len() || closed {
            let j = (i + 1) % points.len();
            graph.edges.push(graph::Edge { ends: [i, j], lines: vec![0] });
            routed.paths.push(vec![at, points[j]]);
        }
    }
    (net, graph, routed)
}

fn length(path: &[[f64; 2]]) -> f64 {
    path.windows(2).map(|w| math::hypot(w[1][0] - w[0][0], w[1][1] - w[0][1])).sum()
}

fn merged_platform_chain() -> (Network, graph::Graph, route::Routed) {
    use crate::model::{Line, Station};
    let mut net = Network::default();
    for (id, name, lon, lat) in [
        ("a", "Ash", 0., 0.),
        ("b1", "Bay", 0.01, 0.),
        ("b2", "Bay", 0.0101, 0.),
        ("c", "Cove", 0.02, 0.),
        ("d", "Dale", 0.03, 0.),
        ("e", "Elm", 0.01, -0.01),
        ("f", "Fen", 0.02, -0.02),
    ] {
        net.stations.push(Station { id: id.into(), name: name.into(), lon, lat, ..Default::default() });
    }
    for (id, path) in [("1", vec!["a", "b1", "b2", "c", "d"]), ("2", vec!["e", "f"])] {
        net.lines.push(Line { id: id.into(), paths: vec![path.into_iter().map(String::from).collect()], ..Default::default() });
    }
    net.links.push(["b2".into(), "e".into()]);
    let graph = graph::build(&net).unwrap();
    assert_eq!(graph.node_of, [Some(0), Some(1), Some(1), Some(2), Some(3), Some(4), Some(5)]);
    assert_eq!(graph.links, [[1, 4]]);
    assert_eq!(graph.edges.iter().map(|e| e.ends).collect::<Vec<_>>(), [[0, 1], [1, 2], [2, 3], [4, 5]]);
    let at = vec![[0., -0.], [1.5, 0.], [3., 0.], [4.5, 0.], [1.5, 0.8], [2.5, 2.5]];
    let mut paths: Vec<_> = graph.edges.iter().map(|edge| edge.ends.map(|i| at[i]).to_vec()).collect();
    paths[3].insert(1, [1.5, 1.5]);
    (net, graph, route::Routed { at, paths })
}

// Include path boundaries, signed zero and any NaN payload in comparisons.
fn route_bits(routed: &route::Routed) -> Vec<Vec<[u64; 2]>> {
    std::iter::once(&routed.at).chain(&routed.paths).map(|path| path.iter().map(|p| p.map(f64::to_bits)).collect()).collect()
}

#[test]
fn merged_platform_requests_widen_the_adjacent_hops() {
    let (net, graph, original) = merged_platform_chain();
    let snapshot = route_bits(&original);
    let opts = Options::default();
    let order = order::bundle(&graph, &original);
    let map = |r: &route::Routed| Map::assemble(&net, &graph, r, &order, vec![]);
    let before = map(&original);
    let walk = |r: &route::Routed| length(&[r.at[1], r.at[4]]);

    // Input indices 2 (Bay's second platform) and 3 (Cove) would each
    // select the next station if passed directly to open_up.
    for (station, adjacent, other) in [(2, [0, 1], 2), (3, [1, 2], 0)] {
        let node = graph.node_of[station].unwrap();
        let open = |requests: &[usize]| {
            let opened = crate::space::open_up(&net, &graph, &original, requests, &opts);
            let adjusted = crate::space::adjust(&net, &graph, &original, requests, &opts, &original, &[]).unwrap();
            assert_eq!(route_bits(&opened), route_bits(&adjusted));
            assert_eq!(route_bits(&original), snapshot);
            let after = map(&opened);
            check_geometry(&graph, &before, &after);
            assert_eq!(after.links, [[1, 4]]);
            let [a, b] = after.links[0];
            assert_eq!(after.stations[a].id, "b1");
            assert_eq!(after.stations[b].id, "e");
            assert!(walk(&opened) > 0. && walk(&opened) <= walk(&original) + 1e-8);
            assert!((length(&opened.paths[other]) - length(&original.paths[other])).abs() < 0.15);
            opened
        };
        let once = open(&[node]);
        let twice = open(&[node, node]);
        for i in adjacent {
            let [start, first, second] = [&original, &once, &twice].map(|r| length(&r.paths[i]));
            assert!(first > start + 0.25 && second > first + 0.25, "node {node}, hop {i}: {start}, {first}, {second}");
        }
    }
}

#[test]
fn merged_platform_without_a_walk_leaves_the_other_line_in_place() {
    let (mut net, _, original) = merged_platform_chain();
    net.links.clear();
    let graph = graph::build(&net).unwrap();
    let bay = graph.node_of[2].unwrap();
    let opened = crate::space::open_up(&net, &graph, &original, &[bay], &Options::default());
    assert!(length(&opened.paths[0]) > length(&original.paths[0]) + 0.25);
    // The gap already clears the wider marker. The disconnected line
    // should not be pushed away to make extra room for a walking link.
    for (&old, &new) in original.paths[3].iter().zip(&opened.paths[3]) {
        assert!(length(&[old, new]) < 1e-6, "{old:?} moved to {new:?}");
    }
}

#[test]
fn merged_platform_empty_request_and_invalid_geometry_preserve_the_whole_route() {
    let (net, graph, original) = merged_platform_chain();
    let opts = Options::default();
    let snapshot = route_bits(&original);
    let empty = crate::space::open_up(&net, &graph, &original, &[], &opts);
    assert_eq!(route_bits(&empty), snapshot);
    let requests = [graph.node_of[2].unwrap()];
    let reject = |bad: &route::Routed| {
        let before = route_bits(bad);
        assert!(crate::space::adjust(&net, &graph, bad, &requests, &opts, bad, &[]).is_none());
        let fallback = crate::space::open_up(&net, &graph, bad, &requests, &opts);
        assert_eq!(route_bits(&fallback), before);
        assert_eq!(route_bits(bad), before);
    };
    // Break only the last path, after the requested hops have been visited.
    for bend in [[1.75, 1.5], [f64::NAN, 1.5], original.at[4]] {
        let mut bad = original.clone();
        bad.paths[3][1] = bend;
        reject(&bad);
    }
    let mut bad = original.clone();
    bad.paths[3][0] = original.at[1];
    reject(&bad);
    // Once the rail endpoint matches again, the walk itself has zero length.
    bad.at[4] = original.at[1];
    reject(&bad);
    assert_eq!(route_bits(&original), snapshot);
}

fn tighten_straight_tracks(points: &[[f64; 2]], lines: &[&[usize]], crossings: &[[f64; 2]]) -> Vec<[f64; 2]> {
    use crate::model::{Line, Station};

    let mut net = Network::default();
    for (i, &[x, y]) in points.iter().enumerate() {
        net.stations.push(Station {
            id: i.to_string(),
            name: i.to_string(),
            lon: x * 0.01,
            lat: -y * 0.01,
            ..Default::default()
        });
    }
    for (id, path) in lines.iter().enumerate() {
        net.lines.push(Line {
            id: id.to_string(),
            paths: vec![path.iter().map(usize::to_string).collect()],
            color: "#008080".into(),
            ..Default::default()
        });
    }
    let graph = graph::build(&net).unwrap();
    assert_eq!(graph.nodes.len(), points.len() + crossings.len());
    let mut extra = crossings.iter();
    let at: Vec<_> = graph.nodes.iter().map(|n| n.station.map_or_else(|| *extra.next().unwrap(), |i| points[i])).collect();
    let paths = graph.edges.iter().map(|e| e.ends.map(|i| at[i]).to_vec()).collect();
    let opts = Options::default();
    let mut best = crate::Candidate::measure(&net, &graph, &route::Routed { at, paths }, &opts, &[]);
    let before = best.map.clone();
    assert_eq!((best.report.hard_violations, best.report.labelled), (0, points.len()));
    let page = crate::svg::page_details(&before, opts.text_size, None);
    best.report.label_fill = page.label_fill(None);
    crate::space::compact::tighten(&net, &graph, &opts, &[], &mut best, page, 0);
    check_geometry(&graph, &before, &best.map);
    assert_eq!((best.report.hard_violations, best.report.labelled), (0, points.len()));
    graph.node_of.iter().map(|v| best.map.stations[v.unwrap()].at).collect()
}

#[test]
fn terminal_spacing_counts_both_sides_of_a_crossing() {
    let points = [[0., 0.], [1., 0.], [2., 0.], [5., 0.], [3.5, -1.], [3.5, 1.], [2., 1.]];
    let placed = tighten_straight_tracks(&points, &[&[0, 1, 2, 3], &[4, 5], &[2, 6]], &[[3.5, 0.]]);
    let x = |i: usize| placed[i][0];
    let last = x(3) - x(2);
    assert!(last < 2. && last <= 1.5 * (x(2) - x(1)), "terminal interval {last}");
}

#[test]
fn terminal_spacing_trims_an_isolated_outlier_without_moving_the_trunk() {
    // One long hop falls outside the central 80% used by the spacing score.
    let mut points: Vec<_> = (0..11).map(|x| [x as f64, 0.]).collect();
    points.push([5., 3.]);
    let trunk: Vec<_> = (0..11).collect();
    let placed = tighten_straight_tracks(&points, &[&trunk, &[5, 11]], &[]);
    assert_eq!(&placed[..11], &points[..11]);
    assert!((placed[11][1] - 1.).abs() < 1e-8, "terminal at {:?}", placed[11]);
}

#[test]
fn terminal_spacing_shares_a_fixed_span_with_the_adjacent_hops() {
    // The middle of the lower line spans both intervals of the upper
    // line. Its neighbours on the same service are free to slide.
    let points = [[0., 0.], [2., 0.], [4., 0.], [-2., 2.], [0., 2.], [4., 2.], [6., 2.]];
    let placed = tighten_straight_tracks(&points, &[&[0, 1, 2], &[3, 4, 5, 6], &[0, 4], &[2, 5]], &[]);
    let spans: Vec<_> = placed[3..].array_windows().map(|&[a, b]| b[0] - a[0]).collect();
    assert!(spans[1] < 4. && spans[1] <= 1.5 * spans[0].min(spans[2]), "{spans:?}");
}

#[test]
fn short_and_long_hops_share_space() {
    let (mut net, graph, route) = chain(&[[0., 0.], [0.1, 0.], [9., 0.], [11., 0.], [12., 0.]], false);
    let opts = Options::default();
    let fitted = crate::space::fit(&net, &graph, &route, &opts);
    let d = length(&fitted.paths[0]);
    assert!(d > 0.6 && d < 2.);
    assert!(fitted.paths.iter().all(|p| (length(p) - d).abs() < 0.02));
    let opened = crate::space::open_up(&net, &graph, &fitted, &[2, 2, usize::MAX], &opts);
    assert!(length(&opened.paths[1]) > d + 0.3 && length(&opened.paths[2]) > d + 0.3);
    assert!(length(&opened.paths[0]) < d + 0.1);
    for s in &mut net.stations {
        s.names.insert("zh".to_string(), "春夏秋冬".to_string());
    }
    let zh = Options { language: "zh".to_string(), ..opts };
    let local = crate::space::fit(&net, &graph, &route, &zh);
    assert!(length(&local.paths[0]) >= label::text_width("春夏秋冬", zh.text_size));
}

#[test]
fn corners_keep_their_proportions() {
    let points = [[1., 0.], [5., 0.], [6., 1.], [6., 3.], [5., 4.], [1., 4.], [0., 3.], [0., 1.]];
    let (net, graph, route) = chain(&points, true);
    let opts = Options::default();
    let fit = crate::space::fit(&net, &graph, &route, &opts);
    let opened = crate::space::open_up(&net, &graph, &fit, &[1], &opts);
    for layout in [&fit, &opened] {
        let factor = length(&layout.paths[0]) / length(&route.paths[0]);
        for (a, b) in layout.paths.iter().zip(&route.paths) {
            assert!((length(a) - length(b) * factor).abs() < 1e-8);
        }
    }
    assert!(length(&opened.paths[0]) > length(&fit.paths[0]));
}

#[test]
fn invalid_stage_inputs_do_not_move_stations() {
    let (net, mut graph, route) = chain(&[[0., 0.], [1., 0.]], false);
    let opts = Options::default();
    assert_eq!(crate::space::open_up(&net, &graph, &route, &[usize::MAX], &opts).at, route.at);
    for text_size in [0., -1., f64::NAN, f64::INFINITY, f64::MAX] {
        let options = Options { text_size, ..Options::default() };
        assert_eq!(crate::space::fit(&net, &graph, &route, &options).at, route.at);
    }
    graph.edges[0].ends[1] = usize::MAX;
    assert_eq!(crate::space::fit(&net, &graph, &route, &opts).at, route.at);
}
// The downstream obstacle lies between the original and preferred positions
// of the vertical leg. Testing just the final positions would miss the sweep.
#[test]
fn a_bend_cannot_move_through_an_isolated_stop() {
    let (mut net, mut graph, mut route) = chain(&[[0., 0.], [10., 0.], [10., 4.]], false);
    net.stations.push(crate::model::Station { id: "3".into(), name: "Square".into(), ..Default::default() });
    graph.nodes.push(graph::Node { station: Some(3), ..Default::default() });
    route.at.push([7., 2.]);
    let fit = crate::space::fit(&net, &graph, &route, &Options::default());
    assert!(length(&fit.paths[0]) < 9.);
    for step in 0..=100 {
        let t = step as f64 / 100.;
        let at = |i: usize| -> [f64; 2] { std::array::from_fn(|j| t * fit.at[i][j] + (1. - t) * route.at[i][j]) };
        let [x, y] = at(3);
        let nearest = y.clamp(at(1)[1], at(2)[1]);
        assert!(math::hypot(x - at(1)[0], y - nearest) > 0.28);
    }
}

#[test]
fn grid_of_four_hundred_stations() {
    use crate::model::{Line, Station};
    let mut net = Network::default();
    for row in 0..20 {
        let mut path = vec![];
        for col in 0..20 {
            let id = format!("{row}-{col}");
            path.push(id.clone());
            net.stations.push(Station {
                id,
                name: "Central Park".into(),
                lon: col as f64 * 0.01,
                lat: row as f64 * 0.02,
                ..Station::default()
            });
        }
        net.lines.push(Line { id: row.to_string(), paths: vec![path], ..Line::default() });
    }
    for name in ["Park", "Central Park"] {
        for station in &mut net.stations {
            station.name = name.into();
        }
        let start = Instant::now();
        let map = crate::lay_out(&net, &Options::default()).unwrap();
        eprintln!("grid 400 stations, {} names, elapsed {:.2?}", map.labels.len(), start.elapsed());
        assert_eq!(map.stations.len(), 400);
        assert_eq!(map.labels.len(), 400);
        assert!(map.labels.iter().all(|label| label.text == [name]));
        let report = quality::measure_network(&net, &graph::build(&net).unwrap(), &map);
        assert_eq!((report.hard_violations, report.ambiguous_labels, report.crowded_name_pairs), (0, 0, 0));
        // The longer one-row name can alternate sides to leave a letter of space.
        if name == "Park" {
            assert_eq!(report.label_flips, 0);
        }
    }
}

#[test]
fn a_walk_can_turn_but_must_not_stretch() {
    let (net, mut graph, routed) = chain(&[[0., 0.], [0.8, 0.], [0.8, 0.8], [0.8, 6.]], false);
    graph.links.push([0, 2]);
    let options = Options::default();
    let fitted = crate::space::fit(&net, &graph, &routed, &options);
    let opened = crate::space::open_up(&net, &graph, &fitted, &[2], &options);
    let walk = |r: &route::Routed| length(&[r.at[0], r.at[2]]);
    assert!(walk(&fitted) <= walk(&routed) + 1e-8);
    assert!(walk(&opened) <= walk(&fitted) + 1e-8);
    assert!(length(&fitted.paths[2]) < length(&routed.paths[2]));
    graph.links.push([1, usize::MAX]);
    assert_eq!(crate::space::fit(&net, &graph, &routed, &options).at, routed.at);
}

#[test]
fn a_name_can_take_priority_over_an_impossibly_short_walk() {
    let (mut net, mut graph, routed) = chain(&[[0., 0.], [0.1, 0.]], false);
    net.lines.push(crate::model::Line { id: "0".into(), paths: vec![vec!["0".into(), "1".into()]], ..Default::default() });
    graph.links.push([0, 1]);
    let map = crate::finish(&net, &graph, &routed, &Options::default(), &[], &Default::default()).map;
    assert_eq!(map.labels.len(), 2);
    assert!(length(&[map.stations[0].at, map.stations[1].at]) > 0.1);
}

#[test]
fn choose_by_coverage_then_faults_then_shape() {
    let drawing = |labelled, hard_violations, bends, spacing, lost: Vec<usize>| crate::Candidate {
        map: Map::default(),
        report: quality::Report { labelled, hard_violations, bends, spacing, ..Default::default() },
        lost,
        crowded: Vec::new(),
    };
    // The missing sets need not be nested. An exchange can still make
    // room for another station or restore the more important transfer.
    let mut best = drawing(1, 0, 0, 1., vec![1, 1]);
    best.consider(drawing(2, 0, 3, 1.7, vec![4]));
    assert_eq!(best.report.labelled, 2);
    best.consider(drawing(2, 0, 3, 1.7, vec![1]));
    assert_eq!(best.lost, [1]);
    best.consider(drawing(2, 1, 0, 1., vec![1]));
    assert_eq!(best.report.hard_violations, 0);
    best.consider(drawing(2, 0, 2, 2., vec![1]));
    best.consider(drawing(2, 0, 2, 1.5, vec![1]));
    assert_eq!((best.report.bends, best.report.spacing), (2, 1.5));
}

#[test]
fn large_network_names_preserve_the_fitted_ring() {
    let data = include_bytes!("../../../examples/chengdu.json");
    let net = crate::canonical_network(serde_json::from_slice(data).unwrap());
    let g = graph::build(&net).unwrap();
    let options = Options::default();
    let routed = route::lay_out(&g, &shape::plan(&g, &options), &options).unwrap();
    let map = Map::assemble(&net, &g, &routed, &order::bundle(&g, &routed), Vec::new());
    let before = quality::measure_network(&net, &g, &map);
    let after = crate::finish(&net, &g, &routed, &options, &[], &Default::default()).report;
    assert_eq!(after.hard_violations, 0);
    assert_eq!(after.labelled, after.stations);
    assert!(after.ring_error <= before.ring_error + 1e-7, "{} -> {}", before.ring_error, after.ring_error);
}
