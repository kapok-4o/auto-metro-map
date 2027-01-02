use super::*;
use crate::{graph, lay_out, quality, Network};
use std::time::{Duration, Instant};

fn regular_map() -> Map {
    Map {
        name: "Test".into(),
        attribution: "Test data".into(),
        lines: vec![MapLine {
            id: "old".into(),
            name: "Old".into(),
            short: "O".into(),
            color: "#111111".into(),
            mode: Mode::Metro,
            added: false,
        }],
        stations: vec![
            MapStation { id: "a".into(), at: [0.0, 0.0], lines: vec![0] },
            MapStation { id: "b".into(), at: [4.0, 0.0], lines: vec![0] },
            MapStation { id: "block".into(), at: [2.0, 0.0], lines: vec![] },
        ],
        tracks: vec![Track { points: vec![[0.0, 0.0], [4.0, 0.0]], lines: vec![0] }],
        labels: vec![Label {
            station: "a".into(),
            text: vec!["Old A".into()],
            at: [0.3, 0.2],
            angle: 0.0,
            anchor: Anchor::Start,
            font_scale: None,
            bilingual: false,
        }],
        ..Map::default()
    }
}

fn new_line() -> NewLine {
    NewLine {
        id: "new".into(),
        name: "New Line".into(),
        short: "N".into(),
        color: "#222222".into(),
        stops: vec![
            Stop::Existing("a".into()),
            Stop::New { id: "n1".into(), name: "New One".into() },
            Stop::New { id: "n2".into(), name: "New Two".into() },
            Stop::Existing("b".into()),
        ],
    }
}

#[test]
fn adds_a_parallel_line_without_mutating_old_content() {
    let map = regular_map();
    let old_lines = serde_json::to_vec(&map.lines).unwrap();
    let old_tracks = serde_json::to_vec(&map.tracks).unwrap();
    let old_labels = serde_json::to_vec(&map.labels).unwrap();
    let grown = add_line(&map, &new_line(), &Options::default()).unwrap();

    assert_eq!(serde_json::to_vec(&map.lines).unwrap(), old_lines);
    assert_eq!(serde_json::to_vec(&map.tracks).unwrap(), old_tracks);
    assert_eq!(serde_json::to_vec(&map.labels).unwrap(), old_labels);
    let mut expected_stations = map.stations.clone();
    expected_stations[0].lines.push(1);
    expected_stations[1].lines.push(1);
    assert_eq!(serde_json::to_vec(&grown.stations[..3]).unwrap(), serde_json::to_vec(&expected_stations).unwrap());
    assert_eq!(grown.lines.len(), 2);
    assert_eq!(grown.stations.len(), 5);
    assert_eq!(grown.tracks.len(), 4);
    assert!(grown.stations[0].lines.contains(&1));
    assert!(grown.stations[1].lines.contains(&1));
    assert!(!grown.stations[2].lines.contains(&1));
    assert!(grown.labels.iter().any(|label| label.station == "n1"));
    assert!(grown.labels.iter().any(|label| label.station == "n2"));

    for track in &grown.tracks[1..] {
        for pair in track.points.windows(2) {
            assert!(octilinear(pair[0], pair[1]));
        }
        assert!(!track.points.windows(2).any(|new_segment| {
            map.tracks.iter().any(|old_track| {
                old_track.points.windows(2).any(|old_segment| {
                    let a = Stroke::new(new_segment[0], new_segment[1], INK);
                    let b = Stroke::new(old_segment[0], old_segment[1], INK);
                    det(a.axis, b.axis).abs() < EPS && a.bad_spacing(b)
                })
            })
        }));
        assert!(!track.points.windows(2).any(|segment| Stroke::new(segment[0], segment[1], INK).gap([2., 0.]) <= MARKER + INK));
    }
}

#[test]
fn snaps_off_grid_stations_without_moving_them() {
    let mut map = regular_map();
    map.stations[0].at = [0.23, 0.41];
    map.stations[1].at = [4.37, 0.41];
    map.tracks[0].points = vec![[0.23, 0.41], [4.37, 0.41]];
    let grown = add_line(&map, &new_line(), &Options::default()).unwrap();
    assert_eq!(grown.stations[0].at, [0.23, 0.41]);
    assert_eq!(grown.stations[1].at, [4.37, 0.41]);
    for track in &grown.tracks[1..] {
        assert!(track.points.windows(2).all(|pair| octilinear(pair[0], pair[1])));
    }
}

#[test]
fn extends_at_both_ends_and_can_start_without_old_stops() {
    let map = regular_map();
    let prefix = NewLine {
        stops: vec![
            Stop::New { id: "prefix".into(), name: "Prefix".into() },
            Stop::Existing("a".into()),
            Stop::Existing("b".into()),
        ],
        ..new_line()
    };
    let grown = add_line(&map, &prefix, &Options::default()).unwrap();
    assert_eq!(grown.stations.last().map(|station| station.id.as_str()), Some("prefix"));
    assert_eq!(grown.tracks.len(), map.tracks.len() + 2);

    let suffix = NewLine {
        id: "suffix".into(),
        stops: vec![
            Stop::Existing("a".into()),
            Stop::Existing("b".into()),
            Stop::New { id: "suffix-stop".into(), name: "Suffix".into() },
        ],
        ..new_line()
    };
    let grown = add_line(&map, &suffix, &Options::default()).unwrap();
    assert!(grown.stations.iter().any(|station| station.id == "suffix-stop"));
    assert_eq!(grown.tracks.len(), map.tracks.len() + 2);

    let all_new = NewLine {
        id: "new-only".into(),
        stops: vec![
            Stop::New { id: "free-a".into(), name: "Free A".into() },
            Stop::New { id: "free-b".into(), name: "Free B".into() },
        ],
        ..new_line()
    };
    let grown = add_line(&map, &all_new, &Options::default()).unwrap();
    assert!(grown.stations.iter().any(|station| station.id == "free-a"));
    assert!(grown.stations.iter().any(|station| station.id == "free-b"));
    assert_eq!(grown.tracks.len(), map.tracks.len() + 1);

    let one_old = NewLine {
        id: "one-old".into(),
        stops: vec![
            Stop::New { id: "before".into(), name: "Before".into() },
            Stop::Existing("a".into()),
            Stop::New { id: "after".into(), name: "After".into() },
        ],
        ..new_line()
    };
    let grown = add_line(&map, &one_old, &Options::default()).unwrap();
    assert_ne!(
        grown.stations.iter().find(|station| station.id == "before").map(|station| station.at),
        grown.stations.iter().find(|station| station.id == "after").map(|station| station.at)
    );
}

fn fixed_line(ids: &[&str]) -> NewLine {
    NewLine { stops: ids.iter().map(|id| Stop::Existing((*id).into())).collect(), ..new_line() }
}

#[test]
fn holds_the_same_side_along_a_shared_run() {
    let mut map = regular_map();
    map.labels.clear();
    map.stations[2].at = [8., 0.];
    // Store the second piece backwards. Its stored orientation must not
    // change which side of the bundle carries the new service.
    map.tracks.push(Track { points: vec![[8., 0.], [4., 0.]], lines: vec![0] });
    let line = fixed_line(&["a", "b", "block"]);
    let result = add_line(&map, &line, &Options::default()).unwrap();
    let offset = result.tracks[2].points[1][1];
    assert!((2. * INK..=0.25).contains(&offset.abs()));
    assert!((offset - result.tracks[3].points[1][1]).abs() < EPS);
    assert_eq!(
        serde_json::to_vec(&result).unwrap(),
        serde_json::to_vec(&add_line(&map, &line, &Options::default()).unwrap()).unwrap()
    );
}

