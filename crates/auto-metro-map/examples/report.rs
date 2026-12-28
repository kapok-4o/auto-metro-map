//! `cargo run --example report -- [directory]` draws all example networks
//! into directory (default: report) and writes index.html there.
//! `cargo run --example report -- before after` reads the two snapshots
//! without rerunning layout and writes after/compare.html. The largest
//! absolute score changes come first, followed by unpaired snapshots.
//! If the default layout fails, try a spread of 0.5 and show the actual
//! spread in the report so the two layouts can be compared on their merits.

use auto_metro_map::{graph, lay_out, quality, svg, Network, Options};
use std::{
    collections::BTreeSet,
    env,
    error::Error,
    fmt::Write,
    fs,
    path::{Path, PathBuf},
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn main() -> Result<()> {
    let args: Vec<PathBuf> = env::args_os().skip(1).map(PathBuf::from).collect();
    match args.as_slice() {
        [] => generate(Path::new("report")),
        [output] => generate(output),
        [before, after] => {
            let mut cities = stems(before)?;
            cities.extend(stems(after)?);
            publish(Some(before), after, &cities)
        }
        _ => Err("usage: report [output-directory] | report before-directory after-directory".into()),
    }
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

fn generate(output: &Path) -> Result<()> {
    let input = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let cities = stems(&input)?;
    fs::create_dir_all(output)?;
    if input.canonicalize()? == output.canonicalize()? {
        return Err("choose an output directory separate from the input networks".into());
    }
    for city in &cities {
        let json = format!("{city}.json");
        let net: Network = serde_json::from_slice(&fs::read(input.join(&json))?)?;
        let graph = graph::build(&net)?;
        let mut options = Options::default();
        let map = match lay_out(&net, &options) {
            Err(auto_metro_map::Error::NoLayout) => {
                options.spread = 0.5;
                eprintln!("{city} has no default layout. Retrying with spread {}.", options.spread);
                lay_out(&net, &options)?
            }
            result => result?,
        };
        let theme = svg::Theme { text_size: options.text_size, ..svg::Theme::default() };
        let report = quality::measure_with_text_size(&net, &graph, &map, theme.text_size);
        let mut data = serde_json::to_value(&report)?;
        data["spread"] = options.spread.into();
        data["attribution"] = map.attribution.clone().into();
        data["name"] = net.name.into();
        fs::write(output.join(format!("{city}.svg")), svg::render(&map, &theme))?;
        fs::write(output.join(json), serde_json::to_vec_pretty(&data)?)?;
        println!("{city}  {} stations  {} hard violations  {:.2} points", report.stations, report.hard_violations, report.score);
    }
    publish(None, output, &cities)
}

struct Snapshot {
    numbers: serde_json::Value,
    svg: String,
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
    ("missing_hops", "Missing hops", Lower),
    ("extra_hops", "Extra hops", Lower),
    ("off_axis_segments", "Off-axis segments", Lower),
    ("station_hits", "Non-stop marker hits", Lower),
    ("track_overlaps", "Overlapping tracks", Lower),
    ("false_crossings", "Unjustified crossings", Lower),
    ("label_track_overlaps", "Name / track", Lower),
    ("label_marker_overlaps", "Name / marker", Lower),
    ("label_label_overlaps", "Name / name", Lower),
    ("ambiguous_labels", "Ambiguous names", Lower),
    ("acute_angles", "Acute angles", Lower),
    ("wrong_station_order", "Wrong cyclic order", Lower),
    ("on_axis", "On-axis length share", Higher),
    ("bends", "Bends", Lower),
    ("bends_at_interchanges", "Bends at interchanges", Lower),
    ("bends_over_90", "Turns over 90°", Lower),
    ("worst_detour", "Worst detour", Lower),
    ("detours_over_1_5", "Detours over 1.5", Lower),
    ("spacing", "Spacing P90 / P10", Lower),
    ("labelled", "Named stations", Higher),
    ("horizontal_ratio", "Horizontal share", Higher),
    ("label_flips", "Name side or angle changes", Lower),
    ("direction_error", "Transfer bearing error (°)", Lower),
    ("ring_error", "Ring corners, sides and spacing (° equivalent)", Lower),
    ("parallel_crossings", "Lane crossings", Lower),
];

fn value(snapshot: Option<&Snapshot>, key: &str) -> Option<f64> {
    snapshot?.numbers.get(key)?.as_f64()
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
    html.push_str("<div class=scroll><table><thead><tr><th scope=col>Measure</th>");
    html.push_str(if compare { "<th>Before</th><th>After</th><th>Change</th>" } else { "<th>Value</th>" });
    html.push_str("</tr></thead><tbody>");
    for &(key, title, goal) in METRICS {
        let (a, b) = (value(before, key), value(after, key));
        let _ = write!(html, "<tr><th scope=row>{title}</th>");
        let cell = |x: Option<f64>| format!("<td>{}</td>", x.map_or("—".into(), number));
        if compare {
            html.push_str(&cell(a));
        }
        html.push_str(&cell(b));
        if compare {
            html.push_str(&change(a, b, goal));
        }
        html.push_str("</tr>");
    }
    html.push_str("</tbody></table></div>");
}

fn figure(html: &mut String, data: Option<&Snapshot>, title: &str, caption: &str) {
    let _ = write!(html, "<figure><figcaption>{caption}");
    if let Some(spread) = value(data, "spread") {
        let note = if spread == Options::default().spread { "" } else { " (non-default)" };
        let _ = write!(html, " · Spread {spread}{note}");
    }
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
    fn difference(&self) -> f64 {
        match (value(self.before.as_ref(), "score"), value(self.after.as_ref(), "score")) {
            (Some(a), Some(b)) => (b - a).abs(),
            _ => -1.0, // An unpaired snapshot follows even an unchanged pair.
        }
    }

    fn by_change(a: &Self, b: &Self) -> std::cmp::Ordering {
        b.difference().total_cmp(&a.difference()).then_with(|| a.key.cmp(b.key))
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
        html.push_str("Cities are ordered by absolute score change, largest first. ");
    }
    html.push_str("Click any map to zoom.</p><nav>");
    for (index, city) in snapshots.iter().enumerate() {
        let _ = write!(html, "<a href=\"#city{index}\">{}</a>", escape(city.key));
    }
    html.push_str("</nav></header><main>");
    for (index, City { key: city, before: a, after: b }) in snapshots.into_iter().enumerate() {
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
    fn every_report_field_has_a_row() {
        let data = serde_json::to_value(quality::Report::default()).unwrap();
        let fields: BTreeSet<_> = data.as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(fields, METRICS.iter().map(|item| item.0).collect());
    }

    #[test]
    fn changes_follow_each_metrics_direction() {
        let old =
            Snapshot { numbers: serde_json::json!({"score":10,"missing_hops":0,"labelled":5,"bends":12}), svg: String::new() };
        let new =
            Snapshot { numbers: serde_json::json!({"score":0,"missing_hops":1,"labelled":6,"bends":11}), svg: String::new() };
        let mut html = String::new();
        table(&mut html, Some(&old), Some(&new), true);
        for result in ["bad>Worse -10", "bad>Worse +1", "good>Better +1", "good>Better -1"] {
            assert!(html.contains(result));
        }
        assert_eq!(change(None, Some(1.), Higher), "<td>—</td>");
    }

    #[test]
    fn changes_of_either_sign_precede_unpaired_cities() {
        let score = |n| Some(Snapshot { numbers: serde_json::json!({"score": n}), svg: String::new() });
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
