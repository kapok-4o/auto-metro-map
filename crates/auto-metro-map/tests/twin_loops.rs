use auto_metro_map::{
    graph::{self, Graph},
    model::{Line, Station},
    route::Routed,
    space, Network, Options,
};

type Point = [f64; 2];
const EPSILON: f64 = 1e-8;

#[derive(Clone, Copy)]
struct Fixture {
    shared_segments: usize,
    compressed: bool,
    seed: u64,
}

fn fixture(fixture: Fixture) -> (Network, Graph, Routed) {
    let scale = if fixture.compressed { 0.55 } else { 2. };
    let stations = if fixture.shared_segments == 1 {
        vec![("a", [0., 0.]), ("b", [1., 0.]), ("c", [1., 1.]), ("d", [0., 1.]), ("e", [2., 0.]), ("f", [2., 1.])]
    } else {
        vec![
            ("a", [0., 0.]),
            ("b", [1., 0.]),
            ("m", [1., 0.5]),
            ("c", [1., 1.]),
            ("d", [0., 1.]),
            ("e", [2., 0.]),
            ("f", [2., 1.]),
        ]
    };
    let point = |p: Point| [scale * p[0], scale * p[1]];
    let mut network = Network::default();
    for (index, (id, at)) in stations.iter().enumerate() {
        let name_length = 2 + ((fixture.seed.rotate_left((index * 9) as u32) ^ index as u64) % 9) as usize;
        network.stations.push(Station {
            id: (*id).into(),
            name: format!("{id}{}", "x".repeat(name_length)),
            lon: at[0],
            lat: -at[1],
            ..Station::default()
        });
    }
    let left = if fixture.shared_segments == 1 {
        ["a", "b", "c", "d", "a"].as_slice()
    } else {
        ["a", "b", "m", "c", "d", "a"].as_slice()
    };
    let right = if fixture.shared_segments == 1 {
        ["b", "e", "f", "c", "b"].as_slice()
    } else {
        ["b", "e", "f", "c", "m", "b"].as_slice()
    };
    network.lines = [left, right]
        .into_iter()
        .enumerate()
        .map(|(i, path)| Line {
            id: ["left", "right"][i].into(),
            paths: vec![path.iter().map(|id| (*id).into()).collect()],
            ..Line::default()
        })
        .collect();

    let graph = graph::build(&network).unwrap();
    let at: Vec<_> = graph
        .nodes
        .iter()
        .map(|node| {
            let id = &network.stations[node.station.unwrap()].id;
            point(stations.iter().find(|(station, _)| station == id).unwrap().1)
        })
        .collect();
    let paths = graph.edges.iter().map(|edge| edge.ends.map(|i| at[i]).to_vec()).collect();
    (network, graph, Routed { at, paths })
}

fn length(path: &[Point]) -> f64 {
    path.windows(2)
        .map(|window| {
            let [a, b] = window else { unreachable!() };
            (((b[0] - a[0]) * (b[0] - a[0])) + ((b[1] - a[1]) * (b[1] - a[1]))).sqrt()
        })
        .sum()
}

fn node(network: &Network, graph: &Graph, id: &str) -> usize {
    let station = network.stations.iter().position(|station| station.id == id).unwrap();
    graph.node_of[station].unwrap()
}

fn edge_index(graph: &Graph, a: usize, b: usize) -> usize {
    graph
        .edges
        .iter()
        .position(|edge| edge.ends == [a.min(b), a.max(b)])
        .unwrap_or_else(|| panic!("missing edge between {a} and {b}"))
}

fn line_nodes(network: &Network, graph: &Graph, line: usize) -> Vec<usize> {
    network.lines[line].paths[0].iter().map(|id| node(network, graph, id)).collect()
}

fn oriented_path(graph: &Graph, routed: &Routed, edge: usize, start: usize, end: usize) -> Vec<Point> {
    let path = &routed.paths[edge];
    assert_eq!(path.first(), Some(&routed.at[graph.edges[edge].ends[0]]));
    assert_eq!(path.last(), Some(&routed.at[graph.edges[edge].ends[1]]));
    if graph.edges[edge].ends == [start, end] {
        path.clone()
    } else {
        assert_eq!(graph.edges[edge].ends, [end, start]);
        path.iter().rev().copied().collect()
    }
}

