//! `cargo run --example report -- [directory] [--aspect ratio]` draws all
//! example networks into directory (default: report) and writes index.html.
//! The optional target is page width divided by height, e.g. 0.72 for portrait.
//! Omit it to keep the natural layout.
//! `report old-draw new-draw [networks ...]` compares two draw executables
//! on one or more input directories (default: examples). `report old new`
//! also accepts two snapshot directories with a JSON file per city.
//! Both print Markdown. Use `report --html old new` for the SVG comparison
//! in new/compare.html. Only snapshot generation retries layout failures.
//! If layout fails, retry at the same aspect with spread 0.5. Record the
//! spread that produced the drawing, including on a retry.

use auto_metro_map::{graph, lay_out, quality, svg, Network, Options};
use std::{
    collections::BTreeSet,
    env,
    error::Error,
    fmt::Write,
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
    thread,
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn main() -> Result<()> {
    let mut args: Vec<PathBuf> = env::args_os().skip(1).map(PathBuf::from).collect();
    let aspect = take_aspect(&mut args)?;
    match args.as_slice() {
        [] => generate(Path::new("report"), aspect),
        [output] => generate(output, aspect),
        [flag, before, after] if flag == Path::new("--html") => {
            let mut cities = stems(before)?;
            cities.extend(stems(after)?);
            publish(Some(before), after, &cities)
        }
        [before, after, inputs @ ..] => compare(before, after, inputs),
    }
}

fn take_aspect(args: &mut Vec<PathBuf>) -> Result<Option<f64>> {
    let flag = Path::new("--aspect");
    let Some(index) = args.iter().position(|arg| arg == flag) else { return Ok(None) };
    let ratio = args
        .get(index + 1)
        .and_then(|arg| arg.to_str()?.parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v > 0.)
        .ok_or("--aspect requires a positive finite width/height ratio")?;
    args.drain(index..=index + 1);
    if args.len() > 1 || args.iter().any(|arg| arg == flag || arg == Path::new("--html")) {
        return Err("--aspect is only valid for snapshot generation: report [directory] [--aspect ratio]".into());
    }
    Ok(Some(ratio))
}

fn stems(directory: &Path) -> Result<BTreeSet<String>> {
    let mut cities = BTreeSet::new();
    for item in fs::read_dir(directory)? {
        let path = item?.path();
        if path.extension().is_some_and(|s| s == "json") && path.is_file() {
            if let Some(s) = path.file_stem().and_then(|v| v.to_str()) {
                cities.insert(s.to_owned());
            }
        }
    }
    Ok(cities)
}

// Keep the two programs on exactly the same input. Larger networks start
// first so that one slow city is less likely to hold up the final batch.
struct Job {
    city: String,
    input: PathBuf,
    bytes: u64,
}

fn jobs(before: &Path, after: &Path, inputs: &[PathBuf]) -> Result<Vec<Job>> {
    let mut jobs = Vec::new();
    if before.is_dir() && after.is_dir() {
        if !inputs.is_empty() {
            return Err("snapshot directories already specify the cities".into());
        }
        let mut cities = stems(before)?;
        cities.extend(stems(after)?);
        for city in cities {
            jobs.push(Job { input: format!("{city}.json").into(), city, bytes: 0 });
        }
    } else if before.is_file() && after.is_file() {
        let default = [examples()];
        let dirs = if inputs.is_empty() { &default[..] } else { inputs };
        for dir in dirs {
            for stem in stems(dir)? {
                let input = dir.join(format!("{stem}.json"));
                let bytes = input.metadata()?.len();
                let city = if dirs.len() > 1 { format!("{}/{stem}", dir.display()) } else { stem };
                jobs.push(Job { city, input, bytes });
            }
        }
    } else {
        return Err("expected two draw executables or two snapshot directories".into());
    }
    if jobs.is_empty() {
        return Err("no JSON files found".into());
    }
    jobs.sort_by_key(|j| std::cmp::Reverse(j.bytes));
    Ok(jobs)
}

type Reading = std::result::Result<serde_json::Value, &'static str>;

fn parse_report(bytes: &[u8]) -> Reading {
    // Older draw programs append a human-readable timing line after the JSON.
    let mut stream = serde_json::Deserializer::from_slice(bytes).into_iter::<serde_json::Value>();
    let Some(Ok(value)) = stream.next() else { return Err("invalid JSON") };
    if !all_metrics().any(|(key, _, _)| field(&value, key).is_some_and(serde_json::Value::is_number)) {
        return Err("no measurements");
    }
    Ok(value)
}

fn measure(source: &Path, input: &Path) -> Reading {
    if source.is_dir() {
        let bytes = fs::read(source.join(input)).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => "absent",
            _ => "unreadable",
        })?;
        return parse_report(&bytes);
    }
    // The original draw interface requires an SVG destination. Discard
    // the image so workers never share a file or overwrite a snapshot.
    let sink = if cfg!(windows) { "NUL" } else { "/dev/null" };
    let output = Command::new(source).arg(input).arg(sink).output().map_err(|_| "could not start")?;
    if !output.status.success() {
        return Err("draw failed");
    }
    let mut data = parse_report(&output.stdout)?;
    // The draw command takes no layout options. Label the convention
    // explicitly since older binaries do not print their defaults.
    if data.get("spread").is_none() && data.get("text_size").is_none() && data.get("language").is_none() {
        data["draw_defaults"] = true.into();
    }
    Ok(data)
}

struct Comparison<'a> {
    city: &'a str,
    before: Reading,
    after: Reading,
}

