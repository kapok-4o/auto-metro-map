//! cargo run --locked --release --example wayfinding -- examples
use auto_metro_map::{lay_out, svg::wayfinding, Options};
use std::{env, error::Error, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = env::args().skip(1).peekable();
    let maps = args.next_if(|s| s == "--maps").is_some();
    let mut files = Vec::new();
    for arg in args {
        let path = PathBuf::from(arg);
        if path.is_dir() {
            for item in fs::read_dir(path)? {
                let p = item?.path();
                if p.extension().is_some_and(|ext| ext == "json") {
                    files.push(p)
                }
            }
        } else {
            files.push(path)
        }
    }
    if files.is_empty() {
        return Err("expected [--maps] network.json or directory".into());
    }
    files.sort();
    for file in files {
        let data = fs::read(&file)?;
        let map =
            if maps { serde_json::from_slice(&data)? } else { lay_out(&serde_json::from_slice(&data)?, &Options::default())? };
        let report = wayfinding::measure(&map);
        let summary = |mut distances: Vec<f64>| {
            distances.sort_by(f64::total_cmp);
            let n = distances.len();
            let median = if n == 0 { 0. } else { (distances[(n - 1) / 2] + distances[n / 2]) / 2. };
            serde_json::json!({"median":median,"max":distances.last()})
        };
        let before = summary(report.lines.iter().map(|l| l.before.unwrap_or(f64::INFINITY)).collect());
        let after = summary(report.lines.iter().map(|l| l.after.unwrap_or(f64::INFINITY)).collect());
        let city = file.file_stem().ok_or("missing city")?.to_string_lossy();
        println!("{}", serde_json::json!({"city":city,"before":before,"after":after,"report":report}));
    }
    Ok(())
}
