//! `cargo run --release --locked --example stages` prints one JSON object per
//! city and page shape. Each case warms up once, then measures five rounds.
//! Layout builds its own graph and checks multiple candidates. The separate
//! graph build and quality check on the final map overlap that work, so the
//! four medians cannot be added to obtain end-to-end time.
//!
//! Append `-- --rounds 3 --export old` to change the count and save a baseline.
//! Use a fresh directory for each revision, then run `diff -r old new`.
//! Only the raw Map, full layout report and SVG go into the byte comparison.

use auto_metro_map::{graph, lay_out_detailed, quality, svg, Network, Options};
use serde_json::json;
use std::{
    env,
    error::Error,
    fs,
    hint::black_box,
    io::Write,
    num::NonZeroUsize,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn median_ms(mut times: Vec<Duration>) -> Option<f64> {
    let n = times.len();
    if n == 0 {
        return None;
    }
    times.sort_unstable();
    let middle = times[(n - 1) / 2].as_nanos() + times[n / 2].as_nanos();
    Some(middle as f64 / 2. / 1_000_000.)
}

#[derive(Default)]
struct Samples {
    graph: Vec<Duration>,
    layout: Vec<Duration>,
    quality: Vec<Duration>,
    render: Vec<Duration>,
}

fn timed<T>(samples: &mut Vec<Duration>, run: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let result = black_box(run());
    samples.push(start.elapsed());
    result
}

#[derive(PartialEq)]
struct Snapshot {
    map: Vec<u8>,
    report: Vec<u8>,
    svg: String,
}

impl Snapshot {
    fn export(&self, dir: &Path, name: &str) -> Result<()> {
        fs::create_dir_all(dir)?;
        for (suffix, bytes) in
            [("map.json", self.map.as_slice()), ("report.json", self.report.as_slice()), ("svg", self.svg.as_bytes())]
        {
            fs::File::create_new(dir.join(format!("{name}.{suffix}")))?.write_all(bytes)?;
        }
        Ok(())
    }
}

fn sample(net: &Network, options: &Options, theme: &svg::Theme, times: &mut Samples) -> Result<Snapshot> {
    let graph = timed(&mut times.graph, || graph::build(net)).map_err(|e| format!("graph: {e}"))?;
    let layout = timed(&mut times.layout, || lay_out_detailed(net, options)).map_err(|e| format!("layout: {e}"))?;
    let check = timed(&mut times.quality, || quality::measure_with_text_size(net, &graph, &layout.map, options.text_size));
    let svg = timed(&mut times.render, || svg::render(&layout.map, theme));

    if layout.report.hard_violations != 0 || check.hard_violations != 0 {
        return Err(
            format!("hard violations in layout={}, recheck={}", layout.report.hard_violations, check.hard_violations).into()
        );
    }
    // The independent check does not include the layout's paper diagnostics.
    Ok(Snapshot { map: serde_json::to_vec(&layout.map)?, report: serde_json::to_vec(&layout.report)?, svg })
}

fn benchmark(city: &str, options: &Options, theme: &svg::Theme, rounds: usize) -> Result<(Snapshot, Samples)> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../examples/{city}.json"));
    let net = serde_json::from_slice(&fs::read(path)?)?;
    let baseline = sample(&net, options, theme, &mut Samples::default()).map_err(|e| format!("warmup: {e}"))?;
    let mut times = Samples::default();
    for round in 1..=rounds {
        let current = sample(&net, options, theme, &mut times).map_err(|e| format!("round {round}: {e}"))?;
        if current != baseline {
            return Err(format!("round {round} differs from warmup").into());
        }
    }
    Ok((baseline, times))
}

fn main() -> Result<()> {
    const USAGE: &str = "usage: stages [--rounds N] [--export DIR]";
    let mut rounds = 5;
    let mut export = None;
    let mut args = env::args_os().skip(1);
    while let Some(flag) = args.next() {
        match flag.to_str() {
            Some("--rounds") => rounds = args.next().ok_or(USAGE)?.to_str().ok_or(USAGE)?.parse::<NonZeroUsize>()?.get(),
            Some("--export") => export = Some(PathBuf::from(args.next().ok_or(USAGE)?)),
            _ => return Err(USAGE.into()),
        }
    }

    let mut failed = false;
    for city in ["london", "chengdu", "vienna"] {
        for (mode, target_aspect_ratio) in [("natural", None), ("portrait", Some(0.72))] {
            let options = Options { target_aspect_ratio, ..Options::default() };
            let theme = svg::Theme { text_size: options.text_size, ..svg::Theme::default() };
            let mut row = json!({
                "city": city, "mode": mode, "options": options, "theme": theme,
                "overlap": "Layout includes graph construction and quality checks. Do not sum the stages."
            });
            let result = benchmark(city, &options, &theme, rounds).and_then(|(baseline, times)| {
                if let Some(dir) = &export {
                    baseline.export(dir, &format!("{city}-{mode}")).map_err(|e| format!("export: {e}"))?;
                }
                Ok(times)
            });
            match result {
                Ok(times) => {
                    row["status"] = "ok".into();
                    row["warmup"] = 1.into();
                    row["rounds"] = times.layout.len().into();
                    row["unit"] = "ms".into();
                    row["median"] = json!({
                        "graph": median_ms(times.graph), "layout": median_ms(times.layout),
                        "quality": median_ms(times.quality), "render": median_ms(times.render),
                    });
                }
                Err(error) => {
                    failed = true;
                    row["status"] = "failed".into();
                    row["requested_rounds"] = rounds.into();
                    row["error"] = error.to_string().into();
                }
            }
            println!("{row}");
        }
    }
    if failed {
        return Err("some measurements failed".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn median_keeps_submillisecond_samples_and_distinguishes_missing_data() {
        let micros = |values: &[u64]| values.iter().copied().map(Duration::from_micros).collect();
        assert_eq!(median_ms(micros(&[900, 100, 250])), Some(0.25));
        assert_eq!(median_ms(micros(&[900, 100, 750, 250])), Some(0.5));
        assert_eq!(median_ms(micros(&[])), None);
    }

    #[test]
    fn a_failed_layout_yields_no_samples() {
        let options = Options { target_aspect_ratio: Some(0.), ..Options::default() };
        let result = benchmark("tiny", &options, &svg::Theme::default(), 2);
        assert!(matches!(result, Err(e) if e.to_string().starts_with("warmup: layout:")));
    }

    #[test]
    fn warmup_is_excluded_and_the_full_layout_is_preserved() {
        let options = Options { target_aspect_ratio: Some(0.72), ..Options::default() };
        let theme = svg::Theme::default();
        let (baseline, times) = benchmark("tiny", &options, &theme, 2).unwrap();
        for stage in [times.graph, times.layout, times.quality, times.render] {
            assert_eq!(stage.len(), 2);
        }
        let net = serde_json::from_str(include_str!("../../../examples/tiny.json")).unwrap();
        let layout = lay_out_detailed(&net, &options).unwrap();
        assert!(layout.report.paper.is_some());
        assert_eq!(baseline.map, serde_json::to_vec(&layout.map).unwrap());
        assert_eq!(baseline.report, serde_json::to_vec(&layout.report).unwrap());
        assert_eq!(baseline.svg, svg::render(&layout.map, &theme));
    }
}
