use auto_metro_map::{
    graph::{self, Graph},
    lay_out,
    model::{Line, Station},
    Error, Network, Options,
};
use std::panic::{self, UnwindSafe};

fn chains() -> impl Iterator<Item = (u32, Network)> {
    (2..=6).flat_map(|n| {
        [17_u32, 42, 0x1ab3, 0x5eed_0100].into_iter().map(move |seed| {
            let mut state = seed;
            let mut lon = 0.;
            let mut net = Network::default();
            let mut path = Vec::new();
            for i in 0..n {
                let id = format!("s{i}");
                path.push(id.clone());
                net.stations.push(Station { name: id.clone(), id, lon, ..Station::default() });
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                lon += 0.001 + f64::from(state >> 24) * 1e-5;
            }
            net.lines.push(Line { id: "A".into(), paths: vec![path], ..Line::default() });
            (seed, net)
        })
    })
}

fn describe(seed: u32, net: &Network) -> String {
    // JSON would print NaN and both infinities as null.
    let stations: Vec<_> = net.stations.iter().map(|s| (&s.id, &s.name, s.lon, s.lat)).collect();
    let lines: Vec<_> = net.lines.iter().map(|l| (&l.id, &l.paths)).collect();
    format!("seed={seed} stations={stations:?} lines={lines:?} links={:?}", net.links)
}

fn check(seed: u32, net: &Network, inspect: impl FnOnce() + UnwindSafe) {
    if let Err(payload) = panic::catch_unwind(inspect) {
        eprintln!("{}", describe(seed, net));
        panic::resume_unwind(payload);
    }
}

fn build(net: &Network) -> Graph {
    let graph = graph::build(net).unwrap();
    let again = graph::build(net).unwrap();
    assert_eq!(graph.node_of, again.node_of);
    assert_eq!(graph.links, again.links);
    assert_eq!(graph.nodes.len(), again.nodes.len());
    for (a, b) in graph.nodes.iter().zip(&again.nodes) {
        assert!(a.at.into_iter().all(f64::is_finite), "{a:?}");
        assert_eq!(a.at.map(f64::to_bits), b.at.map(f64::to_bits));
        assert_eq!(a.station, b.station);
        assert_eq!(a.lines, b.lines);
    }
    assert_eq!(graph.edges.len(), again.edges.len());
    for (a, b) in graph.edges.iter().zip(&again.edges) {
        assert_eq!(a.ends, b.ends);
        assert_eq!(a.lines, b.lines);
    }
    graph
}

fn rejects(seed: u32, net: &Network, expected: Error) {
    check(seed, net, || {
        for _ in 0..2 {
            assert_eq!(graph::build(net).unwrap_err(), expected);
            assert_eq!(lay_out(net, &Options::default()).unwrap_err(), expected);
        }
    });
}

fn assert_tracks(graph: &Graph, stops: usize, line: usize) {
    assert_eq!(graph.edges.len(), stops - 1);
    for (i, edge) in graph.edges.iter().enumerate() {
        assert_eq!(edge.ends, [i, i + 1]);
        assert_eq!(edge.lines, [line]);
    }
}

fn build_chain(net: &Network) -> Graph {
    let graph = build(net);
    let n = net.stations.len();
    assert_eq!(graph.node_of, (0..n).map(Some).collect::<Vec<_>>());
    assert_eq!(graph.nodes.len(), n);
    for (i, node) in graph.nodes.iter().enumerate() {
        assert_eq!(node.station, Some(i));
        assert_eq!(node.lines, [0]);
    }
    assert_tracks(&graph, n, 0);
    graph
}

#[test]
fn duplicate_ids_precede_unresolved_calls() {
    for (seed, mut net) in chains() {
        let i = seed as usize % net.stations.len();
        let other = (i + 1) % net.stations.len();
        let id = net.stations[other].id.clone();
        let mut duplicate_station = net.clone();
        duplicate_station.stations[i].id = id.clone();
        duplicate_station.lines[0].paths[0][i] = id.clone();
        rejects(seed, &duplicate_station, Error::DuplicateId(id.clone()));

        let extra = Line { id: "A".into(), paths: vec![vec![net.stations[i].id.clone()]], ..Line::default() };
        let mut duplicate_line = net.clone();
        duplicate_line.lines.push(extra.clone());
        rejects(seed, &duplicate_line, Error::DuplicateId("A".into()));

        let missing = format!("missing-{i}");
        net.lines[0].paths[0][i] = missing.clone();
        rejects(seed, &net, Error::UnknownStation { line: "A".into(), station: missing });

        net.lines.push(extra);
        rejects(seed, &net, Error::DuplicateId("A".into()));
        net.stations[i].id = id.clone();
        rejects(seed, &net, Error::DuplicateId(id));
    }
}

#[test]
fn an_unknown_walk_endpoint_is_ignored_but_a_single_unknown_call_fails() {
    for (seed, mut net) in chains() {
        let i = seed as usize % net.stations.len();
        let missing = format!("missing-{i}");
        net.links.push([net.stations[i].id.clone(), missing.clone()]);
        check(seed, &net, || assert!(build_chain(&net).links.is_empty()));

        net.lines.push(Line { id: "B".into(), paths: vec![vec![missing.clone()]], ..Line::default() });
        rejects(seed, &net, Error::UnknownStation { line: "B".into(), station: missing });
    }
}

