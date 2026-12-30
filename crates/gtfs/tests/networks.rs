//! The examples are topology, not timetables. Give each path one trip so a
//! round trip can detect a missing branch even when station counts agree.

use auto_metro_map::{graph, lay_out, model::Mode, quality, Network, Options};
use auto_metro_map_gtfs::{read, Pick};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
    fs,
    path::Path,
    time::Instant,
};

fn timetable(network: &Network, quote_text: bool) -> BTreeMap<String, String> {
    let text = |field: &str| {
        if quote_text || field.contains([',', '"', '\r', '\n']) {
            format!("\"{}\"", field.replace('"', "\"\""))
        } else {
            field.to_owned()
        }
    };
    let mut stops = String::from("stop_id,stop_name,stop_lon,stop_lat\n");
    let mut routes = String::from("route_id,route_short_name,route_type\n");
    let mut trips = String::from("route_id,service_id,trip_id\n");
    let mut times = String::from("trip_id,stop_sequence,stop_id\n");
    for s in &network.stations {
        writeln!(stops, "{},{},{},{}", text(&s.id), text(&s.name), s.lon, s.lat).unwrap();
    }
    let mut trip = 0;
    for line in &network.lines {
        let kind = match line.mode {
            Mode::Metro => 1,
            Mode::Rail => 2,
            Mode::Tram => 0,
            Mode::Monorail => 12,
        };
        writeln!(routes, "{},{},{}", text(&line.id), text(&line.name), kind).unwrap();
        for path in &line.paths {
            trip += 1;
            writeln!(trips, "{},weekly,{trip}", text(&line.id)).unwrap();
            for (i, stop) in path.iter().enumerate() {
                writeln!(times, "{trip},{i},{}", text(stop)).unwrap();
            }
        }
    }
    BTreeMap::from([
        ("routes.txt".into(), routes),
        ("stops.txt".into(), stops),
        ("trips.txt".into(), trips),
        ("stop_times.txt".into(), times),
    ])
}

fn hops(network: &Network) -> BTreeSet<(&str, &str, &str)> {
    let mut result = BTreeSet::new();
    for line in &network.lines {
        for pair in line.paths.iter().flat_map(|p| p.windows(2)) {
            let (a, b) = (pair[0].as_str(), pair[1].as_str());
            if a != b {
                result.insert((line.id.as_str(), a.min(b), a.max(b)));
            }
        }
    }
    result
}

#[test]
fn all_example_networks_keep_their_stations_and_line_hops() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    if !dir.is_dir() {
        return;
    }
    let mut paths = Vec::new();
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_file() && entry.path().extension().is_some_and(|e| e == "json") {
            paths.push(entry.path());
        }
    }
    paths.sort();
    let pick = Pick { modes: vec![Mode::Metro, Mode::Tram, Mode::Monorail, Mode::Rail], ..Pick::default() };
    for path in paths {
        let source: Network = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let imported = read(&timetable(&source, true), &pick).unwrap();
        let minimal = read(&timetable(&source, false), &pick).unwrap();
        assert_eq!(serde_json::to_vec(&minimal).unwrap(), serde_json::to_vec(&imported).unwrap());
        let graph = graph::build(&imported).unwrap();
        let map = lay_out(&imported, &Options::default()).unwrap();
        let report = quality::measure(&graph, &map);
        let before = hops(&source);
        let after = hops(&imported);
        println!(
            "{}: lines={} paths={} stations={} hops={} line_hops={} missing={} labelled={} bends={} on_axis={:.4}",
            source.name,
            imported.lines.len(),
            imported.lines.iter().map(|l| l.paths.len()).sum::<usize>(),
            report.stations,
            report.hops,
            after.len(),
            report.missing_stations,
            report.labelled,
            report.bends,
            report.on_axis
        );
        assert_eq!(report.missing_stations, 0);
        assert_eq!(report.stations, source.stations.len());
        assert_eq!(source.lines.len(), imported.lines.len());
        assert!(before == after, "lost {:?}, added {:?}", before.difference(&after), after.difference(&before));
    }
}

