//! Run `cargo run --release --locked --example time_grid` at the workspace root.
//! Only route::lay_out is timed. Junctions have at least three incident edges.
//! Bends count changes of direction inside an edge, excluding turns at stations.
//! A positive change_pct means slower routing. It is absent without a matching
//! architecture, compiler, sampling schedule and network. No timing is a limit.

use auto_metro_map::{
    graph::{Edge, Graph, Node},
    model::Point,
    route::{self, Routed},
    shape, Options,
};
use serde::{Deserialize, Serialize};
use std::{env::consts::ARCH, error::Error, hint::black_box, process::Command, time::Instant};

const SIDE: usize = 10;
const ROUNDS: usize = 7;
type Result<T> = std::result::Result<T, Box<dyn Error>>;

#[derive(Serialize, Deserialize, PartialEq)]
struct Group {
    name: String,
    rows: usize,
    cols: usize,
    stations: usize,
    edges: usize,
    junctions: usize,
}

#[derive(Serialize, Deserialize)]
struct Sample {
    #[serde(flatten)]
    group: Group,
    bends: usize,
    times_us: [f64; ROUNDS],
    median_us: f64,
    #[serde(skip_deserializing, skip_serializing_if = "Option::is_none")]
    change_pct: Option<f64>,
}

#[derive(Serialize, Deserialize)]
struct Report {
    arch: String,
    rustc: String,
    warmup: usize,
    rounds: usize,
    samples: [Sample; 2],
}

impl Report {
    fn compare(&mut self, base: &Self) {
        if self.arch != base.arch || self.rustc != base.rustc || self.warmup != base.warmup || self.rounds != base.rounds {
            return;
        }
        for sample in &mut self.samples {
            if let Some(old) = base.samples.iter().find(|s| s.group == sample.group && s.median_us > 0.) {
                let change = sample.median_us / old.median_us - 1.;
                sample.change_pct = Some((change * 1000.).round() / 10.);
            }
        }
    }
}

// A single row gives the chain. Each row and column with track has its own line.
fn rectangle(rows: usize, cols: usize) -> Graph {
    let mut graph = Graph::default();
    for row in 0..rows {
        for col in 0..cols {
            let id = graph.nodes.len();
            let mut lines = vec![row];
            if rows > 1 {
                lines.push(rows + col);
            }
            graph.nodes.push(Node { at: [col as f64, row as f64], station: Some(id), lines });
            graph.node_of.push(Some(id));
            if col > 0 {
                graph.edges.push(Edge { ends: [id - 1, id], lines: vec![row] });
            }
            if row > 0 {
                graph.edges.push(Edge { ends: [id - cols, id], lines: vec![rows + col] });
            }
        }
    }
    graph
}

fn check(graph: &Graph, routed: &Routed) -> Result<usize> {
    const EPS: f64 = 1e-8;
    if routed.at.len() != graph.nodes.len() || routed.paths.len() != graph.edges.len() {
        return Err("wrong number of nodes or edge paths".into());
    }
    let mut bends = 0;
    for (i, (edge, path)) in graph.edges.iter().zip(&routed.paths).enumerate() {
        let [a, b] = edge.ends;
        if path.len() < 2 || path.first() != Some(&routed.at[a]) || path.last() != Some(&routed.at[b]) {
            return Err(format!("edge {i}: wrong endpoints for {a} to {b}").into());
        }
        let mut previous = None;
        for segment in path.windows(2) {
            let delta = [0, 1].map(|k| segment[1][k] - segment[0][k]);
            let [x, y] = delta.map(f64::abs);
            if !x.is_finite() || !y.is_finite() || x.max(y) <= EPS || (x.min(y) > EPS && (x - y).abs() > EPS) {
                return Err(format!("edge {i}: invalid octilinear segment {segment:?}").into());
            }
            let heading = delta.map(|d| if d.abs() <= EPS { 0. } else { d.signum() });
            if previous.is_some_and(|h| h != heading) {
                bends += 1;
            }
            previous = Some(heading);
        }
    }
    Ok(bends)
}

