use auto_metro_map::{
    graph,
    model::{Line, MapLine, MapStation, Point, Station, Track},
    quality, Map, Network,
};

// One stop per corner. Every side and stop interval spans two grid steps:
// 2 + 0 on an axis, 1 + 1 on a diagonal. Both length penalties vanish.
// The square has four right turns and four missing turns. The octagon
// has all eight 45-degree turns.
const SQUARE: f64 = (4.0 * (90.0 - 45.0) + 4.0 * 45.0) / 8.0;
const OCTAGON: f64 = 0.0;
const MEAN: f64 = (SQUARE + OCTAGON) / 2.0;

fn add_ring(network: &mut Network, map: &mut Map, id: &str, corners: &[Point]) {
    let line = network.lines.len();
    let mut path = Vec::new();
    for (i, &at) in corners.iter().enumerate() {
        let station = format!("{id}{i}");
        path.push(station.clone());
        network.stations.push(Station {
            id: station.clone(),
            name: station.clone(),
            lon: at[0],
            lat: -at[1],
            ..Station::default()
        });
        map.stations.push(MapStation { id: station, at, lines: vec![line] });
        let next = corners[(i + 1) % corners.len()];
        map.tracks.push(Track { points: vec![at, next], lines: vec![line] });
    }
    path.push(path[0].clone());
    network.lines.push(Line { id: id.into(), paths: vec![path], ..Line::default() });
    map.lines.push(MapLine { id: id.into(), ..MapLine::default() });
}

fn two_rings() -> (Network, Map) {
    let mut network = Network::default();
    let mut map = Map::default();
    let square = [[0., 0.], [2., 0.], [2., 2.], [0., 2.]];
    let octagon = [[9., 0.], [11., 0.], [12., 1.], [12., 3.], [11., 4.], [9., 4.], [8., 3.], [8., 1.]];
    add_ring(&mut network, &mut map, "square", &square);
    add_ring(&mut network, &mut map, "octagon", &octagon);
    (network, map)
}

fn check(case: &str, network: &Network, map: &Map, expected: f64, missing_hops: usize) {
    let graph = graph::build(network).unwrap();
    let report = quality::measure_network(network, &graph, map);
    let actual = report.ring_error;
    let detail = format!("{case}: square={SQUARE}, octagon={OCTAGON}, expected={expected}, actual={actual}");
    assert!((actual - expected).abs() < 1e-8, "{detail}");
    assert_eq!(report.missing_hops, missing_hops, "{detail}");
    assert_eq!(report.wrong_station_lines, 0, "{detail}");
}

#[test]
fn complete_rings_have_equal_weight_regardless_of_stop_count() {
    let (network, map) = two_rings();
    check("both complete", &network, &map, MEAN, 0);
}

#[test]
fn repeated_paths_on_one_line_do_not_give_its_ring_more_weight() {
    let (mut network, map) = two_rings();
    let square = network.lines[0].paths[0].clone();
    let reversed = square.iter().rev().cloned().collect();
    let mut rotated = square[..square.len() - 1].to_vec();
    rotated.rotate_left(1);
    rotated.push(rotated[0].clone());

    for (case, path) in [("duplicate", square), ("reversed", reversed), ("rotated", rotated)] {
        network.lines[0].paths.push(path);
        check(case, &network, &map, MEAN, 0);
    }
}

#[test]
fn a_missing_track_excludes_only_the_broken_ring() {
    let (network, map) = two_rings();
    for (line, case, remaining) in [(0, "broken square", OCTAGON), (1, "broken octagon", SQUARE)] {
        let mut broken = map.clone();
        let index = broken.tracks.iter().position(|track| track.lines == [line]).unwrap();
        broken.tracks.remove(index);
        check(case, &network, &broken, remaining, 1);
    }
}

#[test]
fn remapping_the_map_line_table_preserves_the_mean() {
    let (network, mut map) = two_rings();
    map.lines.swap(0, 1);
    for station in &mut map.stations {
        station.lines[0] = 1 - station.lines[0];
    }
    for track in &mut map.tracks {
        track.lines[0] = 1 - track.lines[0];
    }
    check("swapped map lines", &network, &map, MEAN, 0);
}
