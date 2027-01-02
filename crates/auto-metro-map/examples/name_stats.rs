//! cargo run --locked --release --example name_stats -- examples/*.json
use auto_metro_map::{lay_out_detailed, lay_out_with_route, svg, Network, Options, RouteSkeleton, StopMarker};
use std::{env, error::Error, fs, path::PathBuf, time::Instant};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = env::args_os().skip(1).peekable();
    let rows = args.next_if(|s| s == "--rows").is_some();
    let level = args.next_if(|s| s == "--level").is_some();
    let audit = args.next_if(|s| s == "--audit").is_some();
    let mut options = Options::default();
    if args.next_if(|s| s == "--ticks").is_some() {
        options.stop_marker = StopMarker::Tick;
    } else {
        args.next_if(|s| s == "--dots");
    }
    if args.next_if(|s| s == "--language").is_some() {
        options.language = args.next().ok_or("missing language code")?.into_string().map_err(|_| "invalid language code")?;
    }
    let route: Option<RouteSkeleton> = if args.next_if(|s| s == "--route").is_some() {
        Some(serde_json::from_slice(&fs::read(args.next().ok_or("missing route file")?)?)?)
    } else {
        None
    };
    for path in args.map(PathBuf::from) {
        let network: Network = serde_json::from_slice(&fs::read(&path)?)?;
        let start = Instant::now();
        let result = match &route {
            Some(route) => lay_out_with_route(&network, route, &options)?,
            None => lay_out_detailed(&network, &options)?,
        };
        let seconds = start.elapsed().as_secs_f64();
        let mut row = svg::name_stats(&result.map);
        row["city"] = path.file_stem().unwrap().to_string_lossy().as_ref().into();
        row["seconds"] = seconds.into();
        row["report"] = serde_json::to_value(result.report)?;
        // The SVG checks run in Python. Send the same map's measurements
        // with its markup so the full audit only lays out each input once.
        if (rows && audit) || (level && result.map.labels.iter().any(|l| l.angle != 0.)) {
            let map = &result.map;
            let theme = svg::Theme::default();
            let widths: Vec<Vec<_>> = map
                .labels
                .iter()
                .map(|l| {
                    let size = theme.text_size * l.font_scale.unwrap_or(1.);
                    l.text.iter().map(|t| auto_metro_map::label::text_width(t, size)).collect()
                })
                .collect();
            row["widths"] = widths.into();
            row["map"] = serde_json::to_value(map)?;
            row["cell"] = theme.scale.into();
            row["size"] = theme.text_size.into();
            if !audit {
                row["svg"] = svg::render(map, &theme).into();
            }
        }
        if rows && !audit {
            row["map"] = serde_json::to_value(&result.map)?;
        }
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
            let start = Instant::now();
            row["svg"] = svg::render(map, &theme).into();
            row["render_seconds"] = start.elapsed().as_secs_f64().into();
        }
        println!("{row}");
    }
    Ok(())
}
