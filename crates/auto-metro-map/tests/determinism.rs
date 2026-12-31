use auto_metro_map::{graph, lay_out, lay_out_detailed, quality, svg, Network, Options};
use serde_json::{json, Value};
use std::{fs, io::ErrorKind, sync::Barrier, thread, time::Instant};

const CITIES: [&str; 3] = ["chengdu", "london", "vienna"];
const EXTRA_CITIES: [&str; 4] = ["berlin", "guangzhou", "paris", "tokyo"];

fn network(city: &str) -> Option<Network> {
    match fs::read(format!("../../examples/{city}.json")) {
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        data => Some(serde_json::from_slice(&data.unwrap()).unwrap()),
    }
}

// Use the same UTF-8 bytes as the Wasm boundary, before a browser can
// round a number, drop signed zero or omit fields such as water.
fn draw(net: &Network) -> (Vec<u8>, String) {
    let map = lay_out(net, &Options::transit()).unwrap();
    (serde_json::to_vec(&map).unwrap(), svg::render(&map, &svg::Theme::default()))
}

fn painted_size(svg: &str) -> [f64; 2] {
    let view = svg.split_once("viewBox=\"").unwrap().1.split('"').next().unwrap();
    let mut size = view.split_ascii_whitespace().skip(2).map(|n| n.parse::<f64>().unwrap());
    [size.next().unwrap(), size.next().unwrap()]
}

fn painted_aspect(svg: &str) -> f64 {
    let [width, height] = painted_size(svg);
    width / height
}

fn measures(report: &quality::Report, ratio: f64) -> [f64; 3] {
    [report.score, report.bends as f64, ratio]
}

fn relative_change(before: [f64; 3], after: [f64; 3]) -> [f64; 3] {
    [0, 1, 2].map(|i| (after[i] - before[i]).abs() / if i == 2 { before[i] } else { before[i].abs().max(1.) })
}

fn same_targets(base: &graph::Graph, shifted: &Network) -> bool {
    let shifted = graph::build(shifted).unwrap();
    base.nodes.iter().map(|n| n.at).eq(shifted.nodes.iter().map(|n| n.at))
}

fn checksum(bytes: &[u8]) -> String {
    let hash = bytes.iter().fold(0xcbf29ce484222325_u64, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x100000001b3));
    format!("{hash:016x}")
}

fn assert_shared_checksums(city: &str, net: &Network, expected: &Value) {
    let classic = lay_out(net, &Options::classic()).unwrap();
    let schematic = lay_out(net, &Options::default()).unwrap();
    assert_eq!(schematic.style, auto_metro_map::Style::Schematic);
    for (before, after) in [
        (serde_json::to_vec(&classic.stations), serde_json::to_vec(&schematic.stations)),
        (serde_json::to_vec(&classic.tracks), serde_json::to_vec(&schematic.tracks)),
        (serde_json::to_vec(&classic.labels), serde_json::to_vec(&schematic.labels)),
    ] {
        assert!(before.unwrap() == after.unwrap(), "{city} geometry changed");
    }
    let result = lay_out_detailed(net, &Options::transit()).unwrap();
    let styled = &result.map;
    assert_eq!(result.report.hard_violations, 0, "{city}");
    assert_eq!(result.report.labelled, result.report.stations, "{city}");
    assert_eq!(serde_json::to_vec(&classic.stations).unwrap(), serde_json::to_vec(&styled.stations).unwrap(), "{city}");
    assert_eq!(serde_json::to_vec(&classic.tracks).unwrap(), serde_json::to_vec(&styled.tracks).unwrap(), "{city}");
    for (name, map) in [("classic", &classic), ("transit", styled), ("schematic", &schematic)] {
        let svg = svg::render(map, &svg::Theme::default());
        let actual = json!({"map": checksum(&serde_json::to_vec(map).unwrap()), "svg": checksum(svg.as_bytes())});
        println!("{city} {name} {actual}");
        assert_eq!(actual, expected[city][name], "{city} {name}");
    }
}

