//! Run `cargo run --release --locked --example time_lanes` from the workspace root.
//! Each median covers a whole batch of calls to `order::bundle`, excluding the
//! warmup, construction of the tracks, validation and disposal of the results.
//! Stdout is the baseline JSON format. Ratios on stderr compare like-sized
//! batches on the same architecture and compiler, without a timing threshold.

use auto_metro_map::{
    graph::{Edge, Graph, Node},
    order,
    route::Routed,
};
use serde::{Deserialize, Serialize};
use std::{
    env::consts::ARCH,
    error::Error,
    hint::black_box,
    process::Command,
    time::{Duration, Instant},
};

const BATCHES: usize = 7;
const ITERATIONS: usize = 100;

#[derive(Serialize, Deserialize)]
struct Report {
    arch: String,
    rustc: String,
    batches: usize,
    iterations_per_batch: usize,
    cases: Vec<Measurement>,
}

#[derive(Serialize, Deserialize)]
struct Measurement {
    lines: usize,
    crossings: usize,
    median_us: f64,
}

fn tracks(lines: usize) -> (Graph, Routed) {
    let mut graph = Graph::default();
    for at in [[0., 0.], [10., 0.]] {
        graph.nodes.push(Node { station: Some(graph.nodes.len()), at, lines: (0..lines).collect() });
    }
    graph.edges.push(Edge { ends: [0, 1], lines: (0..lines).collect() });

    // Stagger the left terminals so the initial geometric sort runs against
    // the fan order. On the right the last line moves past every other line.
    let offset = |slot: usize| slot as f64 - (lines - 1) as f64 / 2.;
    for line in 0..lines {
        let left = offset(line);
        let right = offset((line + 1) % lines);
        for (fork, at) in [[-10. - left, left], [20., right]].into_iter().enumerate() {
            let end = graph.nodes.len();
            graph.nodes.push(Node { station: Some(end), at, lines: vec![line] });
            graph.edges.push(Edge { ends: [fork, end], lines: vec![line] });
        }
    }
    graph.node_of = (0..graph.nodes.len()).map(Some).collect();
    let at: Vec<_> = graph.nodes.iter().map(|node| node.at).collect();
    let paths = graph.edges.iter().map(|edge| edge.ends.map(|node| at[node]).to_vec()).collect();
    (graph, Routed { at, paths })
}

fn measure(lines: usize) -> Measurement {
    let (graph, routed) = tracks(lines);
    let expected = order::bundle(&graph, &routed);
    assert_eq!(expected.len(), graph.edges.len());
    for (lanes, edge) in expected.iter().zip(&graph.edges) {
        let mut ids = lanes.clone();
        ids.sort_unstable();
        assert_eq!(ids, edge.lines, "{lines} lines: wrong line set on {:?}", edge.ends);
    }
    let crossings = order::count_crossings(&graph, &routed, &expected);
    assert_eq!(crossings, lines - 1, "{lines} lines: unexpected crossings at the forks");

    let mut samples = [Duration::ZERO; BATCHES];
    for sample in &mut samples {
        let start = Instant::now();
        let orders: [_; ITERATIONS] = std::array::from_fn(|_| black_box(order::bundle(black_box(&graph), black_box(&routed))));
        *sample = start.elapsed();

        // Equality with the checked warmup also verifies every edge's line set.
        for lanes in orders {
            assert_eq!(lanes, expected, "{lines} lines: order changed");
            assert_eq!(order::count_crossings(&graph, &routed, &lanes), crossings, "{lines} lines: crossing count changed");
        }
    }
    samples.sort_unstable();
    let median_us = samples[BATCHES / 2].as_nanos() as f64 / 1_000.;
    Measurement { lines, crossings, median_us }
}

fn compare(report: &Report, base: &Report) {
    if report.arch != base.arch
        || report.rustc != base.rustc
        || report.batches != base.batches
        || report.iterations_per_batch != base.iterations_per_batch
    {
        eprintln!("Skipping timing comparison: architecture, compiler or batch settings differ from the baseline");
        return;
    }
    for current in &report.cases {
        if let Some(previous) = base.cases.iter().find(|case| case.lines == current.lines) {
            assert_eq!(current.crossings, previous.crossings, "{} lines: crossings differ from baseline", current.lines);
            eprintln!("{} lines: {:.3}x baseline batch time", current.lines, current.median_us / previous.median_us);
        }
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let version = Command::new("rustc").arg("--version").output()?;
    if !version.status.success() {
        return Err("rustc --version failed".into());
    }
    let report = Report {
        arch: ARCH.into(),
        rustc: String::from_utf8(version.stdout)?.trim().to_owned(),
        batches: BATCHES,
        iterations_per_batch: ITERATIONS,
        cases: [7, 8, 9, 12].into_iter().map(measure).collect(),
    };
    let base = serde_json::from_str(include_str!("time_lanes/base.json"))?;
    compare(&report, &base);
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}