fn compare(before: &Path, after: &Path, inputs: &[PathBuf]) -> Result<()> {
    let jobs = jobs(before, after, inputs)?;
    let before = before.canonicalize()?;
    let after = after.canonicalize()?;
    let workers = thread::available_parallelism().map_or(2, usize::from).clamp(2, 8).min(jobs.len());
    let next = AtomicUsize::new(0);
    let mut rows = thread::scope(|scope| -> Result<Vec<Comparison<'_>>> {
        let mut threads = Vec::new();
        for _ in 0..workers {
            threads.push(thread::Builder::new().spawn_scoped(scope, || {
                let mut rows = Vec::new();
                while let Some(job) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
                    rows.push(Comparison {
                        city: &job.city,
                        before: measure(&before, &job.input),
                        after: measure(&after, &job.input),
                    });
                }
                rows
            })?);
        }
        let mut rows = Vec::new();
        for worker in threads {
            rows.extend(worker.join().map_err(|_| "comparison worker failed")?);
        }
        Ok(rows)
    })?;
    rows.sort_by_key(|r| r.city);
    let mut output = std::io::stdout().lock();
    std::io::Write::write_all(&mut output, markdown(&rows).as_bytes())?;
    let failed = rows.iter().flat_map(|r| [&r.before, &r.after]).filter(|r| matches!(r, Err(e) if *e != "absent")).count();
    if failed > 0 {
        return Err(format!("{failed} measurements failed. See the status column.").into());
    }
    Ok(())
}

fn cell(s: &str) -> String {
    escape(s).replace('\\', "\\\\").replace('|', "\\|").replace(['\r', '\n'], " ")
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Group {
    Same,
    Different,
    Unknown,
}

impl Group {
    fn title(self) -> &'static str {
        match self {
            Self::Same => "Matching settings",
            Self::Different => "Different settings",
            Self::Unknown => "Incomplete settings or missing measurements",
        }
    }
}

const COMPARABILITY: &str = "Spread, text size, language and requested page shape must match. \
    Natural means no target was requested. Missing or invalid targets (including unreported legacy settings) \
    are excluded. Actual width/height is shown for context only.";

#[derive(Clone, Copy, PartialEq)]
enum AspectRequest {
    Natural,
    Target(f64),
    Unreported,
    Invalid,
}

fn positive_ratio(value: &serde_json::Value) -> Option<f64> {
    value.as_f64().filter(|r| r.is_finite() && *r > 0.)
}

fn aspect_request(data: &serde_json::Value) -> AspectRequest {
    // Indexing a missing field also returns null. Only an explicit null
    // records a natural layout. Never infer a request from the fitted size.
    let Some(value) = data.get("target_aspect_ratio") else { return AspectRequest::Unreported };
    let target = positive_ratio(value);
    if let Some(fitted) = data["aspect"].get("target") {
        if target.is_none() || target != positive_ratio(fitted) {
            return AspectRequest::Invalid;
        }
    }
    if value.is_null() {
        AspectRequest::Natural
    } else {
        target.map_or(AspectRequest::Invalid, AspectRequest::Target)
    }
}

fn settings(data: Option<&serde_json::Value>) -> String {
    let Some(data) = data else { return "—".into() };
    let base = if data["draw_defaults"] == true {
        "draw defaults (unreported)".into()
    } else {
        let numeric = |key: &str| data[key].as_f64().map_or_else(|| "—".into(), |x| x.to_string());
        let language = data["language"].as_str().map_or_else(|| "—".into(), |s| format!("{s:?}"));
        format!("spread={}, text_size={}, language={language}", numeric("spread"), numeric("text_size"))
    };
    let target = match aspect_request(data) {
        AspectRequest::Natural => "natural".into(),
        AspectRequest::Target(ratio) => ratio.to_string(),
        AspectRequest::Unreported => "unreported".into(),
        AspectRequest::Invalid => "invalid".into(),
    };
    let actual = positive_ratio(&data["aspect"]["actual"]).or_else(|| positive_ratio(&data["actual_aspect_ratio"]));
    let actual = actual.map_or_else(|| "—".into(), number);
    format!("{base}, aspect target={target}, actual={actual}")
}

fn group(a: Option<&serde_json::Value>, b: Option<&serde_json::Value>) -> Group {
    let (Some(a), Some(b)) = (a, b) else { return Group::Unknown };
    use AspectRequest::{Invalid, Unreported};
    let mut result = match (aspect_request(a), aspect_request(b)) {
        (Unreported | Invalid, _) | (_, Unreported | Invalid) => Group::Unknown,
        (left, right) if left == right => Group::Same,
        _ => return Group::Different,
    };
    for key in ["spread", "text_size", "language"] {
        let valid = |v: &serde_json::Value| if key == "language" { v.is_string() } else { v.is_number() };
        if !valid(&a[key]) || !valid(&b[key]) {
            result = Group::Unknown;
        } else if a[key] != b[key] {
            return Group::Different;
        }
    }
    result
}