#[test]
fn matches_shared_checksums() {
    let expected: Value = serde_json::from_str(include_str!("../../../web/tests/layout-checksums.json")).unwrap();
    assert_eq!(expected.as_object().unwrap().len(), CITIES.len() + 1);
    for city in CITIES.into_iter().chain(["tiny"]) {
        let net = network(city).unwrap_or_else(|| panic!("missing required example {city}"));
        assert_shared_checksums(city, &net, &expected);
    }
}

#[test]
fn folded_guangzhou_matches_local_checksums() {
    let Some(net) = network("guangzhou") else { return };
    let before = lay_out_detailed(&net, &Options { fold_tails: false, ..Options::classic() }).unwrap();
    let after = lay_out_detailed(&net, &Options::classic()).unwrap();
    // Compare the same geometry and type policy with folding off. The old
    // absolute area included a mixture of transfer and ordinary sizes.
    assert!(after.report.label_fill >= 1.15 * before.report.label_fill);
    assert!(after.report.horizontal_ratio >= 0.95);
    assert_eq!(after.report.hard_violations, 0);
    assert_eq!(after.report.labelled, before.report.stations);
    let map = &after.map;
    assert_eq!(before.report.folded_termini, 0);
    assert!(after.report.folded_termini > 0);
    assert_eq!(after.report.wrong_fold_directions, 0);
    assert!(after.report.maximum_fold_angle.is_some_and(|angle| angle <= 60.));
    assert_eq!(after.report.crowded_name_pairs, 0);
    let theme = svg::Theme::default();
    let folded = svg::render(map, &theme);
    let width = painted_size(&folded)[0];
    for label in &map.labels {
        assert!(theme.text_size * theme.scale * label.font_scale.unwrap_or(1.) * 2600. / width >= 13.);
    }
    assert!(painted_size(&folded)[0] < painted_size(&svg::render(&before.map, &theme))[0]);
    let actual = json!({"map": checksum(&serde_json::to_vec(map).unwrap()), "svg": checksum(folded.as_bytes())});
    assert_eq!(actual, json!({"map": "de7e751071ec87b3", "svg": "2d898259bacd94c3"}));
}

#[test]
fn a_small_network_keeps_its_drawing_when_folding_is_requested() {
    let net = network("tiny").unwrap();
    let before = lay_out(&net, &Options::default()).unwrap();
    let after = lay_out(&net, &Options { fold_aspect_ratio: Some(0.8), ..Options::default() }).unwrap();
    assert_eq!(serde_json::to_vec(&before).unwrap(), serde_json::to_vec(&after).unwrap());
}