fn check_ring(network: &Network, graph: &Graph, routed: &Routed, line: usize) {
    let stops = line_nodes(network, graph, line);
    assert_eq!(stops.first(), stops.last());
    let mut walked = Vec::new();
    for pair in stops.windows(2) {
        let [start, end] = pair else { unreachable!() };
        let path = oriented_path(graph, routed, edge_index(graph, *start, *end), *start, *end);
        if walked.is_empty() {
            walked.extend(path);
        } else {
            assert_eq!(walked.last(), path.first());
            walked.extend(path.into_iter().skip(1));
        }
    }
    assert_eq!(walked.first(), walked.last());
    assert_eq!(walked.first(), Some(&routed.at[stops[0]]));
}

fn check_geometry(graph: &Graph, before: &Routed, after: &Routed) {
    assert_eq!(before.at.len(), after.at.len());
    assert_eq!(before.paths.len(), after.paths.len());
    for (edge, (old, new)) in graph.edges.iter().zip(before.paths.iter().zip(&after.paths)) {
        assert_eq!(old.len(), new.len());
        assert_eq!(new.first(), Some(&after.at[edge.ends[0]]));
        assert_eq!(new.last(), Some(&after.at[edge.ends[1]]));
        for (old_segment, new_segment) in old.windows(2).zip(new.windows(2)) {
            let old_vector = [old_segment[1][0] - old_segment[0][0], old_segment[1][1] - old_segment[0][1]];
            let new_vector = [new_segment[1][0] - new_segment[0][0], new_segment[1][1] - new_segment[0][1]];
            let old_length = length(old_segment);
            let new_length = length(new_segment);
            assert!(old_length > 0. && new_length > 0.);
            assert!((old_vector[0] * new_vector[1] - old_vector[1] * new_vector[0]).abs() <= EPSILON);
            assert!(old_vector[0] * new_vector[0] + old_vector[1] * new_vector[1] > 0.);
        }
    }
}

fn changed_rings(network: &Network, graph: &Graph, before: &Routed, after: &Routed) -> Vec<String> {
    network
        .lines
        .iter()
        .enumerate()
        .filter(|&(line, _)| {
            line_nodes(network, graph, line)
                .windows(2)
                .map(|pair| edge_index(graph, pair[0], pair[1]))
                .any(|edge| before.paths[edge] != after.paths[edge])
        })
        .map(|(_, service)| service.id.clone())
        .collect()
}

#[test]
fn shared_segment_keeps_both_loops_closed_after_fit() {
    let (network, graph, original) = fixture(Fixture { shared_segments: 1, compressed: false, seed: 0x51_7a });
    let fitted = space::fit(&network, &graph, &original, &Options::default());
    check_geometry(&graph, &original, &fitted);
    check_ring(&network, &graph, &fitted, 0);
    check_ring(&network, &graph, &fitted, 1);
    assert_eq!(graph.edges.iter().filter(|edge| edge.lines.len() == 2).count(), 1);
}

#[test]
fn two_shared_segments_remain_one_two_line_track_and_change_spacing() {
    let (network, graph, original) = fixture(Fixture { shared_segments: 2, compressed: true, seed: 0x9e_37 });
    let fitted = space::fit(&network, &graph, &original, &Options::default());
    check_geometry(&graph, &original, &fitted);
    check_ring(&network, &graph, &fitted, 0);
    check_ring(&network, &graph, &fitted, 1);
    assert_eq!(graph.edges.iter().filter(|edge| edge.lines.len() == 2).count(), 2);
    assert!(graph.edges.iter().filter(|edge| edge.lines.len() == 2).all(|edge| {
        let [a, b] = edge.ends;
        original.at[a] != original.at[b] && fitted.at[a] != fitted.at[b]
    }));
    assert!(graph
        .edges
        .iter()
        .zip(original.paths.iter().zip(&fitted.paths))
        .any(|(_, (old, new))| (length(old) - length(new)).abs() > EPSILON));
}

#[test]
fn moving_a_shared_endpoint_marks_both_loops_as_changed() {
    let (network, graph, original) = fixture(Fixture { shared_segments: 1, compressed: false, seed: 0x51_7a });
    let mut moved = original.clone();
    let shared_end = node(&network, &graph, "b");
    moved.at[shared_end][0] += 0.25;
    for (edge, path) in graph.edges.iter().zip(&mut moved.paths) {
        if edge.ends.contains(&shared_end) {
            let other = edge.ends.into_iter().find(|&v| v != shared_end).unwrap();
            *path = if edge.ends[0] == shared_end {
                vec![moved.at[shared_end], moved.at[other]]
            } else {
                vec![moved.at[other], moved.at[shared_end]]
            };
        }
    }
    assert_eq!(changed_rings(&network, &graph, &original, &moved), ["left", "right"]);
}
