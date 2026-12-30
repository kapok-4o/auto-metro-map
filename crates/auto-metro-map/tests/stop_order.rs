use auto_metro_map::{
    graph, lay_out_detailed,
    model::{Line, Point, Station},
    quality, svg, Map, Network, Options,
};

fn square(stops: [&str; 4]) -> Network {
    // B --- A
    // |     |
    // C --- D
    let corners = [("B", 0., 1.), ("A", 1., 1.), ("C", 0., 0.), ("D", 1., 0.)];
    let stations = corners
        .into_iter()
        .map(|(id, lon, lat)| Station { id: id.into(), name: id.into(), lon, lat, ..Station::default() })
        .collect();
    let line = Line {
        id: "1".into(),
        name: "Square".into(),
        color: "#005599".into(),
        paths: vec![stops.map(String::from).into()],
        ..Line::default()
    };
    Network { name: "Square".into(), stations, lines: vec![line], ..Network::default() }
}

fn station_pairs(map: &Map) -> Vec<[&str; 2]> {
    // This square has no crossings. Every track must end at two station markers.
    let station_at =
        |point: Option<&Point>| map.stations.iter().find(|s| Some(&s.at) == point).map_or("<unmatched>", |s| s.id.as_str());
    let mut pairs = Vec::new();
    for track in &map.tracks {
        let mut pair = [station_at(track.points.first()), station_at(track.points.last())];
        pair.sort_unstable();
        pairs.push(pair);
    }
    pairs.sort_unstable();
    pairs
}

fn checked_map(net: &Network, expected: [[&str; 2]; 3], case: &str) -> Map {
    let result = lay_out_detailed(net, &Options::transit())
        .unwrap_or_else(|err| panic!("{case}: no map for {:?}, expected {expected:?}: {err}", net.lines[0].paths));
    let map = result.map;
    let actual = station_pairs(&map);
    let detail = format!("{case}, path {:?}: actual {actual:?}, expected {expected:?}", net.lines[0].paths);
    assert_eq!(actual, expected, "{detail}");
    assert_eq!(result.report.hard_violations, 0, "{detail}");
    assert_eq!(map.stations.len(), net.stations.len(), "{detail}");
    assert_eq!(result.station_of.len(), net.stations.len(), "{detail}");
    for (station, index) in net.stations.iter().zip(result.station_of) {
        let id = index.and_then(|i| map.stations.get(i)).map(|s| &s.id);
        assert_eq!(id, Some(&station.id), "{detail}");
    }
    assert_eq!(map.lines.len(), net.lines.len(), "{detail}");
    assert_eq!(result.line_of, [0], "{detail}");
    assert_eq!(map.lines[0].id, net.lines[0].id, "{detail}");
    map
}

fn shuffle(stations: &mut [Station], mut seed: u32) {
    for i in (1..stations.len()).rev() {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        stations.swap(i, seed as usize % (i + 1));
    }
}

fn check_station_order(net: &Network, expected: [[&str; 2]; 3]) -> Map {
    let map = checked_map(net, expected, "original");
    let bytes = serde_json::to_vec(&map).unwrap();
    let theme = svg::Theme::default();
    let drawing = svg::render(&map, &theme);
    for seed in 47..51 {
        let mut shuffled = net.clone();
        shuffle(&mut shuffled.stations, seed);
        assert!(shuffled.stations.iter().zip(&net.stations).any(|(a, b)| a.id != b.id), "seed {seed} left stations in order");
        let other = checked_map(&shuffled, expected, &format!("seed {seed}"));
        let detail = || format!("seed {seed}: actual {:?}, expected {expected:?}", station_pairs(&other));
        assert!(serde_json::to_vec(&other).unwrap() == bytes, "map changed, {}", detail());
        assert!(svg::render(&other, &theme) == drawing, "SVG changed, {}", detail());
    }
    map
}

#[test]
fn stop_order_determines_which_side_is_missing() {
    let west_open = square(["B", "A", "D", "C"]);
    let north_open = square(["A", "D", "C", "B"]);
    let west_pairs = [["A", "B"], ["A", "D"], ["C", "D"]];
    let north_pairs = [["A", "D"], ["B", "C"], ["C", "D"]];
    let west_map = check_station_order(&west_open, west_pairs);
    let north_map = check_station_order(&north_open, north_pairs);

    for (reference, expected, matching, swapped) in
        [(&west_open, west_pairs, &west_map, &north_map), (&north_open, north_pairs, &north_map, &west_map)]
    {
        let graph = graph::build(reference).unwrap();
        for (map, counts) in [(matching, (0, 0)), (swapped, (1, 1))] {
            let report = quality::measure_network(reference, &graph, map);
            let actual = station_pairs(map);
            assert_eq!((report.missing_hops, report.extra_hops), counts, "actual {actual:?}, expected {expected:?}");
        }
    }
}