fn markdown(rows: &[Comparison<'_>]) -> String {
    let mut out = format!("Values and status are shown before → after. A dash means unavailable. {COMPARABILITY}\n");
    let mut losses = Vec::new();
    for section in [Group::Same, Group::Different, Group::Unknown] {
        let mut header = false;
        for row in rows {
            let (before, after) = (row.before.as_ref().ok(), row.after.as_ref().ok());
            if group(before, after) != section {
                continue;
            }
            if !header {
                let _ = write!(out, "\n### {}\n\n| City | Status | Before settings | After settings |", section.title());
                for (key, _, _) in all_metrics() {
                    let _ = write!(out, " {key} |");
                }
                let _ = writeln!(out, "\n|---|---|---|---|{}", "---:|".repeat(all_metrics().count()));
                header = true;
            }
            let status = |v: &Reading| v.as_ref().err().copied().unwrap_or("ok");
            let _ = write!(
                out,
                "| {} | {} → {} | {} | {} |",
                cell(row.city),
                status(&row.before),
                status(&row.after),
                cell(&settings(before)),
                cell(&settings(after))
            );
            for (key, _, goal) in all_metrics() {
                let (a, b) = (before.and_then(|v| field(v, key)?.as_f64()), after.and_then(|v| field(v, key)?.as_f64()));
                let display = |v: Option<f64>| v.map(number).unwrap_or_else(|| "—".into());
                let mut pair = format!("{} → {}", display(a), display(b));
                if let (Some(x), Some(y)) = (a, b) {
                    if x != y && number(x) == number(y) {
                        pair = format!("{x} → {y}");
                    }
                    if section == Group::Same {
                        let loss = match goal {
                            Lower => y - x,
                            Higher => x - y,
                            Context => 0.,
                        };
                        if loss > 0. {
                            losses.push((loss / x.abs().max(1.), row.city, key, pair.clone()));
                        }
                    }
                }
                let _ = write!(out, " {pair} |");
            }
            out.push('\n');
        }
    }
    losses.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| (a.1, a.2).cmp(&(b.1, b.2))));
    out.push_str("\n### Largest regressions\n\n");
    if losses.is_empty() {
        out.push_str("No regressions among comparable measurements.\n");
    } else {
        out.push_str("Ranked by deterioration divided by max(1, |before|). Station and hop counts are context only.\n\n");
        for (i, (loss, city, key, pair)) in losses.iter().take(10).enumerate() {
            let _ = writeln!(out, "{}. {} · `{key}` · {pair} (loss {})", i + 1, cell(city), number(*loss));
        }
    }
    out
}

fn examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples")
}

fn generate(output: &Path, target_aspect_ratio: Option<f64>) -> Result<()> {
    let input = examples();
    let cities = stems(&input)?;
    fs::create_dir_all(output)?;
    if input.canonicalize()? == output.canonicalize()? {
        return Err("choose an output directory separate from the input networks".into());
    }
    for city in &cities {
        let json = format!("{city}.json");
        let net = serde_json::from_slice(&fs::read(input.join(&json))?)?;
        let snapshot = snapshot(city, net, target_aspect_ratio)?;
        fs::write(output.join(format!("{city}.svg")), snapshot.svg)?;
        fs::write(output.join(json), serde_json::to_vec_pretty(&snapshot.numbers)?)?;
    }
    publish(None, output, &cities)
}

struct Snapshot {
    numbers: serde_json::Value,
    svg: String,
}

fn snapshot(city: &str, net: Network, target_aspect_ratio: Option<f64>) -> Result<Snapshot> {
    let graph = graph::build(&net)?;
    let mut options = Options { target_aspect_ratio, ..Options::default() };
    let map = match lay_out(&net, &options) {
        Err(auto_metro_map::Error::NoLayout) => {
            options.spread = 0.5;
            eprintln!("{city} has no layout at the default spread. Retrying with spread {}.", options.spread);
            lay_out(&net, &options)?
        }
        result => result?,
    };
    let theme = svg::Theme { text_size: options.text_size, ..svg::Theme::default() };
    let report = quality::measure_with_text_size(&net, &graph, &map, theme.text_size);
    let svg = svg::render(&map, &theme);
    let mut data = serde_json::to_value(&report)?;
    data["spread"] = options.spread.into();
    data["text_size"] = options.text_size.into();
    data["language"] = options.language.into();
    data["target_aspect_ratio"] = options.target_aspect_ratio.into();
    data["aspect"] = serde_json::to_value(map.aspect)?;
    // Natural layouts have no AspectFit. Measure the rendered page without
    // inventing a target or changing draw's null representation.
    if map.aspect.is_none() {
        data["actual_aspect_ratio"] = rendered_ratio(&svg).into();
    }
    data["attribution"] = map.attribution.into();
    data["name"] = net.name.into();
    println!("{city}  {} stations  {} hard violations  {:.2} points", report.stations, report.hard_violations, report.score);
    Ok(Snapshot { numbers: data, svg })
}

fn rendered_ratio(svg: &str) -> Option<f64> {
    let view = svg.split_once("viewBox=\"")?.1.split_once('"')?.0;
    let mut size = view.split_ascii_whitespace().skip(2);
    let width = size.next()?.parse::<f64>().ok()?;
    let height = size.next()?.parse::<f64>().ok()?;
    Some(width / height)
}

fn read(directory: &Path, city: &str) -> Result<Option<Snapshot>> {
    let path = directory.join(format!("{city}.json"));
    if !path.try_exists()? {
        return Ok(None);
    }
    let numbers = serde_json::from_slice(&fs::read(path)?)?;
    let svg = fs::read_to_string(directory.join(format!("{city}.svg")))?;
    Ok(Some(Snapshot { numbers, svg }))
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

// Load the SVG as an image, never as markup in the report document.
// Escape URL delimiters as well as HTML syntax so colours and text survive.
fn image_url(svg: &str) -> String {
    let mut url = String::from("data:image/svg+xml;charset=utf-8,");
    for byte in svg.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b':' | b'=' | b',' | b'.' | b'-' | b'_' | b'(' | b')' => {
                url.push(byte as char)
            }
            _ => {
                let _ = write!(url, "%{byte:02X}");
            }
        }
    }
    url
}

#[derive(Clone, Copy)]
enum Goal {
    Lower,
    Higher,
    Context,
}
use Goal::*;

