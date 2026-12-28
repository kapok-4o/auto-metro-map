//! Stress layout with small, reproducible coordinate changes.
//! cargo run --release --example jitter -- examples/*.json
//! Use --original to check each input once without moving stations.

use auto_metro_map::{graph, lay_out, quality, Network, Options};
use std::{env, error::Error, fs, path::Path, thread, time::Instant};

const SEEDS: [u32; 16] = [
    0xf13a69cd, 0x19bc3ab7, 0x6fd03485, 0xabb7c2cd, 0x657a1937, 0x3f857dc2, 0x1c20ae71, 0x854cb6f9, 0x60758ed3, 0xdb71f634,
    0xd07af732, 0x12ef7658, 0x613ae8d7, 0xaff294c0, 0x04458a11, 0x2b3f19ea,
];

fn jitter(network: &mut Network, mut seed: u32) {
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

#[derive(Default)]
struct Results {
    samples: Vec<(quality::Report, f64)>,
    failures: Vec<String>,
}

impl Results {
    fn failed(&self) -> usize {
        self.failures.len() + self.samples.iter().filter(|(r, _)| r.hard_violations > 0).count()
    }

    fn line(&self) -> String {
        let failed = self.failures.len();
        let metric = |get: fn(&quality::Report) -> usize, lower_is_worse| {
            summary(self.samples.iter().map(|(r, _)| get(r) as f64).collect(), failed, lower_is_worse)
        };
        let mut line = format!(
            "n={} stations={} names={} hard={} bends={} short_bends={} ms={} flips={}",
            self.samples.len() + failed,
            self.samples.first().map_or_else(|| "—".to_owned(), |(r, _)| r.stations.to_string()),
            metric(|r| r.labelled, true),
            metric(|r| r.hard_violations, false),
            metric(|r| r.bends, false),
            metric(|r| r.short_bends, false),
            summary(self.samples.iter().map(|(_, ms)| *ms).collect(), failed, false),
            metric(|r| r.label_flips, false),
        );
        if failed != 0 {
            line.push_str(&format!(" failed seeds: {}", self.failures.join(", ")));
        }
        line
    }
}

fn measure(path: &Path, seeds: &[u32]) -> Result<(String, usize), Box<dyn Error>> {
    let original: Network = serde_json::from_slice(&fs::read(path)?)?;
    let mut results = Results::default();
    let mut details = String::new();
    for &seed in seeds {
        let mut network = original.clone();
        if seed != 0 {
            jitter(&mut network, seed);
        }
        let start = Instant::now();
        let result = lay_out(&network, &Options::default());
        let ms = start.elapsed().as_secs_f64() * 1000.;
        match result.and_then(|map| Ok(quality::measure_network(&network, &graph::build(&network)?, &map))) {
            Ok(report) => {
                if report.hard_violations > 0 {
                    details.push_str(&format!(" {seed:#x}:"));
                    for (key, count) in report.hard_errors() {
                        details.push_str(&format!(" {key}={count}"));
                    }
                }
                results.samples.push((report, ms));
            }
            Err(error) => results.failures.push(format!("{seed:#x}: {error}")),
        }
    }
    Ok((results.line() + &details, results.failed()))
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut paths = env::args_os().skip(1).peekable();
    let seeds: &[u32] = if paths.next_if(|s| s == "--original").is_some() { &[0] } else { &SEEDS };
    let paths: Vec<_> = paths.collect();
    if paths.is_empty() {
        return Err("usage: jitter [--original] network.json ...".into());
    }
    println!("Worst/median per metric, time for layout alone");
    // Bound parallel work even when passed an entire directory. Emit results
    // in argument order so reports from different revisions can be compared.
    let workers = thread::available_parallelism().map_or(1, usize::from).min(8);
    let mut failed = 0;
    for batch in paths.chunks(workers) {
        thread::scope(|scope| {
            let jobs: Vec<_> = batch
                .iter()
                .map(|file| {
                    scope.spawn(move || {
                        let path = Path::new(file);
                        let city = path.file_stem().unwrap_or_default().to_string_lossy();
                        let (result, count) = measure(path, seeds).unwrap_or_else(|err| (format!("failed: {err}"), seeds.len()));
                        (format!("{city} {result}"), count)
                    })
                })
                .collect();
            for job in jobs {
                match job.join() {
                    Ok((line, count)) => {
                        println!("{line}");
                        failed += count;
                    }
                    Err(_) => {
                        eprintln!("failed to run a city");
                        failed += seeds.len();
                    }
                }
            }
        });
    }
    println!("{failed} of {} checks failed", paths.len() * seeds.len());
    if failed > 0 {
        return Err("some checks failed".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failures_participate_in_both_ranks() {
        assert_eq!(summary(vec![3., 1., 2.], 1, false), "failed/2.5");
        assert_eq!(summary(vec![3., 1., 2.], 1, true), "failed/1.5");
        assert_eq!(summary(vec![1., 2.], 2, false), "failed/failed");
        assert_eq!(summary(vec![], 16, true), "failed/failed");
        assert_eq!(summary(vec![1., 3.], 0, true), "1.0/2.0");
    }

    #[test]
    fn a_completed_map_can_fail_checks_without_losing_its_readings() {
        let mut results = Results::default();
        let report = quality::Report { hard_violations: 1, touching_corners: 1, ..Default::default() };
        assert_eq!(report.hard_errors().collect::<Vec<_>>(), [("touching_corners", 1)]);
        results.samples.push((report, 2.));
        assert_eq!(results.failed(), 1);
        assert!(results.line().contains("hard=1.0/1.0"));
    }
}
