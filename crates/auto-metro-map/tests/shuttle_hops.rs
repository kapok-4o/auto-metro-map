use auto_metro_map::{
    graph,
    model::{Line, MapLine, MapStation, Station, Track},
    quality::measure_network,
    Map, Network,
};
use std::collections::BTreeSet;

const BASE: [&str; 8] = ["A", "B", "C", "B", "A", "B", "C", "D"];

fn shuttle(paths: Vec<Vec<String>>) -> (Network, Map) {
    let mut network = Network::default();
    let mut map = Map::default();
    for (id, x) in [("A", 0.), ("B", 2.), ("C", 4.), ("D", 6.)] {
        network.stations.push(Station { id: id.into(), name: id.into(), lon: x, ..Station::default() });
        map.stations.push(MapStation { id: id.into(), at: [x, 0.], lines: vec![0] });
    }
    network.lines.push(Line { id: "S".into(), paths, ..Line::default() });
    map.lines.push(MapLine { id: "S".into(), ..MapLine::default() });
    for [a, b] in map.stations.array_windows() {
        map.tracks.push(Track { points: vec![a.at, b.at], lines: vec![0] });
    }
    (network, map)
}

fn check_shuttle(paths: Vec<Vec<String>>, reversals: usize) {
    let (network, mut map) = shuttle(paths);
    let paths = &network.lines[0].paths;
    let adjacent = paths.iter().flat_map(|path| path.array_windows());
    let pairs: BTreeSet<_> = adjacent.map(|[a, b]| [a.min(b).as_str(), a.max(b).as_str()]).collect();
    assert_eq!(pairs, BTreeSet::from([["A", "B"], ["B", "C"], ["C", "D"]]), "{paths:?}");

    let graph = graph::build(&network).unwrap();
    let check = |map: &Map, missing, stage: &str| {
        let r = measure_network(&network, &graph, map);
        assert_eq!((r.hops, r.missing_hops, r.extra_hops), (pairs.len(), missing, 0), "{stage}: {paths:?}");
        if missing == 0 {
            assert_eq!((r.acute_angles, r.bends_over_90), (reversals, reversals), "{stage}: {paths:?}");
        }
    };
    check(&map, 0, "complete");
    let middle = map.tracks.remove(1);
    assert_eq!(middle.points, [[2., 0.], [4., 0.]]);
    check(&map, 1, "without B-C");
    map.tracks.insert(1, middle);
    check(&map, 0, "restored");
}

fn check_directions(path: &[&str], reversals: usize) {
    let forward: Vec<_> = path.iter().map(|&id| id.to_owned()).collect();
    let reverse: Vec<_> = forward.iter().rev().cloned().collect();
    check_shuttle(vec![forward.clone()], reversals);
    check_shuttle(vec![reverse.clone()], reversals);
    check_shuttle(vec![forward, reverse], reversals);
}

#[test]
fn removing_the_round_trip_keeps_all_three_tracks() {
    let mut path = BASE.to_vec();
    check_directions(&path, 2); // B-C-B and B-A-B
    path.drain(1..5);
    assert_eq!(path, ["A", "B", "C", "D"]);
    check_directions(&path, 0);
}

#[test]
fn repeated_trips_share_one_track_per_station_pair() {
    // Repeat A-B-C-B-A, then add short C-B-C trips just before D.
    let mut path = BASE.to_vec();
    path.splice(5..5, ["B", "C", "B", "A"].repeat(2));
    check_directions(&path, 2);

    let before_d = path.len() - 1;
    path.splice(before_d..before_d, ["B", "C"].repeat(3));
    check_directions(&path, 3); // Only C-B-C introduces a new reversal.
    path.drain(before_d..before_d + 2);
    assert_eq!(&path[before_d..], ["B", "C", "B", "C", "D"]);
    check_directions(&path, 3);
}
