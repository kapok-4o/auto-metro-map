use auto_metro_map::{
    graph,
    model::{Line, Map, MapLine, MapStation, Network, Point, Station, Track},
    quality::{measure_network, measure_preview, Report},
};

fn station(id: &str, lon: f64, lat: f64) -> Station {
    Station { id: id.into(), lon, lat, ..Station::default() }
}

fn line(id: &str, stops: &[&str]) -> Line {
    Line { id: id.into(), paths: vec![stops.iter().map(|&s| s.into()).collect()], ..Line::default() }
}

fn marker(id: &str, at: Point, line: usize) -> MapStation {
    MapStation { id: id.into(), at, lines: vec![line] }
}

// A-B and C-D run along different latitudes. Only the drawing crosses them.
fn red_line() -> Network {
    Network {
        stations: vec![station("A", 0., 0.), station("B", 1., 0.)],
        lines: vec![line("red", &["A", "B"])],
        ..Network::default()
    }
}

const A: Point = [-4., 0.];
const B: Point = [4., 0.];
const C: Point = [0., -3.];
const D: Point = [0., 3.];

fn track(line: usize, points: &[Point]) -> Track {
    Track { lines: vec![line], points: points.to_vec() }
}

fn drawing(blue: &[Point]) -> Map {
    Map {
        lines: vec![MapLine { id: "red".into(), ..MapLine::default() }, MapLine { id: "blue".into(), ..MapLine::default() }],
        stations: vec![marker("A", A, 0), marker("B", B, 0), marker("C", blue[0], 1), marker("D", *blue.last().unwrap(), 1)],
        tracks: vec![track(0, &[A, B]), track(1, blue)],
        ..Map::default()
    }
}

fn crossings(report: &Report) -> (usize, usize) {
    (report.false_crossings, report.added_crossings)
}

#[track_caller]
fn check_crossing(net: &Network, original: &graph::Graph, mut map: Map, implicit: (usize, usize)) {
    for added in [false, true] {
        map.lines[1].added = added;
        let report = measure_network(net, original, &map);
        assert_eq!(crossings(&report), implicit, "measure_network, added={added}");
        assert_eq!(report.hard_violations, implicit.0, "{report:?}");

        for (ids, expected) in [(&[][..], (1, 0)), (&["unknown"][..], (1, 0)), (&["blue"][..], (0, 1))] {
            let report = measure_preview(net, original, &map, 0.3, ids);
            assert_eq!(crossings(&report), expected, "measure_preview, added={added}, ids={ids:?}");
            assert_eq!(report.hard_violations, expected.0, "{report:?}");
        }
    }
}

// Both termini of the proposed C-D line are already served by red.
fn existing_termini() -> (Network, graph::Graph, Map) {
    let mut net = red_line();
    net.stations.extend([station("C", 0., 1.), station("D", 1., 1.)]);
    net.lines[0] = line("red", &["C", "A", "B", "D"]);
    let original = graph::build(&net).unwrap();
    net.lines.push(line("blue", &["C", "D"]));

    let mut map = drawing(&[C, D]);
    map.stations[2].lines.push(0);
    map.stations[3].lines.push(0);
    map.tracks.extend([track(0, &[C, [-4., -3.], A]), track(0, &[B, [4., 3.], D])]);
    (net, original, map)
}

#[test]
fn new_line_between_existing_stations_needs_an_explicit_id() {
    let (net, original, map) = existing_termini();
    check_crossing(&net, &original, map, (1, 0));
}

#[test]
fn a_new_station_on_another_line_does_not_qualify_the_new_line() {
    let (mut net, original, mut map) = existing_termini();
    net.stations.push(station("E", 1., 2.));
    net.lines[0].paths[0].push("E".into());
    let e = [-3., 3.];
    map.stations.push(marker("E", e, 0));
    map.tracks.push(track(0, &[D, e]));
    check_crossing(&net, &original, map, (1, 0));
}

#[test]
fn extending_an_existing_line_to_a_new_station_does_not_exempt_it() {
    let mut net = red_line();
    net.stations.extend([station("E", -1., 1.), station("C", 0., 1.)]);
    net.lines.push(line("blue", &["E", "C"]));
    let original = graph::build(&net).unwrap();
    net.stations.push(station("D", 1., 1.));
    net.lines[1].paths[0].push("D".into());

    let mut map = drawing(&[C, D]);
    let e = [0., -6.];
    map.stations.push(marker("E", e, 1));
    map.tracks.push(track(1, &[e, C]));
    check_crossing(&net, &original, map, (1, 0));
}

fn new_line_and_stations() -> (Network, graph::Graph) {
    let mut net = red_line();
    let original = graph::build(&net).unwrap();
    net.stations.extend([station("C", 0., 1.), station("D", 1., 1.)]);
    net.lines.push(line("blue", &["C", "D"]));
    (net, original)
}

#[test]
fn only_measure_network_infers_a_new_line_serving_new_stations() {
    let (net, original) = new_line_and_stations();
    check_crossing(&net, &original, drawing(&[C, D]), (0, 1));
}

#[test]
fn one_new_stop_on_the_new_line_is_enough_for_inference() {
    let mut net = red_line();
    net.stations.push(station("C", 0., 1.));
    net.lines[0] = line("red", &["C", "A", "B"]);
    let original = graph::build(&net).unwrap();
    net.stations.push(station("D", 1., 1.));
    net.lines.push(line("blue", &["C", "D"]));

    let mut map = drawing(&[C, D]);
    map.stations[2].lines.push(0);
    map.tracks.push(track(0, &[C, [-4., -3.], A]));
    check_crossing(&net, &original, map, (0, 1));
}

#[test]
fn an_explicit_id_does_not_excuse_a_tangent_contact() {
    let (net, original) = new_line_and_stations();
    let map = drawing(&[[-3., -3.], [0., 0.], [3., -3.]]);
    let report = measure_preview(&net, &original, &map, 0.3, &["blue"]);
    assert_eq!(crossings(&report), (0, 0));
    assert_eq!(report.touching_corners, 1);
    assert_eq!(report.hard_violations, 1);
}

#[test]
fn an_explicit_id_does_not_excuse_overlapping_tracks() {
    let (net, original) = new_line_and_stations();
    // The strokes overlap without their centrelines meeting at either bend.
    let map = drawing(&[[-2., -3.], [-2., -0.1], [2., -0.1], [2., -3.]]);
    let report = measure_preview(&net, &original, &map, 0.3, &["blue"]);
    assert_eq!(crossings(&report), (0, 0));
    assert_eq!(report.track_overlaps, 1);
    assert_eq!(report.hard_violations, 1);
}
