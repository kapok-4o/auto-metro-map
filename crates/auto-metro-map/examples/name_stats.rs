//! cargo run --locked --release --example name_stats -- examples/*.json
use auto_metro_map::{lay_out_detailed, svg, Network, Options};
use std::{env, error::Error, fs, path::PathBuf, time::Instant};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = env::args_os().skip(1).peekable();
    let audit = args.next_if(|s| s == "--audit").is_some();
    for path in args.map(PathBuf::from) {
        let network: Network = serde_json::from_slice(&fs::read(&path)?)?;
        let start = Instant::now();
        let result = lay_out_detailed(&network, &Options::default())?;
        let seconds = start.elapsed().as_secs_f64();
        let mut row = svg::name_stats(&result.map);
        row["city"] = path.file_stem().unwrap().to_string_lossy().as_ref().into();
        row["seconds"] = seconds.into();
        row["report"] = serde_json::to_value(result.report)?;
        // The SVG checks run in Python. Send the same map's measurements
        // with its markup so the full audit only lays out each input once.
        if audit {
            let map = &result.map;
            let theme = svg::Theme::default();
            let walks = svg::walk_metrics(map, &theme)
                .into_iter()
                .map(|walk| {
                    let ids = walk.ends.map(|i| &map.stations[i].id);
                    serde_json::json!({"ids":ids, "metrics":walk})
                })
                .collect::<Vec<_>>();
            row["walks"] = walks.into();
            row["wayfinding"] = serde_json::to_value(svg::wayfinding::measure(map))?;
            row["svg"] = svg::render(map, &theme).into();
        }
        println!("{row}");
    }
    Ok(())
}
