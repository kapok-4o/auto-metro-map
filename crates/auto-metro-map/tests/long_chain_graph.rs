use auto_metro_map::{
    graph,
    model::{Line, Station},
    validate, Network,
};
use std::collections::{BTreeMap, BTreeSet};

fn chain(size: usize) -> (Network, Vec<String>) {
    let ids: Vec<_> = (0..size).map(|i| format!("S{i}")).collect();
    let stations = ids
        .iter()
        .enumerate()
        .map(|(i, id)| Station { id: id.clone(), name: format!("Stop {i}"), lon: i as f64 * 0.001, ..Station::default() })
        .collect();
    let line = Line { id: "A".into(), color: "#000000".into(), paths: vec![ids.clone()], ..Line::default() };
    (Network { stations, lines: vec![line], ..Network::default() }, ids)
}

fn pair(a: &str, b: &str) -> [String; 2] {
    if a <= b {
        [a.into(), b.into()]
    } else {
        [b.into(), a.into()]
    }
}

fn adjacent_pairs(ids: &[String]) -> BTreeSet<[String; 2]> {
    ids.windows(2).map(|window| pair(&window[0], &window[1])).collect()
}

fn first_pair_difference(context: &str, expected: &BTreeSet<[String; 2]>, actual: &BTreeSet<[String; 2]>) {
    if let Some(missing) = expected.difference(actual).next() {
        panic!("{context}: first missing station pair {missing:?}");
    }
    if let Some(extra) = actual.difference(expected).next() {
        panic!("{context}: first unexpected station pair {extra:?}");
    }
}

fn check_graph(network: &Network, ids: &[String], context: &str) -> BTreeSet<[String; 2]> {
    let errors = validate(network);
    assert!(errors.is_empty(), "{context}: validation errors {errors:?}");
    let graph = graph::build(network).unwrap_or_else(|error| panic!("{context}: graph build failed: {error:?}"));

    assert_eq!(graph.nodes.len(), ids.len(), "{context}: node count changed");
    assert_eq!(graph.node_of.len(), network.stations.len(), "{context}: node lookup length changed");
    for (station, lookup) in network.stations.iter().zip(&graph.node_of) {
        let node = lookup.unwrap_or_else(|| panic!("{context}: station {} has no graph node", station.id));
        if graph.nodes[node].station != Some(network.stations.iter().position(|candidate| candidate.id == station.id).unwrap()) {
            panic!("{context}: station {} maps to the wrong node", station.id);
        }
    }
    for (node, value) in graph.nodes.iter().enumerate() {
        if value.station.is_none() {
            panic!("{context}: node {node} is a false crossing");
        }
    }

    let mut actual = BTreeSet::new();
    let mut degree = vec![0; graph.nodes.len()];
    for (edge, value) in graph.edges.iter().enumerate() {
        if value.lines != [0] {
            panic!("{context}: edge {edge} has line numbers {:?}", value.lines);
        }
        for &node in &value.ends {
            degree[node] += 1;
        }
        let stations = value.ends.map(|node| {
            let station = graph.nodes[node].station.expect("checked above");
            network.stations[station].id.as_str()
        });
        let station_pair = pair(stations[0], stations[1]);
        if !actual.insert(station_pair.clone()) {
            panic!("{context}: duplicate graph edge {station_pair:?}");
        }
    }

    let station_indices: BTreeMap<_, _> =
        network.stations.iter().enumerate().map(|(i, station)| (station.id.as_str(), i)).collect();
    for (position, id) in ids.iter().enumerate() {
        let station = station_indices[id.as_str()];
        let node = graph.node_of[station].expect("checked above");
        let expected = if position == 0 || position + 1 == ids.len() { 1 } else { 2 };
        if degree[node] != expected {
            panic!("{context}: station {id} has degree {}, expected {expected}", degree[node]);
        }
    }

    let expected = adjacent_pairs(ids);
    first_pair_difference(context, &expected, &actual);
    assert_eq!(actual.len(), graph.edges.len(), "{context}: graph has duplicate station pairs");
    actual
}

fn shuffled_with_reverse_path(network: &Network, ids: &[String]) -> Network {
    let mut shuffled = network.clone();
    let mut state = 0x9e37_79b9_u64;
    for i in (1..shuffled.stations.len()).rev() {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let j = (state as usize) % (i + 1);
        shuffled.stations.swap(i, j);
    }
    shuffled.lines[0].paths.push(ids.iter().rev().cloned().collect());
    shuffled
}

#[test]
fn small_numeric_chain_reports_every_expected_hop() {
    let (network, ids) = chain(32);
    check_graph(&network, &ids, "small chain");
}

#[test]
fn long_numeric_chain_keeps_all_stations_and_hops_after_reordering() {
    let (network, ids) = chain(2048);
    let expected = adjacent_pairs(&ids);
    let original = check_graph(&network, &ids, "2048-station chain");

    let shuffled = shuffled_with_reverse_path(&network, &ids);
    let reversed = check_graph(&shuffled, &ids, "shuffled chain with reverse path");
    first_pair_difference("reordered graph versus original graph", &original, &reversed);
    first_pair_difference("original graph versus reordered graph", &reversed, &original);
    first_pair_difference("expected chain versus original graph", &expected, &original);
}
