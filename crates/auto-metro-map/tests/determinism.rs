use auto_metro_map::{lay_out, lay_out_detailed, svg, Network, Options};
use serde_json::{json, Value};
use std::{fs, io::ErrorKind, sync::Barrier, thread};

const CITIES: [&str; 7] = ["berlin", "chengdu", "guangzhou", "london", "paris", "tokyo", "vienna"];

fn network(city: &str) -> Option<Network> {
    match fs::read(format!("../../examples/{city}.json")) {
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        data => Some(serde_json::from_slice(&data.unwrap()).unwrap()),
    }
}

// Use the same UTF-8 bytes as the Wasm boundary, before a browser can
// round a number, drop signed zero or omit fields such as water.
fn draw(net: &Network) -> (Vec<u8>, String) {
    let map = lay_out(net, &Options::default()).unwrap();
    (serde_json::to_vec(&map).unwrap(), svg::render(&map, &svg::Theme::default()))
}

fn checksum(bytes: &[u8]) -> String {
    let hash = bytes.iter().fold(0xcbf29ce484222325_u64, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x100000001b3));
    format!("{hash:016x}")
}

#[test]
fn matches_shared_checksums() {
    let expected: Value = serde_json::from_str(include_str!("../../../web/tests/layout-checksums.json")).unwrap();
    for city in CITIES {
        let Some(net) = network(city) else { continue };
        let (map, svg) = draw(&net);
        let actual = json!({"map": checksum(&map), "svg": checksum(svg.as_bytes())});
        println!("{city} {actual}");
        assert_eq!(actual, expected[city], "{city}");
    }
}

#[test]
fn repeated_and_parallel_layouts_match() {
    const WORKERS: usize = 8;
    for city in CITIES {
        let Some(net) = network(city) else { continue };
        let first = draw(&net);
        assert!(draw(&net) == first, "second layout of {city}");
        let ready = Barrier::new(WORKERS);
        thread::scope(|scope| {
            for _ in 0..WORKERS {
                scope.spawn(|| {
                    ready.wait();
                    assert!(draw(&net) == first, "concurrent layout of {city}");
                });
            }
        });
    }
}

fn shuffle<T>(items: &mut [T], mut seed: usize) {
    for i in (1..items.len()).rev() {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        items.swap(i, seed % (i + 1));
    }
}

#[test]
fn input_order_does_not_affect_map_or_svg() {
    for city in ["london", "chengdu", "tiny", "berlin", "guangzhou", "paris", "tokyo", "vienna"] {
        let Some(net) = network(city) else { continue };
        let opts = Options::default();
        let map = lay_out(&net, &opts).unwrap();
        for seed in 0..4 {
            let mut net = net.clone();
            shuffle(&mut net.stations, 47 + seed);
            shuffle(&mut net.lines, 1701 + seed);
            let result = lay_out_detailed(&net, &opts).unwrap();
            for (station, i) in net.stations.iter().zip(result.station_of) {
                assert_eq!(station.id, result.map.stations[i.unwrap()].id);
            }
            for (line, i) in net.lines.iter().zip(result.line_of) {
                assert_eq!(line.id, result.map.lines[i].id);
            }
            let theme = svg::Theme::default();
            assert!(serde_json::to_vec(&map).unwrap() == serde_json::to_vec(&result.map).unwrap(), "{city} map");
            assert!(svg::render(&map, &theme) == svg::render(&result.map, &theme), "{city} svg");
        }
    }
}