#[test]
fn repeated_calls_never_supply_a_track() {
    for (seed, mut net) in chains() {
        let i = seed as usize % net.stations.len();
        let id = net.stations[i].id.clone();
        net.lines[0].paths[0].insert(i, id.clone());
        check(seed, &net, || {
            build_chain(&net);
        });

        net.lines[0].paths = vec![vec![id.clone(), id.clone()]];
        rejects(seed, &net, Error::Empty);
        net.lines[0].paths = vec![vec![id]];
        rejects(seed, &net, Error::Empty);
    }
}

#[test]
fn a_single_stop_has_a_node_but_an_uncalled_station_does_not() {
    for (seed, mut net) in chains().filter(|(_, net)| net.stations.len() >= 4) {
        let n = net.stations.len();
        let stops = n - 2;
        net.lines[0].paths[0].truncate(stops);
        let solo = net.stations[stops].id.clone();
        // B is first in the input, but A supplies the track and is visited first.
        net.lines.insert(0, Line { id: "B".into(), paths: vec![vec![solo]], ..Line::default() });
        let mut expected: Vec<_> = (0..n - 1).map(Some).chain([None]).collect();
        let shift = seed as usize % n;
        net.stations.rotate_left(shift);
        expected.rotate_left(shift);
        check(seed, &net, || {
            let graph = build(&net);
            assert_eq!(graph.node_of, expected);
            assert_eq!(graph.nodes.len(), stops + 1);
            for (i, &node) in expected.iter().enumerate() {
                if let Some(v) = node {
                    assert_eq!(graph.nodes[v].station, Some(i));
                    assert_eq!(graph.nodes[v].lines, [if v == stops { 0 } else { 1 }]);
                }
            }
            assert_tracks(&graph, stops, 1);
        });
    }
}

#[test]
fn the_short_hop_across_the_date_line_merges_only_nearby_namesakes() {
    for (seed, mut net) in chains() {
        let direction = if seed % 2 == 0 { 1. } else { -1. };
        for station in &mut net.stations {
            station.lon = direction * (station.lon - 180.);
        }
        net.stations[0].lon = direction * 179.9999;
        net.stations[1].lon = -direction * 179.9999;
        check(seed, &net, || {
            let graph = build_chain(&net);
            let dx = graph.nodes[1].at[0] - graph.nodes[0].at[0];
            assert!((dx - direction * 0.0002 * 111_320.).abs() < 1e-6, "dx={dx}");
        });

        // Only the first two platforms fall within 50 metres of one another.
        for station in &mut net.stations {
            station.name = "Hub".into();
        }
        let n = net.stations.len();
        if n == 2 {
            rejects(seed, &net, Error::Empty);
            continue;
        }
        check(seed, &net, || {
            let graph = build(&net);
            assert_eq!(graph.node_of, (0..n).map(|i| Some(i.saturating_sub(1))).collect::<Vec<_>>());
            assert_eq!(graph.nodes.len(), n - 1);
            assert_eq!(graph.nodes[0].station, Some(0));
            assert_eq!(graph.nodes[0].lines, [0]);
            assert_tracks(&graph, n - 1, 0);
        });
    }
}

#[test]
fn distinct_stops_keep_their_track_even_at_zero_projected_distance() {
    for (seed, mut net) in chains() {
        let origin = 1. + f64::from(seed % 32);
        for step in [0., f64::EPSILON] {
            for (i, station) in net.stations.iter_mut().enumerate() {
                station.lon = origin * (1. + i as f64 * step);
                station.lat = origin * (1. - i as f64 * step);
            }
            check(seed, &net, || {
                let graph = build_chain(&net);
                assert!(graph.nodes.iter().all(|node| node.at == [0., 0.]));
            });
        }
    }
}

#[test]
fn both_poles_are_valid_origins() {
    for (seed, mut net) in chains() {
        for pole in [-90.0_f64, 90.] {
            for (i, station) in net.stations.iter_mut().enumerate() {
                station.lat = pole - pole.signum() * i as f64 * 0.000_01;
            }
            net.stations[1].lon = 120.;
            check(seed, &net, || {
                let graph = build_chain(&net);
                let [x, y] = graph.nodes[1].at;
                assert!(x.abs() < 1e-6 && y * pole > 0., "x={x} y={y}");
            });
        }
    }
}

#[test]
fn extreme_longitudes_wrap_before_subtraction_can_overflow() {
    for (seed, mut net) in chains() {
        for sign in [-1., 1.] {
            net.stations[0].lon = sign * f64::MAX;
            net.stations[1].lon = -sign * f64::MAX;
            check(seed, &net, || {
                let graph = build_chain(&net);
                // MAX is 128 degrees modulo 360. From +128 to -128 the short arc is +104.
                let x = graph.nodes[1].at[0];
                assert!((x - sign * 104. * 111_320.).abs() < 1e-6, "x={x}");
            });
        }
    }
}

#[test]
fn invalid_coordinates_on_scheduled_stops_are_rejected() {
    for (seed, net) in chains() {
        let i = seed as usize % net.stations.len();
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let mut invalid = net.clone();
            invalid.stations[i].lon = value;
            let context = describe(seed, &invalid);
            assert!(context.contains(&format!("{value:?}")), "{context}");
            rejects(seed, &invalid, Error::NoLayout);
        }
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 90.000_001, -90.000_001] {
            let mut invalid = net.clone();
            invalid.stations[i].lat = value;
            rejects(seed, &invalid, Error::NoLayout);
        }
    }
}