#[test]
fn stop_times_keep_network_bytes_and_report_the_first_physical_line() {
    let mut files = BTreeMap::from([
        ("routes.txt".into(), include_str!("feed/routes.txt").to_owned()),
        ("stops.txt".into(), include_str!("feed/stops.txt").to_owned()),
        ("trips.txt".into(), include_str!("feed/trips.txt").to_owned()),
        ("stop_times.txt".into(), "trip_id,stop_id,stop_sequence\none,a1,0\none,b,1\none,d,2".into()),
    ]);
    let pick = Pick::default();
    let expected = serde_json::to_vec(&read(&files, &pick).unwrap()).unwrap();
    let prefix = concat!(
        "extra,trip_id,stop_id,stop_sequence,note\r\n",
        ",one,a1,0,\"東京,\"\"東\"\"\r\n西\"\r\n",
        "one,\"one\",b,1,\n\n",
    );
    files.insert("stop_times.txt".into(), format!("{prefix}南,one,d,2,"));
    assert_eq!(serde_json::to_vec(&read(&files, &pick).unwrap()).unwrap(), expected);

    for (row, message) in [
        ("南,one,,2,", "empty stop_id"),
        ("南,one,d,2", "expected 5 fields, found 4"),
        ("南,one,d,2,x\"y", "unexpected quote or text after closing quote"),
        ("\"南\r北\",one,d,2,\"x\"y", "unexpected quote or text after closing quote"),
        ("南,one,d,2,\"x\ny", "unterminated quoted field"),
    ] {
        files.insert("stop_times.txt".into(), format!("{prefix}{row}"));
        let error = read(&files, &pick).unwrap_err();
        assert_eq!((error.file, error.line, error.message.as_str()), ("stop_times.txt", 6, message));
    }
}

#[test]
#[ignore = "large synthetic feed for release measurements"]
fn two_million_stop_times() {
    let mut files = BTreeMap::new();
    files.insert("routes.txt".into(), "route_id,route_type\nM,1\n".into());
    let mut stops = String::from("stop_id,stop_name,stop_lat,stop_lon\n");
    for stop in 0..50 {
        writeln!(stops, "s{stop},Station {stop},50,{}", stop as f64 / 100.0).unwrap();
    }
    let mut trips = String::from("trip_id,route_id\n");
    for trip in 0..40_000 {
        writeln!(trips, "t{trip},M").unwrap();
    }
    files.insert("stops.txt".into(), stops);
    files.insert("trips.txt".into(), trips);
    let mut expected = None;
    for (interleaved, mixed) in [(false, false), (true, false), (false, true), (true, true)] {
        let times = files.entry("stop_times.txt".into()).or_default();
        times.clear();
        times.push_str("trip_id,arrival_time,departure_time,stop_id,stop_sequence\n");
        let quote = if mixed { "\"" } else { "" };
        for i in 0..2_000_000 {
            let (trip, stop) = if interleaved { (i % 40_000, i / 40_000) } else { (i / 50, i % 50) };
            writeln!(times, "t{trip},07:{stop:02}:00,07:{stop:02}:30,{quote}s{stop}{quote},{stop}").unwrap();
        }
        let bytes = times.len();
        let total: usize = files.values().map(String::len).sum();
        let start = Instant::now();
        let network = read(&files, &Pick::default()).unwrap();
        println!("interleaved={interleaved} mixed={mixed} stop_times={bytes} total={total} read={:?}", start.elapsed());
        let json = serde_json::to_vec(&network).unwrap();
        assert_eq!(&json, expected.get_or_insert_with(|| json.clone()));
        assert_eq!(network.stations.len(), 50);
        assert_eq!(network.lines[0].paths.len(), 1);
        assert_eq!(network.lines[0].paths[0].len(), 50);
    }
}
