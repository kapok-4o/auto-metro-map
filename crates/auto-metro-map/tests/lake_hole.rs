use auto_metro_map::{
    graph,
    model::{Label, Line, MapLine, MapStation, Point, Station, Track},
    water::{self, Geometry, Water},
    Map, Network, Options,
};

// Cast a vertical ray towards increasing y. A half-open x interval counts
// a crossing at a vertex once. Input rings need not repeat the first point.
fn contains(ring: &[Point], [x, y]: Point) -> bool {
    let mut crossings = 0;
    for (i, &[ax, ay]) in ring.iter().enumerate() {
        let [bx, by] = ring[(i + 1) % ring.len()];
        if (ax.min(bx)..ax.max(bx)).contains(&x) && ay + (x - ax) * (by - ay) / (bx - ax) > y {
            crossings += 1;
        }
    }
    crossings % 2 == 1
}

fn wet(rings: &[Vec<Point>], at: Point) -> bool {
    rings.iter().filter(|ring| contains(ring, at)).count() % 2 == 1
}

fn foreground(map: &Map) -> Vec<u8> {
    serde_json::to_vec(&(&map.lines, &map.stations, &map.tracks, &map.labels)).unwrap()
}

fn fixture() -> (Network, graph::Graph, Map) {
    let mut network = Network::default();
    let mut map = Map::default();
    // One cell per 0.002 degrees, with S3 moved one cell east.
    for (id, name, lon, x) in [("S1", "West", 0., 0.), ("S2", "Lake", 0.016, 8.), ("S3", "Island", 0.032, 17.)] {
        network.stations.push(Station { id: id.into(), name: name.into(), lon, lat: 0., ..Station::default() });
        map.stations.push(MapStation { id: id.into(), at: [x, 0.], lines: vec![0] });
        map.labels.push(Label { station: id.into(), text: vec![name.into()], at: [x, -1.], ..Label::default() });
    }
    let path = network.stations.iter().map(|s| s.id.clone()).collect();
    network.lines.push(Line { id: "L".into(), paths: vec![path], ..Line::default() });
    map.lines.push(MapLine { id: "L".into(), color: "#335577".into(), ..MapLine::default() });
    let graph = graph::build(&network).unwrap();
    for edge in &graph.edges {
        map.tracks.push(Track { points: edge.ends.map(|i| map.stations[i].at).to_vec(), lines: edge.lines.clone() });
    }
    (network, graph, map)
}

fn check_lake(rings: Vec<Vec<Point>>) {
    let (mut network, graph, mut map) = fixture();
    let expected: Vec<_> = network.stations.iter().map(|s| wet(&rings, [s.lon, s.lat])).collect();
    assert_eq!(expected, [false, true, false]);
    network.water.push(Water { name: "Lake".into(), names: Default::default(), geometry: Geometry::Area { rings } });
    let before = foreground(&map);
    map.water = water::place(&network, &graph, &map, &Options::default());
    assert_eq!(foreground(&map), before);

    let [Water { geometry: Geometry::Area { rings }, .. }] = map.water.as_mut_slice() else {
        panic!("expected one lake for {:?}", network.water);
    };
    assert_eq!(rings.len(), 2);
    for ring in rings.iter() {
        assert!(ring.len() >= 4);
        assert_eq!(ring.first(), ring.last());
    }
    let changed_stations = |rings: &[Vec<Point>]| {
        map.stations
            .iter()
            .zip(&expected)
            .filter_map(|(s, &was_wet)| (wet(rings, s.at) != was_wet).then_some(s.id.as_str()))
            .collect::<Vec<_>>()
    };
    let changed = changed_stations(rings);
    assert!(changed.is_empty(), "stations {changed:?} changed for {:?}", network.water);

    // Only the outer shore encloses S2, regardless of output order.
    rings.retain(|ring| contains(ring, map.stations[1].at));
    assert_eq!(rings.len(), 1);
    assert_eq!(changed_stations(rings), ["S3"]);
}

fn variants(ring: [Point; 4]) -> impl Iterator<Item = [Point; 4]> {
    (0..ring.len()).flat_map(move |start| {
        let mut forward = ring;
        forward.rotate_left(start);
        let mut backward = forward;
        backward[1..].reverse();
        [forward, backward]
    })
}

#[test]
fn lake_keeps_the_island_station_dry() {
    let shore = [[0.008, 0.016], [0.052, 0.016], [0.052, -0.016], [0.008, -0.016]];
    let island = [[0.024, 0.008], [0.040, 0.008], [0.040, -0.008], [0.024, -0.008]];
    for outer in variants(shore) {
        for inner in variants(island) {
            check_lake(vec![outer.to_vec(), inner.to_vec()]);
            check_lake(vec![inner.to_vec(), outer.to_vec()]);
        }
    }
}