#[test]
#[ignore = "release stability and timing check on all seven networks"]
fn small_coordinate_changes() {
    let seeds: [u32; 16] = [
        0xf13a69cd, 0x19bc3ab7, 0x6fd03485, 0xabb7c2cd, 0x657a1937, 0x3f857dc2, 0x1c20ae71, 0x854cb6f9, 0x60758ed3, 0xdb71f634,
        0xd07af732, 0x12ef7658, 0x613ae8d7, 0xaff294c0, 0x04458a11, 0x2b3f19ea,
    ];
    let mut total = std::time::Duration::ZERO;
    for city in ["berlin", "chengdu", "guangzhou", "london", "paris", "tokyo", "vienna"] {
        let Some(original) = network(city) else { continue };
        let options = Options::default();
        let start = std::time::Instant::now();
        let base = lay_out_detailed(&original, &options).unwrap();
        let time = start.elapsed();
        total += time;
        let expected = serde_json::to_vec(&base.map).unwrap();
        let theme = svg::Theme::default();
        let drawing = svg::render(&base.map, &theme);
        let mut bends = Vec::new();
        let mut scores = Vec::new();
        let mut times = Vec::new();
        for mut state in seeds {
            let seed = state;
            let mut net = original.clone();
            for station in &mut net.stations {
                for value in [&mut station.lon, &mut station.lat] {
                    state ^= state << 13;
                    state ^= state >> 17;
                    state ^= state << 5;
                    *value += (2. * f64::from(state) / f64::from(u32::MAX) - 1.) * 1e-7;
                }
            }
            let start = std::time::Instant::now();
            let result = lay_out_detailed(&net, &options).unwrap();
            times.push(start.elapsed());
            let q = result.report;
            assert_eq!((q.hard_violations, q.labelled), (0, q.stations), "{city} {seed:#x}");
            bends.push(q.bends as f64);
            scores.push(q.score);
            assert!(serde_json::to_vec(&result.map).unwrap() == expected, "{city} map {seed:#x}");
            assert!(svg::render(&result.map, &theme) == drawing, "{city} svg {seed:#x}");
        }
        bends.sort_by(f64::total_cmp);
        scores.sort_by(f64::total_cmp);
        times.sort();
        let median = |x: &[f64]| (x[7] + x[8]) * 0.5;
        let q = base.report;
        println!(
            "{city} {}/{} hard={} bends={}/{:.1} score={:.2}/{:.2} time={time:.1?} max={:.1?}",
            q.labelled,
            q.stations,
            q.hard_violations,
            bends[15],
            median(&bends),
            scores[0],
            median(&scores),
            times[15]
        );
        assert!(bends[15] <= 1.2 * median(&bends) && scores[0] >= 0.8 * median(&scores));
    }
    println!("Total {total:.1?}");
}

#[test]
fn short_crossing_approaches() {
    for (city, names) in [
        ("guangzhou", &[("1", "体育中心"), ("1", "体育西路")][..]),
        ("tokyo", &[("M", "本郷三丁目"), ("M", "後楽園"), ("G", "銀座"), ("A", "東日本橋")][..]),
    ] {
        let Some(net) = network(city) else { continue };
        let graph = auto_metro_map::graph::build(&net).unwrap();
        let map = lay_out(&net, &Options::default()).unwrap();
        for &(line, name) in names {
            let line = net.lines.iter().position(|l| l.id == line).unwrap();
            let station = net.stations.iter().position(|s| s.name == name).unwrap();
            let node = graph.node_of[station].unwrap();
            for (i, edge) in graph.edges.iter().enumerate() {
                if !edge.ends.contains(&node) || !edge.lines.contains(&line) {
                    continue;
                }
                let mut v = node;
                let mut e = i;
                let mut runs = Vec::<([i8; 2], f64)>::new();
                for _ in 0..graph.edges.len() {
                    let ends = graph.edges[e].ends;
                    let mut path = map.tracks[e].points.clone();
                    if ends[1] == v {
                        path.reverse();
                    }
                    for p in path.windows(2) {
                        let dx = p[1][0] - p[0][0];
                        let dy = p[1][1] - p[0][1];
                        let dir = [dx, dy].map(|v| (v / dx.abs().max(dy.abs())).round() as i8);
                        if let Some((_, length)) = runs.last_mut().filter(|r| r.0 == dir) {
                            *length += auto_metro_map::math::hypot(dx, dy);
                        } else {
                            runs.push((dir, auto_metro_map::math::hypot(dx, dy)));
                        }
                    }
                    v = if ends[0] == v { ends[1] } else { ends[0] };
                    let Some(next) = graph.straight_on(v, e, line) else { break };
                    e = next;
                }
                println!("{city} {name} {runs:.3?}");
                for turns in runs.windows(3) {
                    if turns[0].0 == turns[2].0 {
                        assert!(turns[1].1 >= 1. - 1e-8, "{city} {name} {turns:?}");
                    }
                }
            }
        }
    }
}