const METRICS: &[(&str, &str, Goal)] = &[
    ("score", "Score", Higher),
    ("stations", "Network stations", Context),
    ("hops", "Network hops", Context),
    ("hard_violations", "Hard violations", Lower),
    ("missing_stations", "Missing stations", Lower),
    ("duplicate_stations", "Duplicate stations", Lower),
    ("extra_stations", "Unknown stations", Lower),
    ("wrong_station_lines", "Incorrect stopping lines", Lower),
    ("wrong_labels", "Incorrect names", Lower),
    ("missing_hops", "Missing hops", Lower),
    ("extra_hops", "Extra hops", Lower),
    ("off_axis_segments", "Off-axis segments", Lower),
    ("station_hits", "Non-stop marker hits", Lower),
    ("track_overlaps", "Overlapping tracks", Lower),
    ("false_crossings", "Unjustified crossings", Lower),
    ("added_crossings", "Crossings of added services", Context),
    ("touching_corners", "Non-crossing contacts", Lower),
    ("label_track_overlaps", "Name / track", Lower),
    ("label_marker_overlaps", "Name / marker", Lower),
    ("label_label_overlaps", "Name / name", Lower),
    ("ambiguous_labels", "Ambiguous names", Lower),
    ("ambiguous_continuations", "Ambiguous continuation arrows", Lower),
    ("acute_angles", "Acute angles", Lower),
    ("wrong_station_order", "Wrong cyclic order", Lower),
    ("on_axis", "On-axis length share", Higher),
    ("bends", "Bends", Lower),
    ("short_bends", "Bends with an arm under half a cell", Lower),
    ("kinks", "Short double bends", Lower),
    ("walk_triangles", "Walking loops", Lower),
    ("near_parallel", "Close parallel track (cells)", Lower),
    ("bends_at_interchanges", "Bends at interchanges", Lower),
    ("bends_over_90", "Turns over 90°", Lower),
    ("worst_detour", "Worst detour", Lower),
    ("detours_over_1_5", "Detours over 1.5", Lower),
    ("spacing", "Spacing P90 / P10", Lower),
    ("spacing_median", "Median line spacing ratio", Lower),
    ("spacing_worst", "Worst line spacing ratio", Lower),
    ("empty", "Empty area share", Lower),
    ("label_fill", "Page area occupied by station name boxes", Higher),
    ("labelled", "Named stations", Higher),
    ("missing_important_names", "Unnamed transfers and termini", Lower),
    ("missing_ordinary_names", "Unnamed ordinary stations", Lower),
    ("slanted_on_vertical", "Oblique names on vertical track", Lower),
    ("side_switches", "Name side changes", Lower),
    ("horizontal_ratio", "Horizontal share", Higher),
    ("label_flips", "Name side or angle changes", Lower),
    ("direction_error", "Transfer bearing error (°)", Lower),
    ("ring_error", "Ring corners, sides and spacing (° equivalent)", Lower),
    ("ring_symmetry", "Worst ring reflection overlap", Higher),
    ("ring_centres", "Largest centre gap (inner widths)", Lower),
    ("parallel_crossings", "Lane crossings", Lower),
];

const PAPER_METRICS: &[(&str, &str, Goal)] =
    &[("paper.long_hop_ratio", "Long-hop ratio", Context), ("paper.centre_area", "Centre area share", Context)];

fn all_metrics() -> impl Iterator<Item = (&'static str, &'static str, Goal)> {
    METRICS.iter().chain(PAPER_METRICS).copied()
}

fn field<'a>(numbers: &'a serde_json::Value, key: &str) -> Option<&'a serde_json::Value> {
    key.split('.').try_fold(numbers, |value, part| value.get(part))
}

fn value(snapshot: Option<&Snapshot>, key: &str) -> Option<f64> {
    field(&snapshot?.numbers, key)?.as_f64()
}

fn number(v: f64) -> String {
    if v.fract() == 0.0 {
        format!("{v:.0}")
    } else if v.abs() < 0.001 {
        format!("{v:.2e}")
    } else {
        format!("{v:.3}")
    }
}

fn change(before: Option<f64>, after: Option<f64>, goal: Goal) -> String {
    let (Some(a), Some(b)) = (before, after) else { return "<td>—</td>".into() };
    if a == b {
        return "<td class=muted>·</td>".into();
    }
    let (class, word) = match goal {
        Context => ("muted", ""),
        Higher if b > a => ("good", "Better"),
        Lower if b < a => ("good", "Better"),
        _ => ("bad", "Worse"),
    };
    let sign = if b > a { "+" } else { "" };
    format!("<td class={class}>{word} {sign}{}</td>", number(b - a))
}

fn table(html: &mut String, before: Option<&Snapshot>, after: Option<&Snapshot>, compare: bool) {
    let comparable = group(before.map(|s| &s.numbers), after.map(|s| &s.numbers)) == Group::Same;
    html.push_str("<div class=scroll><table><thead><tr><th scope=col>Measure</th>");
    html.push_str(if compare { "<th>Before</th><th>After</th><th>Change</th>" } else { "<th>Value</th>" });
    html.push_str("</tr></thead><tbody>");
    for (key, title, goal) in all_metrics() {
        let (a, b) = (value(before, key), value(after, key));
        let _ = write!(html, "<tr><th scope=row>{title}</th>");
        let cell = |x: Option<f64>| format!("<td>{}</td>", x.map_or("—".into(), number));
        if compare {
            html.push_str(&cell(a));
        }
        html.push_str(&cell(b));
        if compare {
            if comparable {
                html.push_str(&change(a, b, goal));
            } else {
                html.push_str("<td>—</td>");
            }
        }
        html.push_str("</tr>");
    }
    html.push_str("</tbody></table></div>");
}

fn figure(html: &mut String, data: Option<&Snapshot>, title: &str, caption: &str) {
    let _ = write!(html, "<figure><figcaption>{caption}");
    let _ = write!(html, " · {}", escape(&settings(data.map(|s| &s.numbers))));
    html.push_str("</figcaption>");
    if let Some(snapshot) = data {
        let src = image_url(&snapshot.svg);
        let credit = escape(snapshot.numbers["attribution"].as_str().unwrap_or_default());
        let _ = write!(
            html,
            r#"<button class="map" type="button" title="Enlarge map"><img alt="{title} · {caption}" src="{src}"><span>Enlarge ↗</span></button><small>{credit}</small>"#
        );
    } else {
        html.push_str("<p>No snapshot for this city.</p>");
    }
    html.push_str("</figure>");
}

