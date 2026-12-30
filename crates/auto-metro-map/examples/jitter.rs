//! Stress layout with small, reproducible coordinate changes.
//! cargo run --release --example jitter -- examples/*.json
//! Use --original to check each input once without moving stations.
//! Replay specific seeds in order with --seed 0xf13a69cd --seed 42 --seed 0.
//! --jsonl writes city, numeric seed, ok, ms, report, error and hard_errors
//! per check. Only layout time is included in ms, so an unreadable input
//! has ms=0. Rejected maps provide hard error counts but no completed report.

use auto_metro_map::{graph, lay_out_detailed, quality, LayoutError, Network, Options};
use std::{
    collections::BTreeMap,
    env,
    error::Error,
    ffi::OsString,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    thread,
    time::Instant,
};

const SEEDS: [u32; 16] = [
    0xf13a69cd, 0x19bc3ab7, 0x6fd03485, 0xabb7c2cd, 0x657a1937, 0x3f857dc2, 0x1c20ae71, 0x854cb6f9, 0x60758ed3, 0xdb71f634,
    0xd07af732, 0x12ef7658, 0x613ae8d7, 0xaff294c0, 0x04458a11, 0x2b3f19ea,
];

struct Args {
    paths: Vec<PathBuf>,
    seeds: Vec<u32>,
    jsonl: bool,
}

fn parse_seed(value: &str) -> Result<u32, &'static str> {
    let (digits, radix) = match value.strip_prefix("0x").or_else(|| value.strip_prefix("0X")) {
        Some(hex) => (hex, 16),
        None => (value, 10),
    };
    let invalid = "expected an unsigned 32-bit decimal or 0x hexadecimal seed";
    if digits.starts_with('+') {
        return Err(invalid);
    }
    u32::from_str_radix(digits, radix).map_err(|_| invalid)
}

fn parse_args(mut args: impl Iterator<Item = OsString>) -> Result<Args, &'static str> {
    let usage = "usage: jitter [--original | --seed N ...] [--jsonl] network.json ...";
    let mut paths = Vec::new();
    let mut seeds = Vec::new();
    let mut original = false;
    let mut jsonl = false;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--original") if !original => original = true,
            Some("--jsonl") if !jsonl => jsonl = true,
            Some("--seed") => {
                let value = args.next().ok_or(usage)?;
                seeds.push(parse_seed(value.to_str().ok_or(usage)?)?);
            }
            Some(flag) if flag.starts_with("--seed=") => seeds.push(parse_seed(&flag["--seed=".len()..])?),
            Some("--") => {
                paths.extend(args.map(PathBuf::from));
                break;
            }
            _ if arg.as_encoded_bytes().starts_with(b"-") => return Err(usage),
            _ => paths.push(PathBuf::from(arg)),
        }
    }
    if paths.is_empty() || paths.iter().any(|p| p.as_os_str().is_empty()) {
        return Err(usage);
    }
    if original && !seeds.is_empty() {
        return Err("--original and --seed are mutually exclusive");
    }
    if seeds.is_empty() {
        seeds.extend_from_slice(if original { &[0] } else { &SEEDS });
    }
    Ok(Args { paths, seeds, jsonl })
}

fn jitter(network: &mut Network, mut seed: u32) {
    if seed == 0 {
        return;
    }
    // xorshift32 consumes one value per coordinate in input order.
    let mut shift = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (2. * f64::from(seed) / f64::from(u32::MAX) - 1.) * 1e-7
    };
    for station in &mut network.stations {
        station.lon += shift();
        station.lat += shift();
    }
}

// Failed layouts precede every measured value in worst-first order.
// An even median needs both middle observations to be measurable.
fn summary(mut samples: Vec<f64>, failed: usize, lower_is_worse: bool) -> String {
    samples.sort_by(f64::total_cmp);
    if !lower_is_worse {
        samples.reverse();
    }
    let n = samples.len() + failed;
    let ranked = |index: usize| samples.get(index.checked_sub(failed)?).copied();
    let median = ranked(n.saturating_sub(1) / 2).zip(ranked(n / 2)).map(|(a, b)| (a + b) / 2.);
    let show = |value: Option<f64>| value.map_or_else(|| "failed".to_owned(), |v| format!("{v:.1}"));
    format!("{}/{}", show(ranked(0)), show(median))
}

struct Check {
    seed: u32,
    ms: f64,
    result: Result<quality::Report, String>,
    // A rejected drawing can supply counts even though it has no usable readings.
    hard_errors: BTreeMap<&'static str, usize>,
}

impl Check {
    fn failed(&self) -> bool {
        !self.result.as_ref().is_ok_and(|r| r.hard_violations == 0)
    }

    fn json(&self, city: &str) -> serde_json::Value {
        serde_json::json!({
            "city": city, "seed": self.seed, "ok": !self.failed(), "ms": self.ms,
            "report": self.result.as_ref().ok(), "error": self.result.as_ref().err(),
            "hard_errors": self.hard_errors,
        })
    }
}

