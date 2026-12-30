//! Run `cargo run --release --locked --example time_names` from the workspace root.
//! Each row is a straight line. Only the distance between stations along a
//! line varies, keeping the space between lines and the text size fixed.
//! Compare `median_us` only for cases with unchanged coverage. The report
//! lists changes under `coverage_changes` without imposing a time limit.

use auto_metro_map::{
    graph::{Edge, Graph, Node},
    label,
    model::{Label, Line, Station},
    order,
    route::Routed,
    Network, Options,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::BTreeMap, error::Error, hint::black_box, process::Command, time::Instant};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const ROWS: usize = 6;
const COLUMNS: usize = 10;
const ROW_SPACING: f64 = 2.5;
const ROUNDS: usize = 7;
const NAMES: [(&str, &str, &str); 4] = [
    ("zh", "short", "东门"),
    ("zh", "long", "滨江国际会展中心"),
    ("en", "short", "Park"),
    ("en", "long", "Riverside Convention Center"),
];

fn grid(spacing: f64) -> (Network, Graph, Routed) {
    let mut net = Network::default();
    let mut graph = Graph::default();
    let mut routed = Routed::default();
    for row in 0..ROWS {
        let mut stops = Vec::new();
        for column in 0..COLUMNS {
            let n = net.stations.len();
            let at = [column as f64 * spacing, row as f64 * ROW_SPACING];
            let id = n.to_string();
            stops.push(id.clone());
            net.stations.push(Station { id, ..Station::default() });
            graph.node_of.push(Some(n));
            graph.nodes.push(Node { station: Some(n), at, lines: vec![row] });
            routed.at.push(at);
            if column > 0 {
                graph.edges.push(Edge { ends: [n - 1, n], lines: vec![row] });
                routed.paths.push(vec![routed.at[n - 1], at]);
            }
        }
        net.lines.push(Line { id: row.to_string(), paths: vec![stops], ..Line::default() });
    }
    (net, graph, routed)
}

#[derive(Serialize, Deserialize, PartialEq)]
struct Coverage {
    stations: usize,
    placed: usize,
    missing: usize,
    tilted: usize,
    multiline: usize,
}

fn coverage(stations: &[Station], labels: &[Label]) -> Result<Coverage> {
    let mut remaining: BTreeMap<_, _> = stations.iter().map(|s| (s.id.as_str(), s.name.as_str())).collect();
    if remaining.len() != stations.len() {
        return Err("duplicate station id in grid".into());
    }
    for label in labels {
        let name =
            remaining.remove(label.station.as_str()).ok_or_else(|| format!("duplicate or unknown station {}", label.station))?;
        // Wrapping can remove a space between English words or split a Chinese name directly.
        if label.text.concat() != name && label.text.join(" ") != name {
            return Err(format!("incomplete or wrong name at station {}", label.station).into());
        }
    }
    Ok(Coverage {
        stations: stations.len(),
        placed: labels.len(),
        missing: remaining.len(),
        tilted: labels.iter().filter(|l| l.angle != 0.).count(),
        multiline: labels.iter().filter(|l| l.text.len() > 1).count(),
    })
}

fn measure(net: &Network, graph: &Graph, routed: &Routed, order: &[Vec<usize>], options: &Options) -> Result<(Coverage, f64)> {
    let place = || label::place(net, graph, routed, order, options);
    let warmup = place();
    let counts = coverage(&net.stations, &warmup)?;
    let expected = serde_json::to_vec(&warmup)?;
    let mut samples = [0; ROUNDS];
    for (round, sample) in samples.iter_mut().enumerate() {
        let start = Instant::now();
        let labels = black_box(place());
        *sample = start.elapsed().as_nanos();

        // Equality also carries the warmup's station ID and text checks over to this round.
        if serde_json::to_vec(&labels)? != expected {
            return Err(format!("round {} differs from warmup", round + 1).into());
        }
    }
    samples.sort_unstable();
    Ok((counts, samples[ROUNDS / 2] as f64 / 1000.))
}

#[derive(Serialize, Deserialize, PartialEq)]
struct Case {
    spacing: f64,
    language: String,
    length: String,
    name: String,
}

#[derive(Serialize, Deserialize)]
struct Measurement {
    #[serde(flatten)]
    case: Case,
    coverage: Coverage,
    median_us: f64,
}

#[derive(Deserialize)]
struct Baseline {
    parameters: Value,
    cases: Vec<Measurement>,
}

fn coverage_changes(parameters: &Value, cases: &[Measurement]) -> Result<Vec<Value>> {
    let base: Baseline = serde_json::from_str(include_str!("time_names/base.json"))?;
    if base.parameters != *parameters || base.cases.len() != cases.len() {
        return Err("grid or sampling parameters differ from the baseline".into());
    }
    let mut changes = Vec::new();
    for current in cases {
        let old = base
            .cases
            .iter()
            .find(|b| b.case == current.case)
            .ok_or_else(|| format!("no baseline for spacing {}, name {}", current.case.spacing, current.case.name))?;
        if old.coverage != current.coverage {
            changes.push(json!({ "case": current.case, "baseline": old.coverage, "current": current.coverage }));
        }
    }
    Ok(changes)
}

fn main() -> Result<()> {
    let version = Command::new("rustc").arg("--version").output()?;
    if !version.status.success() {
        return Err("rustc --version failed".into());
    }
    let options = Options::default();
    let parameters = json!({
        "rows": ROWS, "columns": COLUMNS, "row_spacing": ROW_SPACING,
        "text_size": options.text_size, "warmup": 1, "rounds": ROUNDS,
    });
    let mut cases = Vec::new();
    for spacing in [0.75, 2.] {
        let (mut net, graph, routed) = grid(spacing);
        let order = order::bundle(&graph, &routed);
        for (language, length, name) in NAMES {
            for station in &mut net.stations {
                station.name = name.into();
            }
            let case = Case { spacing, language: language.into(), length: length.into(), name: name.into() };
            let (coverage, median_us) = measure(&net, &graph, &routed, &order, &options)
                .map_err(|e| format!("spacing {spacing}, {language} {length}: {e}"))?;
            cases.push(Measurement { case, coverage, median_us });
        }
    }
    let changes = coverage_changes(&parameters, &cases)?;
    let report = json!({
        "arch": std::env::consts::ARCH, "rustc": String::from_utf8(version.stdout)?.trim(),
        "parameters": parameters, "cases": cases, "coverage_changes": changes,
    });
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_labels_cannot_hide_a_missing_station() {
        let stations = [
            Station { id: "a".into(), name: "Park".into(), ..Station::default() },
            Station { id: "b".into(), name: "Park".into(), ..Station::default() },
        ];
        let label = Label { station: "a".into(), text: vec!["Park".into()], ..Label::default() };
        assert!(coverage(&stations, &[label.clone(), label]).is_err(), "station a counted twice, station b missing");
    }

    #[test]
    fn only_coverage_changes_are_reported() {
        let mut run: Baseline = serde_json::from_str(include_str!("time_names/base.json")).unwrap();
        run.cases.reverse();
        run.cases[0].median_us *= 0.5;
        assert!(coverage_changes(&run.parameters, &run.cases).unwrap().is_empty());

        run.cases[0].coverage.placed -= 1;
        run.cases[0].coverage.missing += 1;
        let changes = coverage_changes(&run.parameters, &run.cases).unwrap();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0]["case"], json!(run.cases[0].case));
        assert_eq!(changes[0]["current"]["missing"], run.cases[0].coverage.missing);
    }
}
