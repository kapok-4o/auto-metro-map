use auto_metro_map::{
    graph::{self, Edge, Graph},
    model::{Line, MapLine, MapStation, Station, Track},
    quality, Map, Network,
};
use std::collections::BTreeSet;

struct FixedSeed(u64);

impl FixedSeed {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        self.0
    }
}

fn station(id: impl Into<String>, x: i64, y: i64) -> Station {
    Station {
        id: id.into(),
        name: format!("station-{x}-{y}"),
        lon: x as f64 / 1_000_000.,
        lat: y as f64 / 1_000_000.,
        ..Station::default()
    }
}

fn network(crossings: usize) -> Network {
    let mut seed = FixedSeed(0x4d65_7472_6f4c_696e);
    let mut x_positions = BTreeSet::new();
    while x_positions.len() < crossings {
        x_positions.insert(1_000 + (seed.next() % 8_001) as i64);
    }
    let x_positions: Vec<_> = x_positions.into_iter().collect();

    let mut stations = vec![station("west", 0, 0), station("east", 10_000, 0)];
    let mut lines = vec![Line { id: "0".into(), paths: vec![vec!["west".into(), "east".into()]], ..Line::default() }];
    for (i, x) in x_positions.into_iter().enumerate() {
        let upper = format!("v{i}-upper");
        let lower = format!("v{i}-lower");
        stations.push(station(&upper, x, -1_000));
        stations.push(station(&lower, x, 1_000));
        lines.push(Line { id: (i + 1).to_string(), paths: vec![vec![upper, lower]], ..Line::default() });
    }
    Network { stations, lines, ..Network::default() }
}

fn map_from_graph(network: &Network, graph: &Graph) -> Map {
    let lines = network.lines.iter().map(|line| MapLine { id: line.id.clone(), ..MapLine::default() }).collect();
    let stations = network
        .stations
        .iter()
        .enumerate()
        .map(|(i, station)| {
            let node = graph.node_of[i].unwrap();
            MapStation { id: station.id.clone(), at: graph.nodes[node].at, lines: graph.nodes[node].lines.clone() }
        })
        .collect();
    let tracks = graph
        .edges
        .iter()
        .map(|edge| Track { points: edge.ends.map(|node| graph.nodes[node].at).to_vec(), lines: edge.lines.clone() })
        .collect();
    Map { lines, stations, tracks, ..Map::default() }
}

fn other_end(edge: &Edge, node: usize) -> usize {
    if edge.ends[0] == node {
        edge.ends[1]
    } else {
        assert_eq!(edge.ends[1], node);
        edge.ends[0]
    }
}

fn trace_horizontal(graph: &Graph, from: usize, to: usize, line: usize) -> Vec<usize> {
    let first = graph
        .edges
        .iter()
        .enumerate()
        .find(|(_, edge)| edge.ends.contains(&from) && edge.lines.contains(&line))
        .map(|(i, _)| i)
        .unwrap();
    let mut incoming = first;
    let mut node = other_end(&graph.edges[incoming], from);
    let mut crossings = Vec::new();
    let mut visited = BTreeSet::new();
    while node != to {
        assert!(visited.insert(node), "horizontal line looped after crossings {crossings:?}");
        assert!(graph.nodes[node].station.is_none(), "stopped at an unexpected station after crossings {crossings:?}");
        assert!(graph.nodes[node].lines.is_empty(), "crossing has stopping lines after crossings {crossings:?}");
        crossings.push(node);

        let exits: Vec<_> = graph
            .edges
            .iter()
            .enumerate()
            .filter(|(i, edge)| *i != incoming && edge.ends.contains(&node) && edge.lines.contains(&line))
            .map(|(i, _)| i)
            .collect();
        assert_eq!(exits.len(), 1, "horizontal exits at crossing {node}, after {crossings:?}");
        let outgoing = graph.straight_on(node, incoming, line).expect("horizontal continuation at crossing");
        assert_eq!(Some(outgoing), exits.first().copied(), "straight continuation after crossings {crossings:?}");
        assert_eq!(graph.edges[outgoing].lines.as_slice(), &[line], "vertical line joined the horizontal route");
        assert!(
            graph
                .edges
                .iter()
                .enumerate()
                .filter(|(i, edge)| *i != incoming && *i != outgoing && edge.ends.contains(&node))
                .all(|(_, edge)| !edge.lines.contains(&line)),
            "vertical exit joined the horizontal route after crossings {crossings:?}"
        );

        incoming = outgoing;
        node = other_end(&graph.edges[incoming], node);
    }
    crossings
}

#[test]
fn a_horizontal_line_through_crossings_has_one_physical_hop() {
    for crossings in 2..=5 {
        let network = network(crossings);
        let graph = graph::build(&network).unwrap();
        let station_count = 2 + 2 * crossings;
        assert_eq!(graph.node_of.len(), station_count);
        assert_eq!(graph.nodes.iter().filter(|node| node.station.is_some()).count(), station_count);
        assert_eq!(graph.nodes.len(), station_count + crossings);
        assert_eq!(graph.edges.len(), 3 * crossings + 1);

        let west = graph.node_of[0].unwrap();
        let east = graph.node_of[1].unwrap();
        let forward = trace_horizontal(&graph, west, east, 0);
        let backward = trace_horizontal(&graph, east, west, 0);
        assert_eq!(forward.len(), crossings, "forward crossings for {crossings} vertical lines");
        assert_eq!(backward, forward.iter().rev().copied().collect::<Vec<_>>(), "reverse crossing order");

        let map = map_from_graph(&network, &graph);
        let expected_hops = crossings + 1;
        let report = quality::measure_network(&network, &graph, &map);
        assert_eq!((report.hops, report.missing_hops), (expected_hops, 0), "crossings in travel order {forward:?}");

        let mut reversed = map.clone();
        for (i, track) in reversed.tracks.iter_mut().enumerate() {
            if i % 2 == 0 {
                track.points.reverse();
            }
        }
        reversed.tracks.reverse();
        let reversed_report = quality::measure_network(&network, &graph, &reversed);
        assert_eq!(
            (reversed_report.hops, reversed_report.missing_hops),
            (expected_hops, 0),
            "reordered tracks, crossings {forward:?}"
        );

        let cut_pair = [forward[(crossings - 1) / 2], forward[(crossings - 1) / 2 + 1]];
        let cut = graph
            .edges
            .iter()
            .position(|edge| edge.ends == [cut_pair[0].min(cut_pair[1]), cut_pair[0].max(cut_pair[1])])
            .unwrap();
        let mut broken = map;
        broken.tracks.remove(cut);
        let broken_report = quality::measure_network(&network, &graph, &broken);
        assert_eq!(broken_report.hops, expected_hops, "removed track between crossings {forward:?}");
        assert_eq!(broken_report.missing_hops, 1, "removed track between crossings {forward:?}");
    }
}
