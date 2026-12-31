//! cargo run --locked --release --example walks -- examples tmp/walks
//! Write a report and SVG per input. Report elapsed layout time separately
//! from painting and measuring.
use auto_metro_map::{graph, lay_out_detailed, svg, Network, Options};
use serde_json::{json, Value};
use std::{env, fs, path::Path, thread, time::Instant};

fn measure(file: &Path, out: &Path) -> Vec<Value> {
    let city = file.file_stem().unwrap().to_str().unwrap();
    let net: Network = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
    let start = Instant::now();
    let layout = lay_out_detailed(&net, &Options::default()).unwrap();
    let seconds = start.elapsed().as_secs_f64();
    let map = layout.map;
    let theme = svg::Theme::default();
    let graph = graph::build(&net).unwrap();
    let locate = |id: &str| {
        let i = net.stations.iter().position(|s| s.id == id).unwrap();
        graph.nodes[graph.node_of[i].unwrap()].at
    };
    let mut rows = Vec::new();
    for walk in svg::walk_metrics(&map, &theme) {
        let ids = walk.ends.map(|i| &map.stations[i].id);
        let [[x, y], [u, v]] = ids.map(|id| locate(id));
        let mut row = serde_json::to_value(walk).unwrap();
        row["city"] = json!(city);
        row["ids"] = json!(ids);
        row["metres"] = json!(((x - u) * (x - u) + (y - v) * (y - v)).sqrt());
        rows.push(row);
    }
    let mut report = serde_json::to_value(layout.report).unwrap();
    report["seconds"] = json!(seconds);
    report["walks"] = json!(rows);
    fs::write(out.join(format!("{city}.svg")), svg::render(&map, &theme)).unwrap();
    fs::write(out.join(format!("{city}.json")), serde_json::to_vec_pretty(&report).unwrap()).unwrap();
    rows
}

fn main() {
    let [input, out]: [String; 2] = env::args().skip(1).collect::<Vec<_>>().try_into().expect("walks INPUT_DIR OUTPUT_DIR");
    let out = Path::new(&out);
    assert!(
        !out.exists() || out.canonicalize().unwrap() != Path::new(&input).canonicalize().unwrap(),
        "choose an output directory separate from the input networks"
    );
    let mut files: Vec<_> =
        fs::read_dir(input).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|s| s == "json")).collect();
    files.sort_by_key(|p| std::cmp::Reverse(p.metadata().unwrap().len()));
    fs::create_dir_all(out).unwrap();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut rows = thread::scope(|scope| {
        let work = || {
            let mut rows = Vec::new();
            while let Some(file) = files.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                rows.extend(measure(file, out));
            }
            rows
        };
        let jobs: Vec<_> = (0..4).map(|_| scope.spawn(work)).collect();
        jobs.into_iter().flat_map(|job| job.join().unwrap()).collect::<Vec<_>>()
    });
    rows.sort_by(|a, b| {
        b["length"]
            .as_f64()
            .unwrap()
            .total_cmp(&a["length"].as_f64().unwrap())
            .then_with(|| a["city"].as_str().cmp(&b["city"].as_str()))
    });
    println!("{} cities, {} walks", files.len(), rows.len());
    if rows.is_empty() {
        return;
    }
    let n = rows.len();
    let at = |i: usize| rows[n - 1 - i]["length"].as_f64().unwrap();
    let total = |key: &str| rows.iter().map(|r| r[key].as_u64().unwrap()).sum::<u64>();
    println!(
        "median {:.3}, p90 {:.3}, max {:.3}, crossings {}, names {}, detached {}",
        (at(n / 2) + at((n - 1) / 2)) / 2.,
        at((9 * n).div_ceil(10) - 1),
        at(n - 1),
        total("crossings"),
        total("names"),
        rows.iter().flat_map(|r| r["attached"].as_array().unwrap()).filter(|b| **b == false).count()
    );
    println!("Twenty longest (widths, crossings, names, endpoints, angles in degrees)");
    for r in rows.iter().take(20) {
        println!(
            "{} {} {} {:.2} {} {} {} {}",
            r["city"],
            r["ids"][0],
            r["ids"][1],
            r["length"].as_f64().unwrap(),
            r["crossings"],
            r["names"],
            r["attached"],
            r["angles"]
        );
    }
}