fn summary_line(checks: &[Check]) -> String {
    let mut samples = Vec::new();
    let mut failures = Vec::new();
    let mut details = String::new();
    for check in checks {
        let seed = check.seed;
        match &check.result {
            Ok(report) => {
                samples.push((report, check.ms));
                if report.hard_violations > 0 {
                    details.push_str(&format!(" {seed:#x}:"));
                    for (key, count) in report.hard_errors() {
                        details.push_str(&format!(" {key}={count}"));
                    }
                }
            }
            Err(error) => failures.push(format!("{seed:#x}: {error}")),
        }
    }
    let failed = failures.len();
    let metric = |get: fn(&quality::Report) -> usize, lower_is_worse| {
        summary(samples.iter().map(|(r, _)| get(r) as f64).collect(), failed, lower_is_worse)
    };
    let mut line = format!(
        "n={} stations={} names={} hard={} bends={} short_bends={} ms={} flips={}",
        checks.len(),
        samples.first().map_or_else(|| "—".to_owned(), |(r, _)| r.stations.to_string()),
        metric(|r| r.labelled, true),
        metric(|r| r.hard_violations, false),
        metric(|r| r.bends, false),
        metric(|r| r.short_bends, false),
        summary(samples.iter().map(|(_, ms)| *ms).collect(), failed, false),
        metric(|r| r.label_flips, false),
    );
    if failed != 0 {
        line.push_str(&format!(" failed seeds: {}", failures.join(", ")));
    }
    line + &details
}

fn measure(original: &Network, seed: u32) -> Check {
    let mut network = original.clone();
    jitter(&mut network, seed);
    let start = Instant::now();
    let result = lay_out_detailed(&network, &Options::default());
    let ms = start.elapsed().as_secs_f64() * 1000.;
    let result = result.and_then(|layout| Ok(quality::measure_network(&network, &graph::build(&network)?, &layout.map)));
    let hard_errors = match &result {
        Ok(report) => report.hard_errors().collect(),
        Err(LayoutError::Invalid(report)) => report.hard_errors().collect(),
        Err(LayoutError::Input(_)) => BTreeMap::new(),
    };
    let result = result.map_err(|error| match error {
        LayoutError::Invalid(_) => auto_metro_map::Error::NoLayout.to_string(),
        LayoutError::Input(e) => e.to_string(),
    });
    Check { seed, ms, result, hard_errors }
}

fn measure_city(path: &Path, seeds: &[u32]) -> Result<Vec<Check>, String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    let original = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    Ok(seeds.iter().map(|&seed| measure(&original, seed)).collect())
}

fn run(args: &Args, mut out: impl Write) -> io::Result<usize> {
    if !args.jsonl {
        writeln!(out, "Worst/median per metric, time for layout alone")?;
    }
    // Bound parallel work even when passed an entire directory. Emit results
    // in argument order so reports from different revisions can be compared.
    let workers = thread::available_parallelism().map_or(1, usize::from).min(8);
    let mut failed = 0;
    for batch in args.paths.chunks(workers) {
        thread::scope(|scope| -> io::Result<()> {
            let jobs: Vec<_> = batch.iter().map(|path| scope.spawn(move || measure_city(path, &args.seeds))).collect();
            for (path, job) in batch.iter().zip(jobs) {
                let city = path.file_stem().unwrap_or_default().to_string_lossy();
                let checks = match job.join().unwrap_or_else(|_| Err("failed to run a city".into())) {
                    Ok(checks) => checks,
                    Err(error) if !args.jsonl => {
                        writeln!(out, "{city} failed: {error}")?;
                        failed += args.seeds.len();
                        continue;
                    }
                    Err(error) => args
                        .seeds
                        .iter()
                        .map(|&seed| Check { seed, ms: 0., result: Err(error.clone()), hard_errors: BTreeMap::new() })
                        .collect(),
                };
                failed += checks.iter().filter(|c| c.failed()).count();
                if args.jsonl {
                    for check in checks {
                        writeln!(out, "{}", check.json(&city))?;
                    }
                } else {
                    writeln!(out, "{city} {}", summary_line(&checks))?;
                }
            }
            Ok(())
        })?;
    }
    if !args.jsonl {
        writeln!(out, "{failed} of {} checks failed", args.paths.len() * args.seeds.len())?;
    }
    Ok(failed)
}

