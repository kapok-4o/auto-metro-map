use auto_metro_map::{
    graph,
    model::{Line, MapLine, MapStation, Point, Station, Track},
    quality, Map, Network,
};

const MIXED: [Point; 4] = [[0., 0.], [12., 0.], [14., 2.], [17., 6.]];
const DIAGONAL: f64 = 2.0 * std::f64::consts::SQRT_2;
const SKEW: f64 = 5.0; // The last segment spans three cells across and four down.

fn add_track(network: &mut Network, map: &mut Map, id: &str, points: &[Point]) {
    let line = network.lines.len();
    let mut path = Vec::new();
    for (end, at) in [points[0], points[points.len() - 1]].into_iter().enumerate() {
        let station = format!("{id}{end}");
        path.push(station.clone());
        network.stations.push(Station {
            id: station.clone(),
            name: station.clone(),
            lon: at[0],
            lat: -at[1],
            ..Station::default()
        });
        map.stations.push(MapStation { id: station, at, lines: vec![line] });
    }
    network.lines.push(Line { id: id.into(), paths: vec![path], ..Line::default() });
    map.lines.push(MapLine { id: id.into(), ..MapLine::default() });
    map.tracks.push(Track { points: points.to_vec(), lines: vec![line] });
}

fn single_track(points: &[Point]) -> (Network, Map) {
    let mut network = Network::default();
    let mut map = Map::default();
    add_track(&mut network, &mut map, "A", points);
    (network, map)
}

// Supply the lengths from the fixture, independently of the engine's bearing test.
fn check(case: &str, network: &Network, map: &Map, on: &[f64], off: &[f64]) {
    let graph = graph::build(network).unwrap();
    let report = quality::measure_network(network, &graph, map);
    let aligned = on.iter().sum::<f64>();
    let total = aligned + off.iter().sum::<f64>();
    let expected = if off.is_empty() { 1.0 } else { aligned / total };
    let actual = report.on_axis;
    let detail = format!("{case}: on={on:?}, off={off:?}, total={total}, expected on_axis={expected}, actual={actual}");
    assert!((actual - expected).abs() < 1e-9, "{detail}");
    assert_eq!(report.off_axis_segments, off.len(), "{detail}");
    if total > 0.0 {
        assert_eq!(report.missing_hops, 0, "{detail}");
        assert_eq!(report.extra_hops, 0, "{detail}");
        assert_eq!(report.wrong_station_lines, 0, "{detail}");
    }
}

#[test]
fn subdivision_preserves_the_euclidean_length_ratio() {
    let (network, mut map) = single_track(&MIXED);
    check("original", &network, &map, &[12., DIAGONAL], &[SKEW]);

    let [start, corner, bend, end] = MIXED;
    map.tracks[0].points = vec![start, [3., 0.], corner, [13., 1.], bend, end];
    check("split horizontal and diagonal", &network, &map, &[3., 9., DIAGONAL / 2., DIAGONAL / 2.], &[SKEW]);

    map.tracks[0].points = vec![start, corner, bend, [15.5, 4.], end];
    check("split off-axis", &network, &map, &[12., DIAGONAL], &[SKEW / 2., SKEW / 2.]);
}

#[test]
fn reversed_and_shared_track_counts_once() {
    let (mut network, mut map) = single_track(&MIXED);
    // Only the mixed track gains services, so weighting by service would change the ratio.
    add_track(&mut network, &mut map, "B", &[[24., 0.], [24., 8.]]);
    let on = [12., DIAGONAL, 8.];
    let off = [SKEW];
    check("independent vertical track", &network, &map, &on, &off);

    map.tracks[0].points.reverse();
    check("reversed geometry", &network, &map, &on, &off);

    let mut reverse = network.lines[0].paths[0].clone();
    reverse.reverse();
    network.lines[0].paths.push(reverse.clone());
    check("return service", &network, &map, &on, &off);

    let shared = map.lines.len();
    network.lines.push(Line { id: "C".into(), paths: vec![reverse], ..Line::default() });
    map.lines.push(MapLine { id: "C".into(), ..MapLine::default() });
    map.tracks[0].lines.push(shared);
    for station in map.stations.iter_mut().filter(|s| s.lines.contains(&0)) {
        station.lines.push(shared);
    }
    check("shared track", &network, &map, &on, &off);
}

#[test]
fn fully_aligned_and_zero_length_drawings_score_one() {
    let (network, mut map) = single_track(&[[0., 0.], [0., 6.], [2., 4.]]);
    check("all aligned", &network, &map, &[6., DIAGONAL], &[]);

    map.stations[1].at = [0., 0.];
    map.tracks[0].points = vec![[0., 0.], [0., 0.]];
    check("coincident points", &network, &map, &[], &[]);

    map.tracks.clear();
    check("no tracks", &network, &map, &[], &[]);
}
