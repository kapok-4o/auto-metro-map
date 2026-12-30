//! Run `cargo run --release --locked --example time_plan` to compare planning
//! times. Each ratio is the current median divided by the matching baseline.
//! Append `-- --record` to print fresh baseline JSON without reading the old one.

use auto_metro_map::{
    graph::{Edge, Graph, Node},
    math,
    model::Point,
    shape, Options,
};
use serde::{Deserialize, Serialize};
use std::{
    env,
    error::Error,
    f64::consts::{FRAC_PI_2, TAU},
    fs,
    hint::black_box,
    path::Path,
    process::Command,
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const STATIONS: usize = 256;
const ROUNDS: usize = 7;

fn line(closed: bool, position: impl Fn(usize) -> Point) -> Graph {
    let nodes = (0..STATIONS).map(|i| Node { station: Some(i), at: position(i), lines: vec![0] }).collect();
    let hops = if closed { STATIONS } else { STATIONS - 1 };
    let edges = (0..hops).map(|i| Edge { ends: [i, (i + 1) % STATIONS], lines: vec![0] }).collect();
    Graph { nodes, edges, node_of: (0..STATIONS).map(Some).collect(), ..Graph::default() }
}

fn networks() -> [(&'static str, Graph); 2] {
    let ring = line(true, |i| {
        let angle = TAU * i as f64 / STATIONS as f64;
        [math::cos(angle), math::cos(angle - FRAC_PI_2)]
    });
    let chain = line(false, |i| {
        // Stretch the ends of the line while keeping the centre dense.
        let t = 2.0 * i as f64 / (STATIONS - 1) as f64 - 1.0;
        [t + 3.0 * (t * t * t), 0.0]
    });
    [("ring", ring), ("chain", chain)]
}

fn check(targets: &[Point], stations: usize) -> Result<()> {
    if targets.len() != stations {
        return Err(format!("expected {stations} targets, got {}", targets.len()).into());
    }
    if !targets.iter().flatten().all(|x| x.is_finite()) {
        return Err("non-finite target".into());
    }
    Ok(())
}

fn measure(graph: &Graph, spread: f64) -> Result<f64> {
    let options = Options { spread, ..Options::default() };
    let warmup = shape::plan(graph, &options);
    check(&warmup, graph.nodes.len()).map_err(|e| format!("warmup: {e}"))?;

    let mut times = [Duration::ZERO; ROUNDS];
    for (i, elapsed) in times.iter_mut().enumerate() {
        let start = Instant::now();
        let targets = black_box(shape::plan(graph, &options));
        *elapsed = start.elapsed();

        let round = i + 1;
        check(&targets, graph.nodes.len()).map_err(|e| format!("round {round}: {e}"))?;
        if targets.iter().zip(&warmup).any(|(a, b)| a.map(f64::to_bits) != b.map(f64::to_bits)) {
            return Err(format!("round {round} differs from warmup").into());
        }
    }
    times.sort_unstable();
    Ok(times[ROUNDS / 2].as_nanos() as f64 / 1_000.0)
}

#[derive(Serialize, Deserialize)]
struct Case {
    network: String,
    spread: f64,
    median_us: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    ratio: Option<f64>,
}

#[derive(Serialize, Deserialize)]
struct Report {
    rustc: String,
    arch: String,
    stations: usize,
    warmup: usize,
    rounds: usize,
    cases: Vec<Case>,
}

impl Report {
    fn compare(&mut self, base: &Self) -> Result<()> {
        if self.stations != base.stations || self.warmup != base.warmup || self.rounds != base.rounds {
            return Err("baseline station or round counts differ".into());
        }
        for case in &mut self.cases {
            let previous = base.cases.iter().find(|c| c.network == case.network && c.spread == case.spread);
            let Some(previous) = previous.filter(|c| c.median_us > 0.0) else {
                return Err(format!("missing or invalid baseline for {} spread={}", case.network, case.spread).into());
            };
            case.ratio = Some(case.median_us / previous.median_us);
        }
        Ok(())
    }
}

fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let record = match args.as_slice() {
        [] => false,
        [flag] if flag == "--record" => true,
        _ => return Err("usage: time_plan [--record]".into()),
    };
    let version = Command::new("rustc").arg("--version").output()?;
    if !version.status.success() {
        return Err("rustc --version failed".into());
    }
    let mut report = Report {
        rustc: String::from_utf8(version.stdout)?.trim().to_owned(),
        arch: env::consts::ARCH.to_owned(),
        stations: STATIONS,
        warmup: 1,
        rounds: ROUNDS,
        cases: Vec::new(),
    };
    for (network, graph) in networks() {
        for spread in [0.0, 0.5, 1.0] {
            let median_us = measure(&graph, spread).map_err(|e| format!("{network} spread={spread}: {e}"))?;
            report.cases.push(Case { network: network.to_owned(), spread, median_us, ratio: None });
        }
    }
    if !record {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/time_plan/base.json");
        report.compare(&serde_json::from_slice(&fs::read(path)?)?)?;
    }
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}