struct Case {
    group: Group,
    graph: Graph,
    targets: Vec<Point>,
    reference: Routed,
    bends: usize,
    timings: [f64; ROUNDS],
}

impl Case {
    fn prepare(name: &str, rows: usize, cols: usize, options: &Options) -> Result<Self> {
        let graph = rectangle(rows, cols);
        let targets = shape::plan(&graph, options);
        let mut degree = vec![0; graph.nodes.len()];
        for edge in &graph.edges {
            for v in edge.ends {
                degree[v] += 1;
            }
        }
        let group = Group {
            name: name.into(),
            rows,
            cols,
            stations: graph.nodes.len(),
            edges: graph.edges.len(),
            junctions: degree.iter().filter(|&&d| d >= 3).count(),
        };
        let reference = route::lay_out(&graph, &targets, options).map_err(|e| format!("{name} warmup: {e}"))?;
        let bends = check(&graph, &reference).map_err(|e| format!("{name} warmup: {e}"))?;
        Ok(Self { group, graph, targets, reference, bends, timings: [0.; ROUNDS] })
    }

    fn measure(&mut self, round: usize, options: &Options) -> Result<()> {
        let start = Instant::now();
        let result = black_box(route::lay_out(&self.graph, &self.targets, options));
        let elapsed = start.elapsed();

        let routed = result?;
        check(&self.graph, &routed)?;
        if routed.at != self.reference.at || routed.paths != self.reference.paths {
            return Err("routing differs from warmup".into());
        }
        self.timings[round] = elapsed.as_nanos() as f64 / 1000.;
        Ok(())
    }

    fn finish(self) -> Sample {
        let mut sorted = self.timings;
        sorted.sort_unstable_by(f64::total_cmp);
        Sample { group: self.group, bends: self.bends, times_us: self.timings, median_us: sorted[ROUNDS / 2], change_pct: None }
    }
}

fn main() -> Result<()> {
    let version = Command::new("rustc").arg("--version").output()?;
    if !version.status.success() {
        return Err("rustc --version failed".into());
    }
    let options = Options::default();
    let mut chain = Case::prepare("chain", 1, SIDE * SIDE, &options)?;
    let mut grid = Case::prepare("grid", SIDE, SIDE, &options)?;
    for round in 0..ROUNDS {
        let order = if round % 2 == 0 { [&mut chain, &mut grid] } else { [&mut grid, &mut chain] };
        for case in order {
            case.measure(round, &options).map_err(|e| format!("{} round {}: {e}", case.group.name, round + 1))?;
        }
    }
    let mut report = Report {
        arch: ARCH.into(),
        rustc: String::from_utf8(version.stdout)?.trim().into(),
        warmup: 1,
        rounds: ROUNDS,
        samples: [chain.finish(), grid.finish()],
    };
    report.compare(&serde_json::from_str(include_str!("time_grid/base.json"))?);
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}

#[test]
fn checks_endpoints_and_headings_and_counts_only_turns() {
    let graph = rectangle(1, 2);
    let mut routed = Routed { at: vec![[0., 0.], [3., 1.]], paths: vec![vec![[0., 0.], [1., 0.], [2., 0.], [3., 1.]]] };
    assert_eq!(check(&graph, &routed).unwrap(), 1);
    routed.paths[0][0] = [-1., 0.];
    assert!(check(&graph, &routed).is_err());
    routed.paths[0][0] = [0., 0.];
    routed.paths[0][1] = [0., 0.];
    assert!(check(&graph, &routed).is_err());
    routed.paths[0][1] = [1., 0.];
    routed.paths[0].remove(2);
    assert!(check(&graph, &routed).is_err());
}

#[test]
fn compares_matching_networks_independently_of_order() {
    let baseline = || serde_json::from_str::<Report>(include_str!("time_grid/base.json")).unwrap();
    let mut current = baseline();
    current.samples.swap(0, 1);
    current.samples[0].median_us *= 2.;
    current.samples[1].group.stations += 1;
    current.compare(&baseline());
    assert_eq!(current.samples[0].change_pct, Some(100.));
    assert_eq!(current.samples[1].change_pct, None);
}
