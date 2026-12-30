use auto_metro_map::{
    graph, math,
    model::{Line, Station},
    Network,
};
use std::collections::BTreeSet;

const HUB: &str = "hub";
const SHORT: &str = "short";

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        self.0
    }

    fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            items.swap(i, (self.next() >> 32) as usize % (i + 1));
        }
    }
}

fn station_id(arm: usize, depth: usize) -> String {
    format!("arm={arm}/station={depth}")
}

fn through_id(first: usize, opposite: usize) -> String {
    format!("through(arm={first},arm={opposite})")
}

fn station(id: String, lon: f64, lat: f64) -> Station {
    Station { name: id.clone(), id, lon, lat, ..Station::default() }
}

fn line(id: String, path: Vec<String>) -> Line {
    Line { name: id.clone(), id, color: "#000000".into(), paths: vec![path], ..Line::default() }
}

fn radial_network(lengths: &[usize], short_arm: usize, random: &mut Random) -> Network {
    let mut network = Network::default();
    network.stations.push(station(HUB.into(), 0., 0.));
    let phase = (random.next() % 1_000) as f64 / 1_000. * 0.04;
    let mut arms = Vec::new();
    for (arm, &count) in lengths.iter().enumerate() {
        let angle = phase + std::f64::consts::TAU * arm as f64 / lengths.len() as f64;
        let dx = math::cos(angle);
        let dy = math::cos(std::f64::consts::FRAC_PI_2 - angle);
        let mut ids = Vec::new();
        for depth in 1..=count {
            let id = station_id(arm, depth);
            let radius = 0.0012 * depth as f64 + (random.next() % 100) as f64 * 0.000_000_2;
            network.stations.push(station(id.clone(), radius * dx, radius * dy));
            ids.push(id);
        }
        arms.push(ids);
    }

    let half = arms.len() / 2;
    for arm in 0..half {
        let opposite = arm + half;
        let mut path: Vec<_> = arms[arm].iter().rev().cloned().collect();
        path.push(HUB.into());
        path.extend(arms[opposite].iter().cloned());
        network.lines.push(line(through_id(arm, opposite), path));
    }

    // Share a whole arm so removing the short service leaves all its tracks in use.
    let mut short: Vec<_> = arms[short_arm].iter().rev().cloned().collect();
    short.push(HUB.into());
    network.lines.push(line(SHORT.into(), short));
    network
}

type EdgeKey = [String; 2];

fn edge(a: &str, b: &str) -> EdgeKey {
    if a <= b {
        [a.to_owned(), b.to_owned()]
    } else {
        [b.to_owned(), a.to_owned()]
    }
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Fact {
    Station(String),
    Track(EdgeKey),
    Stop(String, String),
    Service(EdgeKey, String),
}

// Work out adjacency and service from arm numbers and depths, independently of the paths.
fn expected(lengths: &[usize], short_arm: Option<usize>) -> BTreeSet<Fact> {
    let mut facts = BTreeSet::from([Fact::Station(HUB.into())]);
    let half = lengths.len() / 2;
    for (arm, &count) in lengths.iter().enumerate() {
        let first = arm % half;
        let mut lines = vec![through_id(first, first + half)];
        if short_arm == Some(arm) {
            lines.push(SHORT.into());
        }
        for id in &lines {
            facts.insert(Fact::Stop(HUB.into(), id.clone()));
        }
        let mut previous = HUB.to_owned();
        for depth in 1..=count {
            let station = station_id(arm, depth);
            let track = edge(&previous, &station);
            facts.insert(Fact::Station(station.clone()));
            facts.insert(Fact::Track(track.clone()));
            for id in &lines {
                facts.insert(Fact::Stop(station.clone(), id.clone()));
                facts.insert(Fact::Service(track.clone(), id.clone()));
            }
            previous = station;
        }
    }
    facts
}

fn check(network: &Network, expected: &BTreeSet<Fact>, context: &str) {
    let graph = graph::build(network).unwrap_or_else(|error| panic!("{context}: graph build failed: {error}"));
    assert_eq!(graph.node_of.len(), network.stations.len(), "{context}: node_of length");
    let mut actual = BTreeSet::new();
    // Reject duplicates before comparing sets, including duplicate hub nodes and parallel copies of a track.
    let mut record = |fact: Fact| assert!(actual.insert(fact.clone()), "{context}: extra duplicate {fact:?}");
    let mut node_ids = Vec::with_capacity(graph.nodes.len());
    for (index, node) in graph.nodes.iter().enumerate() {
        let station = node.station.unwrap_or_else(|| panic!("{context}: extra crossing at node {index}"));
        let id = &network.stations[station].id;
        assert_eq!(graph.node_of[station], Some(index), "{context}: node_of mismatch for {id}");
        node_ids.push(id.as_str());
        record(Fact::Station(id.clone()));
        for &line in &node.lines {
            record(Fact::Stop(id.clone(), network.lines[line].id.clone()));
        }
    }
    for track in &graph.edges {
        let [a, b] = track.ends;
        let key = edge(node_ids[a], node_ids[b]);
        record(Fact::Track(key.clone()));
        for &line in &track.lines {
            record(Fact::Service(key.clone(), network.lines[line].id.clone()));
        }
    }
    assert!(
        &actual == expected,
        "{context}: missing={:?} extra={:?}",
        expected.difference(&actual).collect::<Vec<_>>(),
        actual.difference(expected).collect::<Vec<_>>()
    );
}

#[test]
fn radial_hub_network_is_consistent() {
    for (arms, seed) in [(4, 0x4d_31_a2), (6, 0x6e_72_b9), (8, 0x8c_93_d7)] {
        let mut random = Random(seed);
        let lengths: Vec<_> = (0..arms).map(|_| 2 + (random.next() % 3) as usize).collect();
        let short_arm = (random.next() >> 32) as usize % arms;
        let context = format!("seed={seed:#x} arms={arms} short_arm={short_arm}");
        let network = radial_network(&lengths, short_arm, &mut random);
        let names: BTreeSet<_> = network.stations.iter().map(|station| &station.name).collect();
        assert_eq!(names.len(), network.stations.len(), "{context}: duplicate station names");

        let full = expected(&lengths, Some(short_arm));
        check(&network, &full, &format!("{context} base"));

        let mut repeated = network.clone();
        for line in &mut repeated.lines {
            let original = line.paths[0].clone();
            line.paths.push(original.iter().rev().cloned().collect());
            line.paths.push(original);
        }
        check(&repeated, &full, &format!("{context} reversed and repeated"));

        let mut without = network.clone();
        without.lines.retain(|line| line.id != SHORT);
        check(&without, &expected(&lengths, None), &format!("{context} without short line"));

        let mut shuffled = network;
        random.shuffle(&mut shuffled.stations);
        random.shuffle(&mut shuffled.lines);
        check(&shuffled, &full, &format!("{context} shuffled"));
    }
}
