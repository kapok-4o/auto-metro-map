//! Run `cargo run --release --locked --example time_fit` from the workspace root.
//! Append `-- --compare` to show the matching base.json measurements alongside
//! each result. Compare on the same machine. No timing threshold is enforced.

use auto_metro_map::{
    graph::{self, Graph},
    model::{Line, Point, Station},
    route::Routed,
    space, Network, Options,
};
use serde_json::{json, Value};
use std::{
    env::consts::ARCH,
    error::Error,
    fs,
    hint::black_box,
    path::Path,
    process::Command,
    time::{Duration, Instant},
};

const ROUNDS: usize = 7;
const LINES: [&str; 2] = ["A", "B"];
const STOPS: usize = 49;
const LINE_GAP: f64 = 0.75;
const HOPS: [f64; 3] = [0.75, 1., 1.25];

// Two close parallel lines make fit reserve the full width of horizontal
// names. The repeating gaps let some hops lend space to their neighbours.
fn fixture() -> (Network, Graph, Routed) {
    let mut net = Network::default();
    let mut points = Vec::new();
    for (row, line) in LINES.iter().enumerate() {
        let mut path = Vec::new();
        let mut x = 0.;
        for col in 0..STOPS {
            let id = format!("{line}{col:02}");
            path.push(id.clone());
            net.stations.push(Station { name: id.clone(), id, lon: x * 0.01, lat: -(row as f64) * 0.01, ..Default::default() });
            points.push([x, row as f64 * LINE_GAP]);
            x += HOPS[col % HOPS.len()];
        }
        net.lines.push(Line { id: line.to_string(), paths: vec![path], ..Default::default() });
    }
    let graph = graph::build(&net).unwrap();
    let at: Vec<_> = graph.nodes.iter().map(|n| points[n.station.unwrap()]).collect();
    let paths = graph.edges.iter().map(|e| e.ends.map(|i| at[i]).to_vec()).collect();
    (net, graph, Routed { at, paths })
}

// Every hop in the fixture is a single horizontal segment. Keep the sign
// until we have ruled out reversals, including a collapse to zero length.
fn lengthened(before: &Routed, after: &Routed) -> usize {
    const EPS: f64 = 1e-8;
    let run = |path: &[Point]| {
        let &[a, b] = path else { panic!("unexpected bend or missing endpoint") };
        assert!((b[1] - a[1]).abs() < EPS, "track left the horizontal");
        b[0] - a[0]
    };
    assert_eq!(before.at.len(), after.at.len());
    assert_eq!(before.paths.len(), after.paths.len());
    let mut count = 0;
    for (old, new) in before.paths.iter().zip(&after.paths) {
        let (a, b) = (run(old), run(new));
        assert!(b.is_finite() && a * b > 0., "track reversed or collapsed");
        count += usize::from(b.abs() > a.abs() + EPS);
    }
    count
}

fn measure(net: &Network, graph: &Graph, tracks: &Routed, text_size: f64) -> (f64, usize) {
    let options = Options { text_size, ..Options::default() };
    let fit = || space::fit(net, graph, tracks, &options);
    let warmup = fit();
    let grown = lengthened(tracks, &warmup);
    let mut samples = [Duration::ZERO; ROUNDS];
    for elapsed in &mut samples {
        let start = Instant::now();
        let result = black_box(fit());
        *elapsed = start.elapsed();

        // Exact equality also carries the bearing and length checks over to every round.
        assert_eq!(result.at, warmup.at, "station positions changed between fits");
        assert_eq!(result.paths, warmup.paths, "track geometry changed between fits");
    }
    samples.sort_unstable();
    (samples[ROUNDS / 2].as_nanos() as f64 / 1_000., grown)
}

fn compare(report: &mut Value) -> Result<(), Box<dyn Error>> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/time_fit/base.json");
    let base: Value = serde_json::from_slice(&fs::read(path)?)?;
    for key in ["arch", "rustc", "fixture", "warmup", "rounds"] {
        if base[key] != report[key] {
            return Err(format!("baseline differs in {key}").into());
        }
    }
    let groups = base["cases"].as_array().ok_or("missing baseline cases")?;
    for case in report["cases"].as_array_mut().unwrap() {
        let previous = groups
            .iter()
            .find(|old| ["names", "name_chars", "text_size"].iter().all(|&key| old[key] == case[key]))
            .ok_or("no matching baseline case")?;
        case["baseline_median_us"] = previous["median_us"].clone();
        case["baseline_lengthened"] = previous["lengthened"].clone();
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let show_baseline = match std::env::args().skip(1).collect::<Vec<_>>().as_slice() {
        [] => false,
        [flag] if flag == "--compare" => true,
        _ => return Err("usage: time_fit [--compare]".into()),
    };
    let (mut net, graph, tracks) = fixture();
    let mut cases = Vec::new();
    let mut any_growth = false;
    for (names, suffix) in [("short", ""), ("long", " Exhibition Centre")] {
        for station in &mut net.stations {
            station.name = format!("{}{suffix}", station.id);
        }
        for text_size in [0.24, 0.30] {
            let (median_us, lengthened) = measure(&net, &graph, &tracks, text_size);
            any_growth |= lengthened > 0;
            cases.push(json!({
                "names": names,
                "name_chars": net.stations[0].name.chars().count(),
                "text_size": text_size,
                "median_us": median_us,
                "lengthened": lengthened,
            }));
        }
    }
    assert!(any_growth, "no track grew in any case");

    let rustc = Command::new("rustc").arg("--version").output()?;
    if !rustc.status.success() {
        return Err("rustc --version failed".into());
    }
    let mut report = json!({
        "arch": ARCH,
        "rustc": std::str::from_utf8(&rustc.stdout)?.trim(),
        "fixture": {
            "lines": LINES.len(), "stations_per_line": STOPS,
            "line_gap": LINE_GAP, "hop_cycle": HOPS, "segments": tracks.paths.len(),
        },
        "warmup": 1,
        "rounds": ROUNDS,
        "cases": cases,
    });
    if show_baseline {
        compare(&mut report)?;
    }
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}

#[test]
fn counts_only_growth_even_when_every_station_moves() {
    let line = |xs: [f64; 4]| {
        let at = xs.map(|x| [x, 0.]).to_vec();
        let paths = at.windows(2).map(|pair| pair.to_vec()).collect();
        Routed { at, paths }
    };
    let before = line([0., 1., 2., 3.]);
    let after = line([4., 6., 6.5, 7.5 + 1e-12]);
    assert_eq!(lengthened(&before, &after), 1);
}