#[test]
fn keeps_the_old_name_even_when_it_blocks_the_last_exit() {
    let mut map = regular_map();
    map.tracks.clear();
    map.stations.truncate(2);
    map.stations[1].at = [8., 0.];
    map.labels[0] = Label { station: "a".into(), text: vec!["Oak".into()], at: [0.32, 0.09], ..Label::default() };
    let line = fixed_line(&["a", "b"]);
    let detour = add_line_with_report(&map, &line, &Options::default()).unwrap();
    assert!(detour.moved_labels.is_empty());
    assert!(detour.map.tracks[0].points.len() > 2);
    // The only remaining ray would run through the original name.
    for &v in &DIR[1..] {
        map.tracks.push(Track { points: vec![[0.; 2], scale(v, 0.3)], lines: vec![0] });
    }
    let preview = add_line_with_report(&map, &line, &Options::default()).unwrap();
    assert_eq!(preview.level, 5);
    assert_eq!(preview.map.labels[0].at, map.labels[0].at);
    assert!(!preview.blockages.is_empty());
    assert!(crate::svg::visible_hop(&preview.map.tracks[map.tracks.len()].points));
    assert!(crate::svg::render(&preview.map, &crate::svg::Theme::light()).contains(r#"data-line="new""#));
}

#[test]
fn keeps_new_stops_clear_of_a_straight_crossing() {
    let mut map = regular_map();
    map.stations.truncate(2);
    map.labels.clear();
    map.tracks[0].points = vec![[2., -2.], [2., 2.]];
    let mut line = new_line();
    line.stops.remove(2);
    let grown = add_line(&map, &line, &Options::default()).unwrap();
    let [x, y] = grown.stations[2].at;
    assert!(y.abs() < EPS && (x - 2.).abs() > MARKER + INK);
    assert!(grown.tracks[1..].iter().all(|t| t.points.len() == 2));
}

#[test]
fn a_clear_track_can_still_need_room_for_a_marker() {
    let mut map = regular_map();
    map.stations[1].at = [1.2, 0.];
    map.stations[2].at = [0.6, 0.7];
    map.labels[0] =
        Label { station: "block".into(), text: vec!["Bay".into()], at: [0.6, 0.39], anchor: Anchor::Middle, ..Label::default() };
    map.tracks.clear();
    let mut line = new_line();
    line.stops.remove(2);
    let grown = add_line_with_report(&map, &line, &Options::default()).unwrap();
    assert!(grown.moved_labels.is_empty());
    assert_eq!(grown.map.labels[0].at, map.labels[0].at);
    assert!(!Sign::new(map.stations[2].at, &map.labels[0], 0.3).hides(grown.map.stations[3].at, MARKER * map.pen_scale()));
}

#[test]
fn rejects_nonfinite_geometry_and_repeated_stops() {
    let mut map = regular_map();
    let bad = fixed_line(&["a", "a"]);
    assert!(matches!(add_line(&map, &bad, &Options::default()), Err(Error::NoLayout)));
    map.labels[0].angle = f64::NAN;
    assert!(matches!(add_line(&map, &new_line(), &Options::default()), Err(Error::NoLayout)));
    map.labels.clear();
    map.tracks[0].points[1] = [f64::INFINITY, 0.];
    assert!(matches!(add_line(&map, &new_line(), &Options::default()), Err(Error::NoLayout)));
}

#[test]
fn rejects_bad_stops_without_panicking() {
    let map = regular_map();
    let line = NewLine {
        stops: vec![Stop::Existing("missing".into()), Stop::New { id: "n".into(), name: String::new() }],
        ..new_line()
    };
    assert!(matches!(
        add_line(&map, &line, &Options::default()),
        Err(Error::UnknownStation { line, station }) if line == "new" && station == "missing"
    ));
    let line =
        NewLine { stops: vec![Stop::Existing("a".into()), Stop::New { id: "a".into(), name: String::new() }], ..new_line() };
    assert!(matches!(add_line(&map, &line, &Options::default()), Err(Error::DuplicateId(id)) if id == "a"));
}

#[test]
fn grows_a_twenty_by_twenty_grid_quickly() {
    let mut map = Map { name: "Grid".into(), ..Map::default() };
    for y in 0..20 {
        for x in 0..20 {
            map.stations.push(MapStation { id: format!("{x}-{y}"), at: [x as f64, y as f64], lines: vec![] });
        }
    }
    for y in 0..20 {
        for x in 0..19 {
            let a = [x as f64, y as f64];
            let b = [(x + 1) as f64, y as f64];
            map.tracks.push(Track { points: vec![a, b], lines: vec![] });
        }
    }
    for x in 0..20 {
        for y in 0..19 {
            let a = [x as f64, y as f64];
            let b = [x as f64, (y + 1) as f64];
            map.tracks.push(Track { points: vec![a, b], lines: vec![] });
        }
    }
    let line = NewLine {
        id: "diagonal".into(),
        name: "Diagonal".into(),
        short: "D".into(),
        color: "#333333".into(),
        stops: (0..20).map(|i| Stop::Existing(format!("{i}-{i}"))).collect(),
    };
    let start = Instant::now();
    let grown = add_line(&map, &line, &Options::default()).unwrap();
    let elapsed = start.elapsed();
    println!(
        "20x20: old_stations={}, old_tracks={}, new_stops=20, new_tracks=19, grow={elapsed:?}",
        map.stations.len(),
        map.tracks.len()
    );
    assert!(elapsed < Duration::from_millis(if cfg!(debug_assertions) { 250 } else { 50 }), "20 by 20 grow took {elapsed:?}");
    assert_eq!(grown.tracks.len(), map.tracks.len() + 19);
    assert!(grown.tracks[map.tracks.len()..]
        .iter()
        .all(|track| track.points.windows(2).all(|pair| octilinear(pair[0], pair[1]))));
}

// Allocate the 19 hops in proportion to the drawn distances between
// fixed stops. An extension has a single fixed stop and 19 new ones.
fn route(map: &Map, ids: &str) -> NewLine {
    let anchors: Vec<_> = ids.split_whitespace().map(|id| map.stations.iter().find(|s| s.id == id).unwrap()).collect();
    let mut intervals = vec![1; anchors.len() - 1];
    for _ in anchors.len()..20 {
        let longest = (0..intervals.len()).max_by(|&i, &j| {
            let space = |k: usize| distance(anchors[k].at, anchors[k + 1].at) / intervals[k] as f64;
            space(i).total_cmp(&space(j))
        });
        if let Some(i) = longest {
            intervals[i] += 1;
        }
    }
    let mut stops = vec![Stop::Existing(anchors[0].id.clone())];
    let new_stop = |n| Stop::New { id: format!("extra-{n}"), name: format!("Park {n}") };
    for (count, station) in intervals.into_iter().zip(&anchors[1..]) {
        for _ in 1..count {
            stops.push(new_stop(stops.len()));
        }
        stops.push(Stop::Existing(station.id.clone()));
    }
    while stops.len() < 20 {
        stops.push(new_stop(stops.len()));
    }
    NewLine { stops, ..new_line() }
}

fn canvas(map: &Map) -> [f64; 4] {
    let image = crate::svg::render(map, &crate::svg::Theme::default());
    let bounds = image.split_once(r#"viewBox=""#).unwrap().1.split('"').next().unwrap();
    bounds.split_whitespace().map(|s| s.parse().unwrap()).collect::<Vec<_>>().try_into().unwrap()
}

// A heavy sheet is searched again with a lighter pen before the last level.
fn time_limit(base: &Map, grown: &Map, level: u8) -> Duration {
    let again = base.ink_scale != grown.ink_scale || base.ink_scale.is_some() && level == 5;
    Duration::from_millis(if again { 60 } else { 30 })
}

fn check(city: &str, kind: &str, network: &Network, map: &Map, line: &NewLine) -> bool {
    let start = Instant::now();
    let result = add_line_with_report(map, line, &Options::default());
    let elapsed = start.elapsed();
    let Addition { map: grown, moved_labels, level, .. } = result.unwrap_or_else(|e| panic!("{city} {kind}: {e}"));
    assert!(moved_labels.is_empty());
    if kind == "extend" {
        let [x, y, w, h] = canvas(map);
        let [u, v, width, height] = canvas(&grown);
        assert!(u < x || v < y || u + width > x + w || v + height > y + h, "{city} extension did not expand the canvas");
    }
    let new_stations = grown.stations.len() - map.stations.len();
    let added = &grown.tracks[map.tracks.len()..];
    let mut from = 0;
    for (i, stop) in line.stops.iter().enumerate() {
        let id = match stop {
            Stop::Existing(id) => id,
            Stop::New { id, name } => {
                assert!(grown.labels.iter().any(|l| l.station == *id && l.text.join(" ") == *name));
                id
            }
        };
        let station = grown.stations.iter().find(|s| s.id == *id).unwrap();
        assert!(station.lines.contains(&map.lines.len()));
        if i > 0 {
            assert_eq!(added[i - 1].points.last(), Some(&station.at));
        }
        if i < added.len() {
            assert_eq!(added[i].points.first(), Some(&station.at));
        }
        if i > 0 && (matches!(stop, Stop::Existing(_)) || i == added.len()) {
            // Each sample may slide by at most 45% of one interval.
            // Check cumulative distances, even if a hop spans a bend.
            let lengths = added[from..i].iter().map(|t| t.points.array_windows().map(|&[a, b]| distance(a, b)).sum::<f64>());
            let mean = lengths.clone().sum::<f64>() / (i - from) as f64;
            let mut position = 0.;
            for (k, d) in lengths.enumerate() {
                position += d;
                assert!((position - mean * (k + 1) as f64).abs() <= mean * 0.45 + EPS, "{city} spacing");
            }
            from = i;
        }
    }
    assert_eq!(new_stations, line.stops.iter().filter(|s| matches!(s, Stop::New { .. })).count());
    let changed: Vec<_> = map
        .labels
        .iter()
        .zip(&grown.labels)
        .filter_map(|(old, new)| {
            assert_eq!((&old.station, &old.text), (&new.station, &new.text));
            (serde_json::to_vec(old).unwrap() != serde_json::to_vec(new).unwrap()).then_some(old.station.clone())
        })
        .collect();
    assert_eq!(moved_labels, changed);
    for t in &grown.tracks[map.tracks.len()..] {
        for &[_, bend, _] in t.points.array_windows() {
            for old in &map.tracks {
                assert!(
                    old.points.array_windows().all(|&[p, q]| Stroke::new(p, q, INK).gap(bend) > EPS),
                    "{city} turn at crossing"
                );
            }
        }
    }
    assert_eq!(grown.lines.len(), map.lines.len() + 1);
    assert_eq!(grown.tracks.len(), map.tracks.len() + line.stops.len() - 1);
    assert_eq!(grown.labels.len(), map.labels.len() + new_stations);
    assert_eq!(serde_json::to_vec(&grown.tracks[..map.tracks.len()]).unwrap(), serde_json::to_vec(&map.tracks).unwrap());
    for (old, now) in map.stations.iter().zip(&grown.stations) {
        assert_eq!((old.id.as_str(), old.at), (now.id.as_str(), now.at));
    }
    // New stations have no geographic coordinates. Supply the new
    // service and ids for marker/label ownership, but retain the original
    // graph: geographic crossing and bearing scores do not apply to it.
    let graph = graph::build(network).unwrap();
    let mut expected = network.clone();
    let path = line
        .stops
        .iter()
        .map(|stop| match stop {
            Stop::Existing(id) => id.clone(),
            Stop::New { id, name } => {
                expected.stations.push(crate::model::Station { id: id.clone(), name: name.clone(), ..Default::default() });
                id.clone()
            }
        })
        .collect();
    expected.lines.push(crate::model::Line { id: line.id.clone(), paths: vec![path], ..Default::default() });
    let r = quality::measure_network(&expected, &graph, &grown);
    let headings: Vec<_> =
        grown.tracks[map.tracks.len()..].iter().flat_map(|t| t.points.array_windows().map(|&[a, b]| sub(b, a))).collect();
    let bends = headings.array_windows().filter(|&&[a, b]| turn(a, b) > 0.).count();
    let hits = [
        r.station_hits,
        r.track_overlaps,
        r.label_track_overlaps,
        r.label_marker_overlaps,
        r.label_label_overlaps,
        r.ambiguous_labels,
        r.off_axis_segments,
        r.acute_angles,
    ];
    println!(
        "{city} {kind} level={level} bends={bends} hits={hits:?} moved={} ms={:.3}",
        moved_labels.len(),
        elapsed.as_secs_f64() * 1000.
    );
    if !cfg!(debug_assertions) && line.stops.len() == 20 {
        assert!(elapsed < time_limit(map, &grown, level), "{city} {kind} took {elapsed:?}");
    }
    hits == [0; 8]
}

#[test]
fn checks_all_real_examples() {
    let mut attempted = 0;
    let mut clean = 0;
    let mut cities = 0;
    // Original ids near west, centre and east, then along the northern
    // rim, then a degree-one terminus. Targets were taken relative to
    // median longitude and latitude, at the 80th percentile of radii.
    for (city, center, arc, end) in [
        ("berlin", "s52 s39 s15", "s52 s170 s27 s13", "s26"),
        ("chengdu", "s338 s16 s84", "s338 s183 s318 s258", "a365"),
        ("guangzhou", "s325 s351 s86", "s327 s218 s239 s253", "s246"),
        ("london", "a282 s69 a344", "s54 s157 s171 s211", "a292"),
        ("paris", "s179 s114 s199", "s181 s323 s149 s74", "s105"),
        ("tokyo", "s63 s17 s7", "s63 a195 a215 s42", "s181"),
        ("vienna", "s64 s11 s57", "s1 s94 s99 s40", "s62"),
    ] {
        let source = match std::fs::read_to_string(format!("../../examples/{city}.json")) {
            Ok(source) => source,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => panic!("could not read {city}: {e}"),
        };
        let network: Network = serde_json::from_str(&source).unwrap();
        let map = lay_out(&network, &Options::default()).unwrap();
        cities += 1;
        if city == "paris" {
            // All eight rays at the nearest central station are occupied.
            // Entering it would require moving an existing lane.
            let preview = add_line_with_report(&map, &route(&map, "s179 s57 s199"), &Options::default()).unwrap();
            assert_eq!(preview.map.tracks.len(), map.tracks.len() + 19);
            assert_eq!(preview.level, 5);
        }
        let neighbours: std::collections::BTreeSet<_> = network
            .lines
            .iter()
            .flat_map(|l| &l.paths)
            .flat_map(|p| p.array_windows())
            .filter_map(|[a, b]| {
                if a == end {
                    Some(b)
                } else if b == end {
                    Some(a)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(neighbours.len(), 1, "{city} extension must start at a terminus");
        for (kind, ids) in [("cross", center), ("rim", arc), ("extend", end)] {
            attempted += 1;
            clean += usize::from(check(city, kind, &network, &map, &route(&map, ids)));
        }
        // Retain the original regression, including the London failure.
        let picks: Vec<_> = map.stations.iter().step_by((map.stations.len() / 4).max(1)).take(4).collect();
        if picks.len() < 2 {
            continue;
        }
        let line = NewLine {
            id: format!("grow-{city}"),
            name: format!("{city} test"),
            short: "G".into(),
            color: "#555555".into(),
            stops: picks
                .iter()
                .enumerate()
                .map(|(index, station)| {
                    if index % 2 == 1 {
                        Stop::New { id: format!("{city}-new-{index}"), name: format!("{city} new {index}") }
                    } else {
                        Stop::Existing(station.id.clone())
                    }
                })
                .chain(std::iter::once(Stop::Existing(picks.last().unwrap().id.clone())))
                .collect(),
        };
        attempted += 1;
        clean += usize::from(check(city, "original", &network, &map, &line));
    }
    println!("Legacy fixtures drawn={attempted} clean={clean}");
    assert_eq!(attempted, 4 * cities);
    assert_eq!(clean, attempted);
}

fn octilinear(a: Point, b: Point) -> bool {
    let dx = (a[0] - b[0]).abs();
    let dy = (a[1] - b[1]).abs();
    (dx > EPS || dy > EPS) && (dx <= EPS || dy <= EPS || (dx - dy).abs() < 1e-6)
}

// Match the editor's pinning convention, including the temporary label.
// The coordinates belong to the drawing, not to the geographic network.
fn pin(map: &mut Map, at: Point, n: usize) -> String {
    let id = format!("N1-{n}");
    map.stations.push(MapStation { id: id.clone(), at, lines: Vec::new() });
    map.labels.push(Label {
        station: id.clone(),
        at: add(at, [0.35, -0.21]),
        text: vec![format!("Stop {n}")],
        ..Label::default()
    });
    id
}

struct Random(u64);
impl Random {
    fn unit(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 32) as f64 / 4294967296.
    }
    fn index(&mut self, n: usize) -> usize {
        (self.unit() * n as f64) as usize
    }
}

fn scene(map: &Map) -> Scene {
    let indices = map.stations.iter().enumerate().map(|(i, s)| (&s.id, i)).collect();
    Scene::new(map, &indices, Options::default().text_size).unwrap()
}

fn check_witnesses(map: &Map, cases: &[(Point, Point, &str)]) {
    let original = serde_json::to_vec(map).unwrap();
    let mut objects = scene(map);
    // Keep the scene indices fixed while changing the order of the station lookup.
    let mut reordered = map.clone();
    reordered.stations.rotate_right(1);
    for &(a, b, expected) in cases {
        assert_eq!(objects.witness(map, a, b), expected, "{a:?} to {b:?}");
        assert_eq!(objects.witness(&reordered, a, b), expected, "reordered: {a:?} to {b:?}");
    }

    objects.markers.clear();
    objects.signs.clear();
    objects.tracks.clear();
    for &(a, b, _) in cases {
        let fallback = if a == b { "occupied click" } else { "approach or bend at crossing" };
        assert_eq!(objects.witness(map, a, b), fallback, "cleared: {a:?} to {b:?}");
    }
    assert_eq!(serde_json::to_vec(map).unwrap(), original);
}

#[test]
fn witness_names_the_intervening_station_only_inside_the_clearance() {
    let mut map = regular_map();
    map.tracks.clear();
    map.labels.clear();
    check_witnesses(
        &map,
        &[([0., 0.], [4., 0.], "station block"), ([0., CLEARANCE], [4., CLEARANCE], "approach or bend at crossing")],
    );
}

#[test]
fn witness_identifies_a_label_by_its_station_or_its_coordinates() {
    let mut map = regular_map();
    map.tracks.clear();
    let click = [2., 1.];
    map.labels.push(Label {
        station: "block".into(),
        text: vec!["Oak".into()],
        at: click,
        anchor: Anchor::Middle,
        ..Label::default()
    });
    // The diagonal passes through the name but misses its marker at [2, 0].
    let (a, b) = ([0., 3.], [5., -1.]);
    check_witnesses(&map, &[(a, b, "label block"), (click, click, "label block")]);

    map.labels[1].station = "missing".into();
    check_witnesses(&map, &[(a, b, "label at [2.0, 1.0]"), (click, click, "label at [2.0, 1.0]")]);
}

#[test]
fn witness_reports_the_parallel_or_clicked_segment_of_a_bent_track() {
    let mut map = regular_map();
    map.labels.clear();
    map.tracks[0].points = vec![[4., 0.], [4., -3.], [0., -3.], [0., 0.]];
    let click = [0., -1.5];
    let edge = [-(INK + MARKER + EPS), -1.5];
    let blank = [edge[0] - EPS, -1.5];
    check_witnesses(
        &map,
        &[
            ([-0.5, -2.], [-0.5, -1.], "parallel track segment 2"),
            (click, click, "track segment 2 at click"),
            (edge, edge, "track segment 2 at click"),
            (blank, blank, "occupied click"),
        ],
    );
}

#[test]
fn witness_excludes_a_track_at_the_parallelism_threshold() {
    let mut map = regular_map();
    map.labels.clear();
    map.stations.truncate(2);
    // A unit segment makes the sine of its angle to the horizontal exactly EPS.
    map.tracks[0].points = vec![[0., 0.], [(1. - EPS * EPS).sqrt(), EPS]];
    check_witnesses(&map, &[([0., 0.], [4., 0.], "approach or bend at crossing")]);
}

#[test]
fn nested_checkpoints_restore_map_and_obstacles() {
    let mut map = regular_map();
    let mut objects = scene(&map);
    let mut stops = new_line().stops;
    stops.insert(1, Stop::New { id: "mid".into(), name: String::new() });
    // Probe a marker, bare track and text separately on each line. The
    // marker probes are beyond the ink but still too close for a station.
    let room = |s: &Scene| {
        let extension = |x: f64| [[x - 0.35, -5.], [x, -3.], [x + 0.75, -5.]];
        [[[2., 0.35], [3., 0.], [0.75, 0.35]], extension(-2.), extension(4.)].map(|row| row.map(|p| s.room(p, false)))
    };
    let counts = |s: &Scene| (s.markers.len(), s.tracks.len(), s.signs.len());
    let original = serde_json::to_vec(&map).unwrap();
    let before = room(&objects);
    assert_eq!(before, [[false; 3], [true; 3], [true; 3]]);

    let outer = Checkpoint::new(&objects, &map);
    // Two bends and an unnamed stop give the inner checkpoint different
    // counts for scene strokes, drawn tracks and labels.
    let west = Course::new(vec![[0., 0.], [-1., 0.], [-2., -1.], [-2., -5.]]);
    objects.layout(&mut map, &stops[..3], &west).unwrap();
    let extended = serde_json::to_vec(&map).unwrap();
    let after_west = room(&objects);
    assert_eq!(after_west, [[false; 3], [false; 3], [true; 3]]);

    let inner = Checkpoint::new(&objects, &map);
    let east = Course::new(vec![[4., -5.], [4., 0.]]);
    objects.layout(&mut map, &stops[3..], &east).unwrap();
    assert_eq!(counts(&objects), (6, 5, 3));
    assert_eq!((map.stations.len(), map.tracks.len(), map.labels.len()), (6, 4, 3));
    assert_eq!(room(&objects), [[false; 3]; 3]);

    inner.restore_scene(&mut objects);
    inner.restore_map(&mut map);
    assert_eq!(counts(&objects), (5, 4, 2));
    assert!(!objects.accepts(&west.path));
    assert!(objects.accepts(&east.path));
    assert_eq!(room(&objects), after_west);
    assert_eq!(serde_json::to_vec(&map).unwrap(), extended);

    for _ in 0..2 {
        outer.restore_scene(&mut objects);
        outer.restore_map(&mut map);
        assert_eq!(counts(&objects), (3, 1, 1));
        assert!(objects.accepts(&west.path));
        assert!(objects.accepts(&east.path));
        assert_eq!(room(&objects), before);
        assert_eq!(serde_json::to_vec(&map).unwrap(), original);
    }
}

#[test]
fn retry_after_a_blocked_hop_matches_a_clean_route_and_diagnosis() {
    let map = regular_map();
    let original = serde_json::to_vec(&map).unwrap();
    let mut line = fixed_line(&["b", "a"]);
    line.stops.insert(0, Stop::New { id: "south".into(), name: "South".into() });
    let (a, b) = (map.stations[0].at, map.stations[1].at);
    let south = [4., 3.];
    let detour = vec![b, [2., -2.], a];

    let draw = |blocked_first: bool| {
        let (mut plan, mut result) = Plan::prepare(&map, &line, &Options::default()).unwrap();
        plan.scene.level = 1;
        plan.sections[0].paths = vec![Course::new(vec![south, b])];
        if blocked_first {
            // South and its name fit before the straight B-A hop hits the old station.
            let before = serde_json::to_vec(&result).unwrap();
            plan.sections[1].paths = vec![Course::new(vec![b, a])];
            assert!(!plan.try_connect(&mut result, &[]));
            assert_eq!(serde_json::to_vec(&result).unwrap(), before);
            assert!(plan.scene.room(south, false));
        }
        // The detour fits at level one but exceeds the shortest-route budget,
        // so check_hops must identify the original obstruction.
        plan.sections[1].paths = vec![Course::new(detour.clone())];
        assert!(plan.try_connect(&mut result, &[]));
        plan.check_hops(&result).unwrap();
        (result, plan.blockages)
    };

    let (retried, diagnostics) = draw(true);
    let (clean, expected) = draw(false);
    assert_eq!(retried.tracks[map.tracks.len()].points, [south, b]);
    assert_eq!(retried.tracks[map.tracks.len() + 1].points, detour);
    assert_eq!(serde_json::to_vec(&retried).unwrap(), serde_json::to_vec(&clean).unwrap());
    assert_eq!(diagnostics.len(), 1);
    let obstacle = &diagnostics[0];
    assert_eq!((obstacle.from, obstacle.to, obstacle.obstacle.as_str()), (1, 2, "station block"));
    assert_eq!(serde_json::to_vec(&diagnostics).unwrap(), serde_json::to_vec(&expected).unwrap());
    assert_eq!(serde_json::to_vec(&map).unwrap(), original);
}

// Start near actual stations. Follow a random compass bearing with small
// displacements on each hop. Sample only empty sites and stations with
// room for an exit. A saturated interchange is tested separately.
fn sample(base: &Map, objects: &Scene, random: &mut Random, attach: bool) -> (Map, NewLine) {
    let mut input = base.clone();
    let count = 3 + random.index(6);
    let first = random.index(base.stations.len());
    let start = base
        .stations
        .iter()
        .cycle()
        .skip(first)
        .take(base.stations.len())
        .find(|s| {
            !attach
                || DIR.into_iter().any(|u| {
                    !objects.tracks.iter().filter(|t| t.ends_at(s.at)).any(|t| {
                        let endpoint = if distance(s.at, t.a) < EPS { t.b } else { t.a };
                        let ray = sub(endpoint, s.at);
                        det(ray, u).abs() < EPS && dot(ray, u) > EPS
                    })
                })
        })
        .expect("an existing station with a free exit");
    let mut pos = start.at;
    let mut stops = Vec::new();
    let axis = DIR[random.index(8)];
    if attach {
        stops.push(Stop::Existing(start.id.clone()));
    }
    while stops.len() < count {
        let point = (0..256)
            .find_map(|i| {
                let r = 1. + i as f64 * 0.025;
                let v = add(scale(axis, 2. + 3. * random.unit()), scale(normal(axis), r * (2. * random.unit() - 1.)));
                let p = add(pos, v);
                objects.room(p, false).then_some(p)
            })
            .expect("no blank point near the sample");
        let id = pin(&mut input, point, stops.len() + 1);
        stops.push(Stop::Existing(id));
        pos = point;
    }
    (input, NewLine { stops, ..new_line() })
}

#[derive(Default)]
struct Stats {
    bends: Vec<f64>,
    ratios: Vec<f64>,
    errors: Vec<f64>,
    times: Vec<f64>,
    raw: Vec<f64>,
    spacing_exceptions: usize,
    early: usize,
    early_max: f64,
    crossings: usize,
    reversed: usize,
    attached: usize,
}

fn summary(v: &mut [f64]) -> String {
    if v.is_empty() {
        return "n/a".into();
    }
    v.sort_by(f64::total_cmp);
    let median = (v[(v.len() - 1) / 2] + v[v.len() / 2]) * 0.5;
    format!("{:.3}/{:.3}", median, v[v.len() - 1])
}

// Count only intersections involving one old and one new course.
// A transfer at a common endpoint is not a crossing. At an old elbow
// both incident segments may report the same intersection.
fn old_crossings(base: &Map, added: &[Track]) -> usize {
    let mut count = 0;
    for t in added {
        for old in &base.tracks {
            let mut points = Vec::new();
            for &[a, b] in t.points.array_windows() {
                let s = Stroke::new(a, b, INK);
                for &[p, q] in old.points.array_windows() {
                    let Some([d, _]) = s.crossing(Stroke::new(p, q, INK)) else { continue };
                    let at = add(a, scale(s.axis, d));
                    let endpoint = |track: &Track| {
                        track.points.first().into_iter().chain(track.points.last()).any(|&m| distance(m, at) < EPS)
                    };
                    if endpoint(t) && endpoint(old) {
                        continue;
                    }
                    if !points.iter().any(|&m| distance(m, at) < EPS) {
                        points.push(at)
                    }
                }
            }
            count += points.len();
        }
    }
    count
}

fn verify(
    base: &Map,
    input: &Map,
    line: &NewLine,
    result: &Addition,
    network: &Network,
    graph: &graph::Graph,
    stats: &mut Stats,
) {
    let grown = &result.map;
    let level = result.level;
    assert_eq!(serde_json::to_vec(&grown.labels[..base.labels.len()]).unwrap(), serde_json::to_vec(&base.labels).unwrap());
    assert_eq!(serde_json::to_vec(&grown.tracks[..base.tracks.len()]).unwrap(), serde_json::to_vec(&base.tracks).unwrap());
    assert_eq!(serde_json::to_vec(&grown.lines[..base.lines.len()]).unwrap(), serde_json::to_vec(&base.lines).unwrap());
    assert_eq!(grown.links, base.links);
    assert_eq!(grown.stations.len(), input.stations.len());
    assert_eq!(grown.labels.len(), input.labels.len());
    let mut net = network.clone();
    for (i, (s, t)) in input.stations.iter().zip(&grown.stations).enumerate() {
        assert_eq!(s.id, t.id);
        let radius = if i < base.stations.len() || level == 0 { 0. } else { 1. };
        assert!(distance(s.at, t.at) <= radius + EPS);
        if i >= base.stations.len() {
            let label = grown.labels.iter().find(|l| l.station == s.id).unwrap();
            let name = label.text.join(" ");
            assert_eq!(name, input.labels.iter().find(|l| l.station == s.id).unwrap().text[0]);
            net.stations.push(crate::model::Station { id: s.id.clone(), name, ..Default::default() });
        }
    }
    let path: Vec<_> = line
        .stops
        .iter()
        .map(|stop| match stop {
            Stop::Existing(id) => id.clone(),
            _ => unreachable!(),
        })
        .collect();
    let added = &grown.tracks[base.tracks.len()..];
    assert_eq!(added.len() + 1, path.len());
    let at = |id: &String| grown.stations.iter().find(|s| s.id == *id).unwrap().at;
    // Compare with the old tracks as they are drawn on the new sheet.
    let old = scene(&Map { ink_scale: grown.ink_scale, ..base.clone() });
    for (i, (t, [from, to])) in added.iter().zip(path.array_windows()).enumerate() {
        let (a, b) = (at(from), at(to));
        assert_eq!(t.points.first(), Some(&a));
        assert_eq!(t.points.last(), Some(&b));
        let forward = dot(sub(t.points[1], a), sub(b, a)) > 0.;
        stats.reversed += usize::from(!forward);
        assert!(forward || level == 5);
        let length = t.points.array_windows().map(|&[p, q]| distance(p, q)).sum::<f64>();
        let ratio = length / octile(sub(b, a));
        stats.bends.push((t.points.len() - 2) as f64);
        stats.ratios.push(ratio.max(1.));
        if level < 2 {
            stats.early_max = stats.early_max.max(ratio);
        }
        assert!(level == 5 || t.points.len() <= if level == 0 { 4 } else { 6 });
        assert!(level == 5 || ratio <= if level == 0 { 1.35 + EPS } else { 1.8 + EPS });
        if ratio > 1.35 + EPS {
            assert!(result.blockages.iter().any(|b| b.from == i && b.to == i + 1 && !b.obstacle.is_empty()), "{i}");
        }
        for &[p, q] in t.points.array_windows() {
            assert!(octilinear(p, q));
            let s = Stroke::new(p, q, INK);
            for &prev in &old.tracks {
                if det(s.axis, prev.axis).abs() < EPS {
                    let origin = sub(prev.a, p);
                    let x = dot(origin, s.axis);
                    let y = dot(sub(prev.b, p), s.axis);
                    let gap = det(origin, s.axis).abs();
                    if x.min(y).max(0.) + EPS < x.max(y).min(s.len) {
                        let bundle = old.ink + prev.radius;
                        if gap > bundle + 0.06 && gap < 1. - EPS {
                            stats.spacing_exceptions += 1;
                            assert_eq!(level, 5);
                        }
                        assert!(
                            gap >= bundle,
                            "level {level}, stops {from} {to}, gap {gap}, width {bundle}, new {p:?} {q:?}, old {:?} {:?}",
                            prev.a,
                            prev.b
                        );
                    }
                }
            }
        }
    }
    net.lines.push(crate::model::Line { id: line.id.clone(), paths: vec![path], ..Default::default() });
    let report = quality::measure_network(&net, graph, grown);
    // No geographic route is supplied for a click. Count normal track
    // crossings separately and keep all other quality checks enabled.
    stats.raw.push((report.hard_violations + report.added_crossings) as f64);
    let crossings = old_crossings(base, added);
    stats.crossings += crossings;
    assert_eq!(report.added_crossings, crossings, "unmatched crossings of existing tracks");
    assert_eq!(report.false_crossings, 0, "unexpected intersection within a line");
    let errors = report.hard_violations;
    if errors != 0 {
        eprintln!("errors={errors} {report:?}");
    }
    stats.errors.push(errors as f64);
}

// A short forced hop can hit an old sign even when the draft's own
// name is already clear. The ordinary length budget cannot span the row.
#[test]
fn preview_goes_around_a_row_of_fixed_names() {
    let mut base = Map { ink_scale: Some(1.2), ..Map::default() };
    for i in 0..5 {
        let x = (i as f64 - 2.) * 2.;
        let id = format!("old{i}");
        base.stations.push(MapStation { id: id.clone(), at: [x, 0.55], lines: vec![0] });
        base.labels.push(Label {
            station: id,
            text: vec!["Wide Stop".into()],
            at: [x, 0.108],
            anchor: Anchor::Middle,
            font_scale: base.ink_scale,
            ..Label::default()
        });
    }
    let [a, b] = [[-0.5, 1.5], [0.5, -1.5]];
    let mut map = base.clone();
    pin(&mut map, a, 1);
    pin(&mut map, b, 2);
    map.tracks.push(Track { points: vec![a, [-0.5, -0.5], b], lines: vec![1] });
    let mut paper = scene(&base);
    paper.level = 5;
    paper.markers.extend([a, b]);
    let mut input = map.clone();
    input.tracks.clear();
    assert!(!paper.accepts(&map.tracks[0].points));
    assert!(paper.repair(&input, &mut map, &[(0, 5), (1, 6)], &[(5, 5), (6, 6)], false));
    assert!(paper.accepts(&map.tracks[0].points));
    assert_eq!(serde_json::to_vec(&base.labels).unwrap(), serde_json::to_vec(&map.labels[..5]).unwrap());
}

#[test]
fn seeded_additions() {
    let mut total = Stats::default();
    let mut levels = [0usize; 6];
    for city in ["berlin", "chengdu", "guangzhou", "london", "paris", "tokyo", "vienna"] {
        let file = format!("../../examples/{city}.json");
        let source = match std::fs::read(&file) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => panic!("could not read {city}: {e}"),
        };
        let network: Network = serde_json::from_slice(&source).unwrap();
        let graph = graph::build(&network).unwrap();
        let base = lay_out(&network, &Options::default()).unwrap();
        assert_eq!(quality::measure_network(&network, &graph, &base).hard_violations, 0);
        let objects = scene(&base);
        let mut random = Random(0xf31b_0a24_191d_6c57);
        let mut stats = Stats::default();

        for index in 0..40 {
            let attach = index % 2 == 0;
            let (input, line) = sample(&base, &objects, &mut random, attach);
            let start = Instant::now();
            let result = add_line_with_report(&input, &line, &Options::default()).unwrap();
            let ms = start.elapsed().as_secs_f64() * 1000.;
            stats.times.push(ms);
            levels[result.level as usize] += 1;
            let n = stats.spacing_exceptions;
            stats.early += usize::from(result.level < 2);
            stats.attached += usize::from(attach);
            verify(&base, &input, &line, &result, &network, &graph, &mut stats);
            if result.level > 1 {
                assert!(!result.blockages.is_empty());
                println!(
                    "case {city} #{} level={} {ms:.2} ms, spacing conflicts={}",
                    index + 1,
                    result.level,
                    stats.spacing_exceptions - n
                );
            }
            assert_eq!(stats.errors.last(), Some(&0.), "{city} #{}", index + 1);
            if !cfg!(debug_assertions) {
                let limit = time_limit(&base, &result.map, result.level).as_secs_f64() * 1000.;
                assert!(ms < limit, "{city} #{} took {ms} ms", index + 1);
            }
        }
        total.spacing_exceptions += stats.spacing_exceptions;
        total.early += stats.early;
        total.early_max = total.early_max.max(stats.early_max);
        total.bends.extend(&stats.bends);
        total.ratios.extend(&stats.ratios);
        total.crossings += stats.crossings;
        total.reversed += stats.reversed;
        total.raw.extend(&stats.raw);
        total.errors.extend(&stats.errors);
        total.times.extend(&stats.times);
        println!(
            "{city} drawn={}/40 early={} attached={} hops={} bends={} ratio={} errors={} raw={} ms={} crossings={}",
            stats.errors.len(),
            stats.early,
            stats.attached,
            stats.bends.len(),
            summary(&mut stats.bends),
            summary(&mut stats.ratios),
            summary(&mut stats.errors),
            summary(&mut stats.raw),
            summary(&mut stats.times),
            stats.crossings
        );
        assert_eq!((stats.attached, stats.errors.len()), (20, 40));
        if city == "london" {
            // Representative free clicks relative to each landmark. The
            // reproduction gives neighbourhoods, not exact coordinates.
            let mut input = base.clone();
            let mut stops = Vec::new();
            for (name, offset) in [
                ("Boston Manor", [-1.95, -1.95]),
                ("West Hampstead", [-0.45, 1.5]),
                ("Highbury & Islington", [0.65, -0.76]),
                ("Royal Albert", [-0.35, -1.1]),
            ] {
                let station = network.stations.iter().find(|s| s.name == name).unwrap();
                let at = base.stations.iter().find(|s| s.id == station.id).unwrap().at;
                // Keep the click in the same neighbourhood if the new
                // name box now covers the original sample point.
                let origin = add(at, offset);
                let p = (-10..=10)
                    .flat_map(|x| (-10..=10).map(move |y| [x, y]))
                    .filter(|&[x, y]| x * x + y * y <= 100)
                    .map(|[x, y]| add(origin, [f64::from(x) * 0.2, f64::from(y) * 0.2]))
                    .filter(|&p| objects.room(p, false))
                    .min_by(|&a, &b| distance(a, origin).total_cmp(&distance(b, origin)))
                    .unwrap_or_else(|| panic!("a free click near {name}"));
                assert!(distance(p, origin) <= 2. + EPS);
                assert!(objects.room(p, false));
                stops.push(Stop::Existing(pin(&mut input, p, stops.len() + 1)));
            }
            let line = NewLine { stops, ..new_line() };
            let start = Instant::now();
            let result = add_line_with_report(&input, &line, &Options::default()).unwrap();
            let grown = &result.map;
            let elapsed = start.elapsed();
            let mut london = Stats::default();
            verify(&base, &input, &line, &result, &network, &graph, &mut london);
            assert_eq!(london.errors, [0.]);
            assert!(london.ratios.iter().all(|&r| r <= 1.35 + EPS), "ratios: {:?}", london.ratios);
            assert_eq!(
                serde_json::to_vec(&grown).unwrap(),
                serde_json::to_vec(&add_line(&input, &line, &Options::default()).unwrap()).unwrap()
            );
            println!("London landmarks bends={:?} ratios={:?} time={elapsed:?}", london.bends, london.ratios);
        }
    }
    // Larger names leave less free paper in a dense centre, so London
    // needs the wider search for about a quarter of the added lines.
    assert!(total.early * 100 >= total.times.len() * 80);
    println!(
        "Total spacing exceptions={} first two levels={} ({:.2}%) worst ratio={:.6}",
        total.spacing_exceptions,
        total.early,
        100. * total.early as f64 / total.times.len().max(1) as f64,
        total.early_max
    );
    println!("Total raw={} nonforward={}", total.raw.iter().sum::<f64>(), total.reversed);
    println!(
        "Total levels={levels:?} hops={} bends={} ratios={} errors={} sum={} ms={} crossings={}",
        total.bends.len(),
        summary(&mut total.bends),
        summary(&mut total.ratios),
        summary(&mut total.errors),
        total.errors.iter().sum::<f64>(),
        summary(&mut total.times),
        total.crossings
    );
}

#[test]
fn a_straight_crossing_does_not_need_a_detour() {
    let mut map = regular_map();
    map.stations.truncate(2);
    map.labels.clear();
    map.tracks[0].points = vec![[2., -1.], [2., 1.]];
    let line = fixed_line(&["a", "b"]);
    let grown = add_line(&map, &line, &Options::default()).unwrap();
    assert_eq!(grown.tracks[1].points, vec![[0., 0.], [4., 0.]]);
    map.tracks[0].points = vec![[0., 0.5], [4., 0.5]];
    let grown = add_line(&map, &line, &Options::default()).unwrap();
    let middle = &grown.tracks[1].points;
    assert_eq!(middle.len(), 4);
    let gap = (middle[1][1] - 0.5).abs();
    assert!(gap >= 1. - EPS || (0.16..=0.22).contains(&gap));
}

#[test]
fn a_pinned_marker_cannot_hide_a_name_or_land_on_a_track() {
    for at in [[0.5, 0.16], [1., 0.], [2., 0.]] {
        let mut map = regular_map();
        let id = pin(&mut map, at, 1);
        let result = add_line_with_report(&map, &fixed_line(&[&id, "b"]), &Options::default()).unwrap();
        assert!(result.level >= 4);
        assert!(distance(result.map.stations.last().unwrap().at, at) <= 1. + EPS);
    }
}

#[test]
fn occupied_forward_rays_do_not_justify_starting_backwards() {
    let mut map = regular_map();
    map.labels.clear();
    map.stations.truncate(2);
    map.tracks = [DIR[7], DIR[0], DIR[1]].map(|d| Track { points: vec![[0., 0.], d], lines: vec![0] }).into();
    let preview = add_line_with_report(&map, &fixed_line(&["a", "b"]), &Options::default()).unwrap();
    assert_eq!(preview.level, 5);
    assert!(preview.map.tracks.last().unwrap().points[1][0] >= 0.);
}

#[test]
fn a_shifted_click_stays_connected_to_its_extension() {
    let mut map = regular_map();
    let id = pin(&mut map, [1., 0.], 1);
    let line = NewLine {
        stops: vec![Stop::New { id: "west".into(), name: "West".into() }, Stop::Existing(id.clone()), Stop::Existing("b".into())],
        ..new_line()
    };
    let result = add_line_with_report(&map, &line, &Options::default()).unwrap();
    let at = result.map.stations[map.stations.len() - 1].at;
    assert!(result.level >= 4 && distance(at, [1., 0.]) <= 1. + EPS);
    assert_eq!(result.map.tracks[map.tracks.len()].points.last(), Some(&at));
    assert_eq!(result.map.tracks[map.tracks.len() + 1].points.first(), Some(&at));
    assert_eq!(serde_json::to_value(&result).unwrap()["level"], result.level);
}

#[test]
fn a_preview_cannot_lose_a_hop_at_screen_precision() {
    let mut map = regular_map();
    map.tracks.clear();
    map.labels.clear();
    let line = fixed_line(&["a", "b"]);
    // At 40 pixels per cell, 0.004 px survives vertex coalescing but
    // both coordinates would be printed as zero in the path.
    map.stations[1].at = [0.0001, 0.];
    assert!(matches!(preview_line(&map, &line, &Options::default()), Err(PreviewError::InvisibleHop { from: 0 })));
    map.stations[1].at = [0.0002, 0.];
    let visible = add_line(&map, &line, &Options::default()).unwrap();
    assert!(crate::svg::render(&visible, &crate::svg::Theme::default()).contains(r#"d="M0 0L0.01 0""#));
    // Coincident endpoints can still have a real loop between them.
    for (a, b) in [([0., 0.], [0., 0.]), ([0., 0.], [1e-10, 0.])] {
        map.stations[0].at = a;
        map.stations[1].at = b;
        let result = add_line(&map, &line, &Options::default()).unwrap();
        assert_eq!(result.tracks.len(), 1);
        assert_eq!(result.tracks[0].points.first(), Some(&a));
        assert_eq!(result.tracks[0].points.last(), Some(&b));
        assert!(crate::svg::visible_hop(&result.tracks[0].points));
    }
    map.stations[0].at = [f64::MAX, 0.];
    map.stations[1].at = [-f64::MAX, 0.];
    assert!(matches!(add_line(&map, &line, &Options::default()), Err(Error::NoLayout)));
}

#[test]
fn a_failed_return_to_the_first_stop_identifies_the_collapsed_hop() {
    let mut map = regular_map();
    map.tracks.clear();
    map.labels.clear();
    map.stations.truncate(2);
    let mut line = fixed_line(&["a", "a"]);
    line.stops.insert(1, Stop::New { id: "n".into(), name: "New".into() });
    for gap in [0.01, 1e-12] {
        map.stations[1].at = [gap, 0.];
        let before = serde_json::to_vec(&map).unwrap();
        assert!(matches!(preview_line(&map, &line, &Options::default()), Err(PreviewError::InvisibleHop { from: 0 })));
        assert!(matches!(add_line_with_report(&map, &line, &Options::default()), Err(Error::NoLayout)));
        assert_eq!(serde_json::to_vec(&map).unwrap(), before);
    }
}

// Run with the release wasm artifact built from the same revision. Stream
// the identical native fixtures to Node without writing any private maps.
#[test]
#[ignore = "requires Node and the release wasm module"]
fn wasm_previews() {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let js = r#"
const fs = require('node:fs');
const bytes = fs.readFileSync('../../target/wasm32-unknown-unknown/release/auto_metro_map_wasm.wasm');
const api = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports;
const encoder = new TextEncoder(), decoder = new TextDecoder();
function add(request) {
    const input = encoder.encode(JSON.stringify(request));
    const ptr = api.alloc(input.length);
    new Uint8Array(api.memory.buffer, ptr, input.length).set(input);
    const start = api.add_line(ptr, input.length);
    return JSON.parse(decoder.decode(new Uint8Array(api.memory.buffer, start, api.result_len())));
}
const timings = [];
async function benchmark() {
const input = require('node:readline').createInterface({input: process.stdin, crlfDelay: Infinity});
for await (const row of input) {
    const {city, index, request} = JSON.parse(row);
    // Compile the exported function once before measuring pointer moves.
    if (!timings.length) add(request);
    const t = performance.now();
    const result = add(request);
    const ms = performance.now() - t;
    if (result.error || result.tracks.length !== request.map.tracks.length + request.line.stops.length - 1) {
        throw new Error(city+' '+index+' invalid preview');
    }
    timings.push({city,index,ms});
}
timings.sort((a,b)=>a.ms-b.ms);
const n=timings.length;
for (const city of new Set(timings.map(t=>t.city))) {
    const a=timings.filter(t=>t.city===city).map(t=>t.ms);
    console.log(city, ((a[19]+a[20])/2).toFixed(3),a.at(-1).toFixed(3));
}
if (n) {
    console.log('Node wasm', n, 'median', (timings[(n-1)>>1].ms+timings[n>>1].ms)/2, 'slowest', timings.slice(-5));
    if (timings[n-1].ms>=30) throw new Error('Preview exceeded 30 ms');
}
}
benchmark().catch(e => { console.error(e); process.exitCode = 1; });
"#;
    let mut child = Command::new("node").args(["-e", js]).stdin(Stdio::piped()).spawn().unwrap();
    let mut pipe = child.stdin.take().unwrap();
    for city in ["berlin", "chengdu", "guangzhou", "london", "paris", "tokyo", "vienna"] {
        let source = match std::fs::read(format!("../../examples/{city}.json")) {
            Ok(data) => data,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => panic!("could not read {city}: {e}"),
        };
        let network: Network = serde_json::from_slice(&source).unwrap();
        let base = lay_out(&network, &Options::default()).unwrap();
        let objects = scene(&base);
        let mut random = Random(0xf31b_0a24_191d_6c57);
        for index in 1..=40 {
            let (input, line) = sample(&base, &objects, &mut random, index % 2 == 1);
            let stops: Vec<_> = line
                .stops
                .iter()
                .map(|stop| {
                    let Stop::Existing(id) = stop else { unreachable!() };
                    match input.stations[base.stations.len()..].iter().find(|s| s.id == *id) {
                        None => serde_json::json!({"id":id}),
                        Some(station) => {
                            let name = &input.labels.iter().find(|l| l.station == *id).unwrap().text[0];
                            serde_json::json!({"id":id,"name":name,"at":station.at})
                        }
                    }
                })
                .collect();
            let line = serde_json::json!({"id":line.id,"short":line.short,"name":line.name,"color":line.color,"stops":stops});
            serde_json::to_writer(&mut pipe, &serde_json::json!({"city":city,"index":index,"request":{"map":base,"line":line}}))
                .unwrap();
            writeln!(pipe).unwrap();
        }
    }
    drop(pipe);
    assert!(child.wait().unwrap().success());
}

#[test]
fn a_fold_that_clears_the_default_pen_can_overlap_after_enlargement() {
    let path = Course::new(vec![[0., 0.], [1., 0.], [1., 0.18], [0., 0.18]]);
    assert!(!path.crosses(&[], INK));
    assert!(path.crosses(&[], INK * 1.25));
    let end_to_end = Course::new(vec![[0., 0.], [1., 0.], [2., 0.]]);
    assert!(!end_to_end.crosses(&[], INK * 1.25));
}

// A name at a junction can fit between the tracks with its nearest
// corner facing the stop, even when neither edge can face it.
#[test]
fn a_corner_can_face_a_crowded_junction() {
    let mut map = Map::default();
    let center = [0., 0.];
    map.stations.push(MapStation { id: "hub".into(), at: center, lines: vec![0, 1, 2] });
    for (line, axis) in [DIR[0], DIR[2], DIR[7]].into_iter().enumerate() {
        for side in [-1., 1.] {
            let end = scale(axis, side * 3.);
            map.tracks.push(Track { points: vec![center, end], lines: vec![line] });
        }
    }
    for y in [-1., 1.] {
        map.stations.push(MapStation { id: format!("side{y}"), at: [0., y], lines: vec![1] });
    }
    let paper = scene(&map);
    let mut name = Label { station: "hub".into(), text: vec!["Westminster".into()], ..Default::default() };
    let sign = paper.place(center, &mut name).expect("a free corner between the tracks");
    assert!(matches!(name.angle, 0. | -45.));
    assert_eq!(name.font_scale, None);
    assert!(paper.tracks.iter().all(|&s| !sign.hits(s)));
    assert!(paper.markers[1..].iter().all(|&p| !sign.hides(p, paper.marker)));
    assert!(sign.sight.len < 0.4);
}

#[test]
fn even_a_forced_hop_keeps_all_existing_names_fixed() {
    let mut map = regular_map();
    map.tracks.clear();
    map.stations.truncate(2);
    map.labels.clear();
    for (id, x, y) in [("far", 1., 1.), ("near", 3., 0.6)] {
        map.stations.push(MapStation { id: id.into(), at: [x, y], lines: vec![0] });
        map.labels.push(Label {
            station: id.into(),
            text: vec!["Elm".into()],
            anchor: Anchor::Middle,
            at: [x, 0.09],
            ..Label::default()
        });
    }
    let line = fixed_line(&["a", "b"]);
    let (plan, mut result) = Plan::prepare(&map, &line, &Options::default()).unwrap();
    // Check both a crossed sight line and a forced hop through both names.
    let original = serde_json::to_vec(&map.labels).unwrap();
    result.tracks.push(Track { points: Vec::new(), lines: vec![1] });
    for y in [0.35, 0.] {
        result.tracks[0].points = vec![[0., y], [4., y]];
        plan.finish_names(&mut result);
        assert_eq!(serde_json::to_vec(&result.labels).unwrap(), original);
    }
}

#[test]
fn a_new_stop_moves_diagonally_to_fit_its_wrapped_name_between_old_tracks() {
    // Only the rightmost gap has room for a marker and two short rows.
    let mut map = Map::default();
    for (i, x) in [-0.75, -0.22, 0.31, 0.89].into_iter().enumerate() {
        let points = vec![[x, -3.], [x, 3.]];
        map.lines.push(MapLine { id: i.to_string(), ..Default::default() });
        for &at in &points {
            let id = map.stations.len().to_string();
            map.stations.push(MapStation { id: id.clone(), at, lines: vec![i] });
            map.labels.push(Label {
                station: id.clone(),
                text: vec![id],
                at: [x, at[1] * 1.15],
                anchor: Anchor::Middle,
                ..Default::default()
            });
        }
        map.tracks.push(Track { points, lines: vec![i] });
    }
    let old = scene(&map);
    let hits_track = |label: &Label| {
        crate::label::row_ink(label, old.size)
            .iter()
            .any(|row| old.tracks.iter().any(|t| row.intersects_track([t.a, t.b], t.radius)))
    };
    let draft = map.labels.len();
    let id = pin(&mut map, [0., 0.], 1);
    map.labels[draft].text = vec!["Xi An".into()];
    assert!(hits_track(&map.labels[draft]));

    let result = add_line(&map, &fixed_line(&["6", &id]), &Options::default()).unwrap();
    let [x, y] = result.stations[draft].at;
    let name = &result.labels[draft];
    assert!(!hits_track(name));
    assert!(x > 0.31 && x < 0.89 && y.abs() > EPS);
    assert_eq!(name.text, ["Xi", "An"]);
    assert_eq!(name.angle, 0.);
    assert_eq!(serde_json::to_value(&map.labels[..draft]).unwrap(), serde_json::to_value(&result.labels[..draft]).unwrap());
}