#[test]
fn repeated_and_parallel_layouts_match() {
    const WORKERS: usize = 8;
    for city in CITIES.into_iter().chain(EXTRA_CITIES) {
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
    for city in CITIES.into_iter().chain(["tiny"]).chain(EXTRA_CITIES) {
        let Some(net) = network(city) else { continue };
        let opts = Options::transit();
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
#[ignore = "release stability and timing check on available networks"]
fn small_coordinate_changes() {
    let seeds: [u32; 16] = [
        0xf13a69cd, 0x19bc3ab7, 0x6fd03485, 0xabb7c2cd, 0x657a1937, 0x3f857dc2, 0x1c20ae71, 0x854cb6f9, 0x60758ed3, 0xdb71f634,
        0xd07af732, 0x12ef7658, 0x613ae8d7, 0xaff294c0, 0x04458a11, 0x2b3f19ea,
    ];
    let mut total = std::time::Duration::ZERO;
    for city in CITIES.into_iter().chain(EXTRA_CITIES) {
        let Some(original) = network(city) else { continue };
        let options = Options::transit();
        let start = std::time::Instant::now();
        let base = lay_out_detailed(&original, &options).unwrap();
        let time = start.elapsed();
        total += time;
        let expected = serde_json::to_vec(&base.map).unwrap();
        let theme = svg::Theme::default();
        let drawing = svg::render(&base.map, &theme);
        let graph = graph::build(&original).unwrap();
        let before = measures(&base.report, painted_aspect(&drawing));
        let mut bends = Vec::new();
        let mut scores = Vec::new();
        let mut times = Vec::new();
        for seed in seeds {
            let net = jitter(&original, seed);
            let start = std::time::Instant::now();
            let result = lay_out_detailed(&net, &options).unwrap();
            times.push(start.elapsed());
            let q = result.report;
            assert_eq!((q.hard_violations, q.labelled), (0, q.stations), "{city} {seed:#x}");
            bends.push(q.bends as f64);
            scores.push(q.score);
            let rendered = svg::render(&result.map, &theme);
            if same_targets(&graph, &net) {
                assert!(serde_json::to_vec(&result.map).unwrap() == expected, "{city} map {seed:#x}");
                assert!(rendered == drawing, "{city} svg {seed:#x}");
            }
            let change = relative_change(before, measures(&q, painted_aspect(&rendered)));
            assert!(change.iter().all(|&r| r <= 0.05), "{city} {seed:#x} {change:?}");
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
#[ignore = "release matrix with five paper sizes and eight simultaneous layouts"]
fn paper_layouts() {
    let mut total_base = 0.;
    let mut total_paper = 0.;
    let mut slowest = 0_f64;
    let mut misses = Vec::new();
    for city in CITIES {
        let net = network(city).expect("reference network");
        let mut shuffled = net.clone();
        shuffle(&mut shuffled.stations, 47);
        shuffle(&mut shuffled.lines, 1701);
        for line in &mut shuffled.lines {
            shuffle(&mut line.paths, 127);
        }
        shuffle(&mut shuffled.links, 71);
        let jittered = jitter(&net, 0xf13a69cd);
        let theme = svg::Theme::default();
        let sample = |options: &Options| {
            let mut times = [0.; 5];
            let mut last = None;
            for time in &mut times {
                let start = Instant::now();
                let result = lay_out_detailed(&net, options).unwrap();
                let rendered = svg::render(&result.map, &theme);
                *time = start.elapsed().as_secs_f64();
                last = Some((result, rendered));
            }
            times.sort_by(f64::total_cmp);
            (last.unwrap(), times[2])
        };
        let default = Options::transit();
        let ((base, _), baseline) = sample(&default);
        let graph = graph::build(&net).unwrap();
        let before = quality::measure_paper(&net, &graph, &base.map, default.text_size);
        let mut cases = Vec::new();
        for target in [0.62, 0.72, 1., 1.4, 1.78] {
            let options = Options { target_aspect_ratio: Some(target), ..Options::transit() };
            let ((result, rendered), time) = sample(&options);
            let q = &result.report;
            let fit = result.map.aspect.unwrap();
            let ratio = time / baseline;
            slowest = slowest.max(ratio);
            total_base += baseline;
            total_paper += time;
            let paper = q.paper.unwrap();
            println!(
                "{city} {target:.2} actual={:.5} error={:.4}% names={}/{} hard={} bends={}/{} ring={:.7}/{:.7} tail={:.3}/{:.3} centre={:.2}/{:.2}% {:.1}/{:.1} ms ({ratio:.3}x)",
                fit.actual, fit.relative_error.abs() * 100., q.labelled, q.stations, q.hard_violations, q.bends, base.report.bends,
                q.ring_error, base.report.ring_error, paper.long_hop_ratio, before.long_hop_ratio,
                100. * paper.centre_area, 100. * before.centre_area, time * 1000., baseline * 1000.
            );
            assert_eq!((q.hard_violations, q.labelled), (0, q.stations), "{city} {target}");
            assert!(q.bends * 10 <= base.report.bends * 11, "{city} {target}");
            assert!(q.ring_error <= base.report.ring_error + 1e-7, "{city} {target}");
            if target < 1. {
                assert!(paper.long_hop_ratio <= 1.2 * before.long_hop_ratio, "{city} {target} long hops");
                assert!(paper.centre_area >= 0.8 * before.centre_area, "{city} {target} centre area");
            }
            if fit.relative_error.abs() > 0.03 || ratio > 4. || (city == "london" && time > 1.5) {
                misses.push(format!("{city} {target:.2} error={:.2}% {time:.3}s ({ratio:.2}x)", fit.relative_error * 100.));
            }
            let jittered_result = lay_out_detailed(&jittered, &options).unwrap();
            let jittered_draw = svg::render(&jittered_result.map, &theme);
            let change =
                relative_change(measures(q, fit.actual), measures(&jittered_result.report, painted_aspect(&jittered_draw)));
            assert!(change.iter().all(|&r| r <= 0.05), "{city} {target} {change:?}");
            if same_targets(&graph, &jittered) {
                assert_eq!(serde_json::to_vec(&jittered_result.map).unwrap(), serde_json::to_vec(&result.map).unwrap());
                assert_eq!(jittered_draw, rendered);
            }
            cases.push((options, serde_json::to_vec(&result.map).unwrap(), rendered));
        }
        let same = |network: &Network| {
            for (options, expected, drawing) in &cases {
                let map = lay_out(network, options).unwrap();
                assert!(serde_json::to_vec(&map).unwrap() == *expected, "{city} {:?} map", options.target_aspect_ratio);
                assert!(svg::render(&map, &theme) == *drawing, "{city} {:?} SVG", options.target_aspect_ratio);
            }
        };
        same(&shuffled);
        let ready = Barrier::new(8);
        thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    ready.wait();
                    same(&net);
                });
            }
        });
    }
    println!("Layout and SVG over {} cases: {total_paper:.3}/{total_base:.3} s; slowest {slowest:.3}x", CITIES.len() * 5);
    assert!(misses.is_empty(), "Paper targets missed:\n{}", misses.join("\n"));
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

#[test]
fn branch_and_walking_link_order_is_canonical() {
    for city in CITIES {
        let net = network(city).unwrap();
        let mut reverse = net.clone();
        for line in &mut reverse.lines {
            line.paths.reverse();
        }
        reverse.links.reverse();
        for pair in &mut reverse.links {
            pair.swap(0, 1);
        }
        for target_aspect_ratio in [None, Some(0.72), Some(1.78)] {
            let options = Options { target_aspect_ratio, ..Options::transit() };
            let map = lay_out(&net, &options).unwrap();
            let reversed = lay_out(&reverse, &options).unwrap();
            assert_eq!(
                serde_json::to_vec(&map).unwrap(),
                serde_json::to_vec(&reversed).unwrap(),
                "{city} {target_aspect_ratio:?}"
            );
            assert_eq!(svg::render(&map, &Default::default()), svg::render(&reversed, &Default::default()));
        }
    }
}

fn jitter(net: &Network, mut seed: u32) -> Network {
    let mut result = net.clone();
    for s in &mut result.stations {
        for value in [&mut s.lon, &mut s.lat] {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            *value += (2. * f64::from(seed) / f64::from(u32::MAX) - 1.) * 1e-7;
        }
    }
    result
}

#[test]
#[ignore = "requires the extended city fixtures in METRO_FIXTURES"]
fn rounding_boundary_quality() {
    let root = std::path::PathBuf::from(std::env::var_os("METRO_FIXTURES").expect("set METRO_FIXTURES"));
    let mut cases: Vec<(&str, u32, &[u32])> = vec![
        ("chongqing", 72, &[0x19bc3ab7, 0x2b3f19ea, 0x3f857dc2, 0x854cb6f9, 0xaff294c0, 0xf13a69cd]),
        ("newtaipei", 62, &[0x60758ed3]),
        ("newtaipei", 72, &[0x1c20ae71, 0x2b3f19ea, 0x613ae8d7, 0x854cb6f9, 0xdb71f634]),
        ("newyork", 72, &[0x12ef7658, 0xaff294c0]),
        ("newyork", 100, &[0x12ef7658, 0xabb7c2cd, 0xaff294c0]),
        ("newyork", 140, &[0x12ef7658, 0xabb7c2cd, 0xaff294c0]),
        ("newyork", 178, &[0x12ef7658, 0xabb7c2cd, 0xaff294c0]),
    ];
    let singapore = [0x12ef7658, 0x60758ed3, 0x657a1937, 0x6fd03485, 0x854cb6f9, 0xaff294c0, 0xf13a69cd];
    cases.extend([62, 72, 100, 140, 178].map(|target| ("singapore", target, singapore.as_slice())));
    let mut misses = Vec::new();
    let mut largest_change = [0_f64; 3];
    for (city, target, seeds) in cases {
        let data = match fs::read(root.join(format!("{city}.json"))) {
            Err(e) if e.kind() == ErrorKind::NotFound && city == "newyork" => continue,
            result => result.unwrap(),
        };
        let net: Network = serde_json::from_slice(&data).unwrap();
        let mut changed: Vec<_> = seeds.iter().map(|&seed| (format!("{seed:08x}"), jitter(&net, seed))).collect();
        if let Some((id, lat)) = match (city, target) {
            ("chongqing", 72) => Some(("s129", 29.58314121791091)),
            ("singapore", 72) => Some(("a198", 1.3800412820805448)),
            _ => None,
        } {
            let mut single = net.clone();
            single.stations.iter_mut().find(|s| s.id == id).unwrap().lat = lat;
            changed.push((id.into(), single));
        }
        let measure = |net: &Network| {
            let options = Options { target_aspect_ratio: Some(f64::from(target) / 100.), ..Options::transit() };
            let layout = lay_out_detailed(net, &options).unwrap();
            let q = layout.report;
            assert_eq!((q.hard_violations, q.labelled), (0, q.stations), "{city}");
            measures(&q, layout.map.aspect.unwrap().actual)
        };
        let before = measure(&net);
        for (seed, changed) in changed {
            let after = measure(&changed);
            let changes = relative_change(before, after);
            largest_change = [0, 1, 2].map(|i| largest_change[i].max(changes[i]));
            if changes.iter().any(|&r| r > 0.05) {
                misses.push(format!("{city} {target} {seed} {before:.5?} → {after:.5?} {changes:.3?}"));
            }
        }
    }
    println!("Maximum relative change (score, bends, aspect): {largest_change:.5?}");
    assert!(misses.is_empty(), "{}", misses.join("\n"));
}

#[test]
fn enlarged_ring_maps_keep_short_names_horizontal() {
    let unfolded = Options { fold_tails: false, ..Options::classic() };
    for (city, horizontal) in [("guangzhou", 351), ("chengdu", 344)] {
        let Some(net) = network(city) else { continue };
        let layout = lay_out_detailed(&net, &unfolded).unwrap();
        let names = &layout.map.labels;
        assert_eq!(layout.report.hard_violations, 0, "{city}");
        assert_eq!(names.len(), net.stations.len(), "{city}");
        assert!(layout.map.ink_scale.unwrap_or(1.) >= 1.2, "{city}");
        assert!(names.iter().filter(|l| l.angle == 0.).count() >= horizontal, "{city}");
        assert!(layout.report.ring_error < 1., "{city}");
        if city == "guangzhou" {
            for stop in ["猎德", "潭村", "员村", "科韵路", "车陂南", "东圃", "三溪", "鱼珠", "大沙地", "大沙东", "文冲", "双沙"]
            {
                let label = names.iter().find(|l| l.text.concat() == stop).unwrap();
                assert_eq!(label.angle, 0., "{stop}");
            }
        }
    }
}