fn main() -> Result<(), Box<dyn Error>> {
    let args = parse_args(env::args_os().skip(1))?;
    if run(&args, io::stdout().lock())? > 0 {
        return Err("some checks failed".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const TINY: &str = "../../examples/tiny.json";

    fn args(values: &[&str]) -> Result<Args, &'static str> {
        parse_args(values.iter().map(OsString::from))
    }

    #[test]
    fn explicit_seeds_replace_the_defaults_in_request_order() {
        assert_eq!(args(&[TINY]).unwrap().seeds, SEEDS);
        assert_eq!(args(&["--original", TINY]).unwrap().seeds, [0]);
        let parsed = args(&["--seed", "0XFFFFFFFF", TINY, "--seed", "0", "--seed=42", "--seed", "0x2a"]).unwrap();
        assert_eq!(parsed.seeds, [u32::MAX, 0, 42, 42]);
    }

    #[test]
    fn reject_bad_arguments_before_starting_any_city() {
        for value in ["", "0x", "+1", "-1", "0x+f", "0xg", "12x", "4294967296", "0x100000000", "--jsonl"] {
            assert!(args(&[TINY, "--seed", value]).is_err(), "{value}");
        }
        for values in [
            vec!["--seed", "1"],
            vec![TINY, "--seed"],
            vec!["--original", TINY, "--seed", "0"],
            vec!["--seed", "2", "--original", TINY],
            vec![TINY, "--unknown"],
            vec!["--jsonl", "--jsonl", TINY],
            vec!["--original", "--original", TINY],
        ] {
            assert!(args(&values).is_err(), "{values:?}");
        }
    }

    fn jsonl(values: &[&str], failures: usize) -> Vec<serde_json::Value> {
        let mut output = Vec::new();
        let parsed = parse_args(std::iter::once("--jsonl").chain(values.iter().copied()).map(OsString::from)).unwrap();
        assert_eq!(run(&parsed, &mut output).unwrap(), failures);
        String::from_utf8(output)
            .unwrap()
            .lines()
            .map(|line| {
                let mut row: serde_json::Value = serde_json::from_str(line).unwrap();
                let ms = row.as_object_mut().unwrap().remove("ms").unwrap().as_f64().unwrap();
                assert!(ms >= 0.);
                row
            })
            .collect()
    }

    #[test]
    fn batch_matches_individual_replays_including_bad_inputs() {
        let batch = jsonl(&[TINY, "Cargo.toml", "--seed", "0xf13a69cd", "--seed", "0", "--seed", "42"], 3);
        let mut singles = Vec::new();
        for (path, failed) in [(TINY, 0), ("Cargo.toml", 1)] {
            singles.extend(jsonl(&["--seed", "0xf13a69cd", path], failed));
            singles.extend(jsonl(&["--original", path], failed));
            singles.extend(jsonl(&["--seed", "0x2a", path], failed));
        }
        assert_eq!(batch, singles);
        assert_eq!(batch.len(), 6);
        assert_eq!(batch[0]["city"], "tiny");
        assert_eq!(batch[0]["seed"], SEEDS[0]);
        assert_eq!(batch[0]["ok"], true);
        assert_eq!(batch[0]["report"]["stations"], 8);
        assert_eq!(batch[1]["seed"], 0);
        assert_eq!(batch[2]["seed"], 42);
        assert_eq!(batch[3]["city"], "Cargo");
        assert_eq!(batch[3]["ok"], false);
        assert!(batch[3]["error"].is_string());
        assert!(batch[3]["report"].is_null());
    }

    #[test]
    fn seed_zero_preserves_the_original_byte_for_byte() {
        let mut network: Network = serde_json::from_str(include_str!("../../../examples/tiny.json")).unwrap();
        let before = serde_json::to_vec(&network).unwrap();
        jitter(&mut network, 0);
        assert!(serde_json::to_vec(&network).unwrap() == before);
        jitter(&mut network, SEEDS[0]);
        assert!(serde_json::to_vec(&network).unwrap() != before);
    }

    #[test]
    fn failures_participate_in_both_ranks() {
        assert_eq!(summary(vec![3., 1., 2.], 1, false), "failed/2.5");
        assert_eq!(summary(vec![3., 1., 2.], 1, true), "failed/1.5");
        assert_eq!(summary(vec![1., 2.], 2, false), "failed/failed");
        assert_eq!(summary(vec![], 16, true), "failed/failed");
        assert_eq!(summary(vec![1., 3.], 0, true), "1.0/2.0");
        assert_eq!(summary(vec![1., 11., 4., 3.], 0, false), "11.0/3.5");
    }

    #[test]
    fn a_completed_map_can_fail_checks_without_losing_its_readings() {
        let report = quality::Report { hard_violations: 1, touching_corners: 1, ..Default::default() };
        assert_eq!(report.hard_errors().collect::<Vec<_>>(), [("touching_corners", 1)]);
        let check = Check { seed: 2, ms: 2., hard_errors: report.hard_errors().collect(), result: Ok(report) };
        assert!(check.failed());
        assert_eq!(check.json("city")["hard_errors"]["touching_corners"], 1);
        assert!(summary_line(&[check]).contains("hard=1.0/1.0"));
    }

    #[test]
    fn rejected_layout_counts_do_not_enter_the_median() {
        let mut network: Network = serde_json::from_str(include_str!("../../../examples/tiny.json")).unwrap();
        network.stations.push(auto_metro_map::model::Station { id: "unserved".into(), ..Default::default() });
        let check = measure(&network, 0);
        let row = check.json("tiny");
        assert_eq!(row["ok"], false);
        assert_eq!(row["hard_errors"]["missing_stations"], 1);
        assert!(row["report"].is_null());
        assert!(summary_line(&[check]).contains("hard=failed/failed"));
    }
}