struct City<'a> {
    key: &'a str,
    before: Option<Snapshot>,
    after: Option<Snapshot>,
}

impl City<'_> {
    fn group(&self) -> Group {
        group(self.before.as_ref().map(|s| &s.numbers), self.after.as_ref().map(|s| &s.numbers))
    }

    fn difference(&self) -> f64 {
        if self.group() != Group::Same {
            return -1.;
        }
        match (value(self.before.as_ref(), "score"), value(self.after.as_ref(), "score")) {
            (Some(a), Some(b)) => (b - a).abs(),
            _ => -1.0, // An unpaired snapshot follows even an unchanged pair.
        }
    }

    fn by_change(a: &Self, b: &Self) -> std::cmp::Ordering {
        a.group().cmp(&b.group()).then_with(|| b.difference().total_cmp(&a.difference())).then_with(|| a.key.cmp(b.key))
    }
}

fn publish(before: Option<&Path>, after: &Path, cities: &BTreeSet<String>) -> Result<()> {
    if cities.is_empty() {
        return Err("no network snapshots found".into());
    }
    let compare = before.is_some();
    let mut snapshots = Vec::with_capacity(cities.len());
    for city in cities {
        snapshots.push(City {
            key: city,
            before: before.map(|dir| read(dir, city)).transpose()?.flatten(),
            after: read(after, city)?,
        });
    }
    if compare {
        snapshots.sort_by(City::by_change);
    }
    let mut html = String::from(HEAD);
    let mode = if compare { "Snapshot comparison" } else { "Network quality" };
    let _ = write!(html, "<header><h1>{mode}</h1><p>Higher scores are better. Each hard violation costs 1,000 points. ");
    if compare {
        let _ = write!(html, "Only cities with matching settings are ranked by absolute score change. {COMPARABILITY} ");
    }
    html.push_str("Click any map to zoom.</p><nav>");
    for (index, city) in snapshots.iter().enumerate() {
        let _ = write!(html, "<a href=\"#city{index}\">{}</a>", escape(city.key));
    }
    html.push_str("</nav></header><main>");
    let mut previous = None;
    for (index, snapshot) in snapshots.into_iter().enumerate() {
        let section = snapshot.group();
        if compare && previous != Some(section) {
            let _ = write!(html, "<h2>{}</h2>", section.title());
            previous = Some(section);
        }
        let City { key: city, before: a, after: b } = snapshot;
        let title =
            escape(b.as_ref().or(a.as_ref()).and_then(|s| s.numbers["name"].as_str()).filter(|s| !s.is_empty()).unwrap_or(city));
        let layout = if compare { "compare" } else { "single" };
        let _ =
            write!(html, r##"<section id="city{index}"><h2>{title}<a href="#top">Back to top ↑</a></h2><div class="{layout}">"##);
        if compare {
            figure(&mut html, a.as_ref(), &title, "Before");
        }
        figure(&mut html, b.as_ref(), &title, if compare { "After" } else { "Map" });
        table(&mut html, a.as_ref(), b.as_ref(), compare);
        html.push_str("</div></section>");
    }
    html.push_str(FOOT);
    let file = if compare { "compare.html" } else { "index.html" };
    fs::write(after.join(file), html)?;
    println!("Wrote {file} for {} networks.", cities.len());
    Ok(())
}

const HEAD: &str = r#"<!doctype html>
<html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Metro map quality</title>
<style>
*{box-sizing:border-box}body{margin:0 auto;max-width:1580px;padding:2.5vw;background:#f2f5f7;color:#15283b;font:15px/1.45 system-ui,sans-serif}
h1,h2,p,figure{margin:0}h1{letter-spacing:-.04em;font-size:clamp(2rem,4vw,3.8rem)}
nav{display:flex;gap:.6rem;flex-wrap:wrap;margin:1rem 0}a{color:#005b70}
nav a,button{background:#fff;border:1px solid #cbd7de;border-radius:6px;padding:.45rem .9rem;color:#005b70;cursor:pointer;font:inherit}
nav a{text-decoration:none;text-transform:capitalize}nav a:hover,button:hover{border-color:#005b70;background:#effbfc}
section{background:white;border-radius:12px;padding:1.5vw;margin:1.4rem 0}
h2{display:flex;align-items:center;justify-content:space-between;padding-bottom:1rem}h2 a{font:14px system-ui}
.single,.compare{display:grid;gap:1.25rem;align-items:start;grid-template-columns:minmax(0,1fr) minmax(20em,30%)}
.compare{grid-template-columns:repeat(2,minmax(0,1fr)) minmax(30em,34%)}
figcaption{font-weight:650;margin-bottom:.4rem}small,.muted{color:#617487}small{overflow-wrap:anywhere}
.map{position:relative;width:100%;padding:.4rem}.map img{width:100%;height:clamp(22rem,65vh,52rem);object-fit:contain}
.map span{position:absolute;bottom:.5rem;right:.5rem;background:#fff;padding:.2rem .55rem;border-radius:.4rem;font-size:.85rem}
.scroll{overflow:auto}table{width:100%;font-size:13px;white-space:nowrap;border-collapse:collapse;font-variant-numeric:tabular-nums;text-align:right}
th,td{padding:.24rem .42rem;border-bottom:1px solid #e3e9ed}th:first-child{text-align:left}tbody th{font-weight:450}
thead,tr:nth-child(1),tr:nth-child(4){background:#ebf1f5}tr:nth-child(1)>*,tr:nth-child(4)>*{font-weight:700}
.good{background:#d6f5e7;color:#005439}.bad{background:#fee4de;color:#992b14}
dialog{width:96vw;height:96vh;max-width:none;max-height:none;border:none;border-radius:9px;padding:0;color:inherit}
dialog::backdrop{background:#10283bd9}dialog[open]{display:flex;flex-direction:column}
form{display:flex;align-items:center;gap:.5rem;padding:.55rem;background:#f2f5f7}form strong{margin-right:auto}
#viewport{flex:1;overflow:auto}#full{display:block;width:100%;height:auto;max-width:none}
@media(max-width:1150px){.compare{grid-template-columns:repeat(2,minmax(0,1fr))}.compare .scroll{grid-column:1/-1}}
@media(max-width:730px){.single,.compare{display:block}.map img{height:42vh}figure{margin-bottom:1rem}section{padding:.9rem}form{flex-wrap:wrap}}
</style><body id="top">
"#;

const FOOT: &str = r#"</main>
<dialog aria-label="Enlarged map"><form method="dialog">
<strong></strong><button type="button" id="out" aria-label="Zoom out">−</button>
<button type="button" id="fit">Fit width</button><button type="button" id="in" aria-label="Zoom in">+</button>
<button>Close</button></form><div id="viewport"><img id="full" alt=""></div></dialog>
<script>
const dialog=document.querySelector('dialog'), full=document.querySelector('#full'), viewport=document.querySelector('#viewport');
let zoom=1;
function resize(next){
  const factor=next/zoom, x=viewport.scrollLeft+viewport.clientWidth/2, y=viewport.scrollTop+viewport.clientHeight/2;
  full.style.width=next*100+'%';
  viewport.scrollTo(x*factor-viewport.clientWidth/2,y*factor-viewport.clientHeight/2);
  zoom=next;
}
document.querySelectorAll('.map').forEach(button=>button.onclick=()=>{
  const image=button.querySelector('img');
  full.src=image.src;
  full.alt=dialog.querySelector('strong').textContent=image.alt;
  dialog.showModal();resize(1);viewport.scrollTo(0,0);
});
document.querySelector('#out').onclick=()=>resize(Math.max(0.5,zoom/1.5));
document.querySelector('#in').onclick=()=>resize(Math.min(16,zoom*1.5));
document.querySelector('#fit').onclick=()=>resize(1);
</script></body></html>"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_pretty_draw_output_and_plain_snapshots() {
        let old = parse_report(b"{\n  \"score\": 12.0\n}\nlaid out in 6ms\n").unwrap();
        let new = parse_report(br#"{"score":12.0}"#).unwrap();
        assert_eq!(old, new);
        assert!(parse_report(b"not JSON").is_err());
        assert!(parse_report(br#"{"stations":[],"lines":[]}"#).is_err());
    }

    #[test]
    fn missing_values_and_failed_draws_are_not_improvements() {
        let row = Comparison { city: "a|b\nc", before: Ok(serde_json::json!({"bends":2})), after: Err("draw failed") };
        let output = markdown(&[row]);
        assert!(output.contains(r"| a\|b c | ok → draw failed |"));
        assert!(output.contains(" 2 → — |"));
        assert!(output.contains("No regressions"));
    }

    fn measured(mut data: serde_json::Value) -> serde_json::Value {
        data["spread"] = 0.6.into();
        data["text_size"] = 0.3.into();
        data["language"] = "".into();
        data.as_object_mut().unwrap().entry("target_aspect_ratio").or_insert(serde_json::Value::Null);
        data
    }

    #[test]
    fn aspect_is_optional_and_only_for_generation() {
        let parse = |args: &[&str]| {
            let mut args: Vec<_> = args.iter().map(PathBuf::from).collect();
            take_aspect(&mut args).map(|ratio| (args, ratio))
        };
        assert_eq!(parse(&[]).unwrap(), (vec![], None));
        assert_eq!(parse(&["out"]).unwrap(), (vec!["out".into()], None));
        assert_eq!(parse(&["--aspect", "0.72"]).unwrap(), (vec![], Some(0.72)));
        for args in [["out", "--aspect", "1.78"], ["--aspect", "1.78", "out"]] {
            assert_eq!(parse(&args).unwrap(), (vec!["out".into()], Some(1.78)));
        }
        for value in ["", "0", "-1", "NaN", "inf", "1e999", "portrait"] {
            assert!(parse(&["out", "--aspect", value]).is_err());
        }
        assert!(parse(&["--aspect"]).is_err());
        assert!(parse(&["--aspect", "1", "--aspect", "2"]).is_err());
        assert!(parse(&["old", "new", "--aspect", "1"]).is_err());
        assert!(parse(&["--html", "old", "new", "--aspect", "1"]).is_err());
        for args in [&["old", "new"][..], &["--html", "old", "new"], &["draw1", "draw2", "inputs"]] {
            assert_eq!(parse(args).unwrap(), (args.iter().map(PathBuf::from).collect(), None));
        }
    }

    #[test]
    fn snapshots_record_the_request_and_the_rendered_page() {
        let net: Network = serde_json::from_str(include_str!("../../../examples/tiny.json")).unwrap();
        for target_aspect_ratio in [None, Some(0.72), Some(1.78)] {
            let options = Options { target_aspect_ratio, ..Options::default() };
            let expected = lay_out(&net, &options).unwrap();
            let result = snapshot("tiny", net.clone(), target_aspect_ratio).unwrap();
            assert_eq!(result.svg.as_bytes(), svg::render(&expected, &svg::Theme::default()).as_bytes());
            let data = &result.numbers;
            assert_eq!(data["spread"], options.spread);
            assert_eq!(data["text_size"], options.text_size);
            assert_eq!(data["language"], options.language);
            assert_eq!(data.get("target_aspect_ratio"), Some(&serde_json::json!(target_aspect_ratio)));
            assert_eq!(data.get("aspect"), Some(&serde_json::json!(expected.aspect)));
            let actual = rendered_ratio(&result.svg).unwrap();
            assert!(actual.is_finite() && actual > 0.);
            assert!(settings(Some(data)).contains(&format!("actual={}", number(actual))));
        }
        assert!(snapshot("empty", Network::default(), Some(0.72)).is_err());
    }

    #[test]
    fn portrait_and_natural_layouts_do_not_compete() {
        let natural = measured(serde_json::json!({"score": 90, "target_aspect_ratio": null, "aspect": null}));
        let portrait = measured(serde_json::json!({
            "score": 60, "target_aspect_ratio": 0.72, "aspect": {"target": 0.72, "actual": 0.75}
        }));
        let output = markdown(&[Comparison { city: "test", before: Ok(natural), after: Ok(portrait) }]);
        assert!(output.contains("No regressions"));
        assert!(output.contains("Different settings"));
        assert!(output.contains("aspect target=natural"));
        assert!(output.contains("aspect target=0.72, actual=0.750"));
    }

    #[test]
    fn both_reports_compare_requests_and_only_display_the_fit() {
        let page = |target, actual, score| {
            measured(serde_json::json!({
                "score": score, "target_aspect_ratio": target,
                "aspect": {"target": target, "actual": actual, "relative_error": actual / target - 1.}
            }))
        };
        let before = page(0.72, 0.75, 90);
        for (target, actual, comparable) in [(0.72, 0.81, true), (1.78, 0.75, false), (0.73, 0.75, false)] {
            let after = page(target, actual, 60);
            let output = markdown(&[Comparison { city: "city", before: Ok(before.clone()), after: Ok(after.clone()) }]);
            let city = City {
                key: "city",
                before: Some(Snapshot { numbers: before.clone(), svg: String::new() }),
                after: Some(Snapshot { numbers: after, svg: String::new() }),
            };
            let mut html = String::new();
            figure(&mut html, city.after.as_ref(), "city", "After");
            table(&mut html, city.before.as_ref(), city.after.as_ref(), true);
            let label = format!("aspect target={target}, actual={}", number(actual));
            assert!(output.contains(&label) && html.contains(&label));
            assert_eq!(output.contains("city · `score` · 90 → 60"), comparable);
            assert_eq!(html.contains("Worse -30"), comparable);
            assert_eq!(city.difference(), if comparable { 30. } else { -1. });
        }
    }

    #[test]
    fn legacy_or_invalid_targets_are_never_assumed_natural() {
        let natural = measured(serde_json::json!({"score": 90}));
        let legacy = serde_json::json!({"score": 60, "spread": 0.6, "text_size": 0.3, "language": ""});
        let mut cases = vec![
            legacy.clone(),
            measured(serde_json::json!({
                "score": 60, "target_aspect_ratio": 1.78, "aspect": {"target": 0.72, "actual": 0.75}
            })),
        ];
        for value in [0.into(), (-1).into(), "0.72".into(), true.into(), serde_json::json!({})] {
            let mut bad = legacy.clone();
            bad["target_aspect_ratio"] = value;
            cases.push(bad);
        }
        for unknown in cases {
            assert!(group(Some(&unknown), Some(&unknown)) == Group::Unknown);
            assert!(group(Some(&unknown), Some(&natural)) == Group::Unknown);
            let output = markdown(&[Comparison { city: "old", before: Ok(natural.clone()), after: Ok(unknown.clone()) }]);
            assert!(output.contains("No regressions"));
            let mut html = String::new();
            let snapshot = Snapshot { numbers: unknown, svg: String::new() };
            figure(&mut html, Some(&snapshot), "old", "After");
            let label = if snapshot.numbers == legacy { "aspect target=unreported" } else { "aspect target=invalid" };
            assert!(output.contains(label) && html.contains(label));
        }
    }

    #[test]
    fn missing_results_and_old_filters_still_apply_with_a_target() {
        let page = measured(serde_json::json!({"target_aspect_ratio": 0.72, "score": 90}));
        let mut other = page.clone();
        other["aspect"] = serde_json::json!({"actual": 0.78});
        assert!(group(Some(&page), Some(&other)) == Group::Same);
        for (key, value) in [("spread", 0.5.into()), ("text_size", 0.4.into()), ("language", "fr".into())] {
            let mut changed = other.clone();
            changed[key] = value;
            assert!(group(Some(&page), Some(&changed)) == Group::Different);
            changed.as_object_mut().unwrap().remove(key);
            assert!(group(Some(&page), Some(&changed)) == Group::Unknown);
        }
        let rows =
            ["absent", "draw failed"].map(|error| Comparison { city: "test", before: Ok(page.clone()), after: Err(error) });
        let output = markdown(&rows);
        for text in ["ok → absent", "ok → draw failed", "90 → —", "No regressions"] {
            assert!(output.contains(text));
        }
    }

    #[test]
    fn only_matching_settings_are_ranked() {
        let first = measured(serde_json::json!({"score":87}));
        let mut other = measured(serde_json::json!({"score":84.5}));
        other["spread"] = 0.5.into();
        let output = markdown(&[Comparison { city: "test", before: Ok(first.clone()), after: Ok(other.clone()) }]);
        for text in ["Different settings", "spread=0.6", "spread=0.5", "text_size=0.3", "No regressions"] {
            assert!(output.contains(text));
        }
        let old = Snapshot { numbers: first.clone(), svg: String::new() };
        let new = Snapshot { numbers: other, svg: String::new() };
        let mut html = String::new();
        table(&mut html, Some(&old), Some(&new), true);
        assert!(!html.contains("Worse"));
        for (key, value) in [("language", "fr".into()), ("text_size", 0.4.into())] {
            let mut other = first.clone();
            other[key] = value;
            assert!(group(Some(&first), Some(&other)) == Group::Different);
        }
        let legacy = serde_json::json!({"spread":0.6});
        assert!(group(Some(&first), Some(&legacy)) == Group::Unknown);
        assert!(group(Some(&new.numbers), Some(&legacy)) == Group::Different);
    }

    #[test]
    fn ranks_only_deterioration_with_stable_ties_and_a_ten_item_limit() {
        let cities = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k"];
        let rows = cities.map(|city| Comparison {
            city,
            before: Ok(measured(serde_json::json!({"stations":1,"bends":0,"labelled":3,"score":50,"empty":0.25}))),
            after: Ok(measured(
                serde_json::json!({"stations":500,"bends":1,"labelled":5,"score":if city=="k" {-1} else {50},"empty":0.249}),
            )),
        });
        let output = markdown(&rows);
        let list: Vec<_> = output.lines().filter(|l| l.contains(" · ")).collect();
        assert_eq!(list.len(), 10);
        assert!(list[0].starts_with("1. k · `score` · 50 → -1"));
        assert!(list[1].starts_with("2. a · `bends` · 0 → 1"));
        assert!(list[9].starts_with("10. i · `bends`"));
    }

    #[test]
    fn every_report_field_has_a_row() {
        let data = serde_json::to_value(quality::Report::default()).unwrap();
        let fields: BTreeSet<_> = data.as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(fields, METRICS.iter().map(|item| item.0).collect());
        let paper = serde_json::to_value(quality::PaperMetrics::default()).unwrap();
        let fields: BTreeSet<_> = paper.as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(fields, PAPER_METRICS.iter().map(|item| item.0.strip_prefix("paper.").unwrap()).collect());
    }

    #[test]
    fn changes_follow_each_metrics_direction() {
        let old = Snapshot {
            numbers: measured(serde_json::json!({"score":10,"missing_hops":0,"labelled":5,"bends":12})),
            svg: String::new(),
        };
        let new = Snapshot {
            numbers: measured(serde_json::json!({"score":0,"missing_hops":1,"labelled":6,"bends":11})),
            svg: String::new(),
        };
        let mut html = String::new();
        table(&mut html, Some(&old), Some(&new), true);
        for result in ["bad>Worse -10", "bad>Worse +1", "good>Better +1", "good>Better -1"] {
            assert!(html.contains(result));
        }
        assert_eq!(change(None, Some(1.), Higher), "<td>—</td>");
    }

    #[test]
    fn changes_of_either_sign_precede_unpaired_cities() {
        let score = |n| Some(Snapshot { numbers: measured(serde_json::json!({"score": n})), svg: String::new() });
        let mut cities = [
            City { key: "a", before: None, after: score(100) },
            City { key: "b", before: score(3), after: score(3) },
            City { key: "d", before: score(5), after: score(8) },
            City { key: "c", before: score(4), after: score(1) },
            City { key: "e", before: score(0), after: score(-10) },
        ];
        cities.sort_by(City::by_change);
        assert_eq!(cities.map(|city| city.key), ["e", "c", "d", "b", "a"]);
    }

    #[test]
    fn absent_measurements_are_distinct_from_zero() {
        let numbers = serde_json::to_value(quality::Report::default()).unwrap();
        let old = Snapshot { numbers: serde_json::json!({"score": 0}), svg: String::new() };
        let new = Snapshot { numbers, svg: String::new() };
        let mut html = String::new();
        table(&mut html, Some(&old), Some(&new), true);
        assert!(html.contains("Ambiguous names</th><td>—</td><td>0</td><td>—</td>"));
    }

    #[test]
    fn reports_show_continuations_and_paper_metrics() {
        let old = measured(serde_json::json!({
            "score": 80,
            "ambiguous_continuations": 2,
            "paper": {"long_hop_ratio": 2.5, "centre_area": 0.0}
        }));
        let new = measured(serde_json::json!({
            "score": 81,
            "ambiguous_continuations": 1,
            "paper": {"long_hop_ratio": 0.0, "centre_area": 0.25}
        }));
        let markdown_output = markdown(&[Comparison { city: "paper", before: Ok(old.clone()), after: Ok(new.clone()) }]);
        for text in ["ambiguous_continuations", "long_hop_ratio", "centre_area", "2 → 1", "2.500 → 0"] {
            assert!(markdown_output.contains(text), "missing {text} in Markdown report\n{markdown_output}");
        }

        let old = Snapshot { numbers: serde_json::json!({"score": 80}), svg: String::new() };
        let new = Snapshot { numbers: new, svg: String::new() };
        let mut html = String::new();
        table(&mut html, Some(&old), Some(&new), true);
        for text in [
            "Ambiguous continuation arrows",
            "Long-hop ratio</th><td>—</td><td>0</td><td>—</td>",
            "Centre area share</th><td>—</td><td>0.250</td><td>—</td>",
        ] {
            assert!(html.contains(text), "missing {text} in HTML report\n{html}");
        }
    }

    #[test]
    fn fewer_ambiguous_continuations_are_ranked_as_better() {
        let row = |city, before, after| Comparison {
            city,
            before: Ok(measured(serde_json::json!({"ambiguous_continuations": before}))),
            after: Ok(measured(serde_json::json!({"ambiguous_continuations": after}))),
        };
        let output = markdown(&[row("worse", 1, 2), row("better", 2, 1)]);
        assert!(output.contains("worse · `ambiguous_continuations` · 1 → 2"));
        assert!(!output.contains("better · `ambiguous_continuations`"));
    }

    #[test]
    fn maps_and_credits_are_data_in_the_page() {
        let data = Snapshot { numbers: serde_json::json!({"attribution":"A & <B>"}), svg: "<svg fill=\"#123\">駅</svg>".into() };
        let mut html = String::new();
        figure(&mut html, Some(&data), "City", "Map");
        assert!(html.contains("data:image/svg+xml"));
        assert!(html.contains("%23123"));
        assert!(html.contains("A &amp; &lt;B&gt;"));
        assert!(!html.contains("<svg"));
    }
}
