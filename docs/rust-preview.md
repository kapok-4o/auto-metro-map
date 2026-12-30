
# Check a line preview

Preview a service on a finished [`Map`]. If [`Map::station_groups`] contains
split stations, all three calls reject the edit with [`Error::SplitStationEdit`].
Add the line to the source [`Network`] and run [`lay_out_detailed`] again.

| Call | Success | Failure |
| --- | --- | --- |
| [`grow::add_line`] | The new map | [`Error`] |
| [`grow::add_line_with_report`] | [`grow::Addition`] with the map, level and blockages | [`Error`] |
| [`grow::preview_line`] | The same addition | [`grow::PreviewError`] with the cause or failed interval |

## Add a shuttle from Bay to Pier

[`grow::Addition::level`] records the highest relaxation used. Level 0 uses the original
routing limits. Levels 1 through 4 allow longer routes, tighter gaps
or adjusted draft positions. Level 5 can leave conflicts in a successful
preview. Inspect `blockages` for obstacles found during the search, then
check the actual map. A blockage can describe an earlier attempt.

[`quality::measure`] assumes that station order and line indices match
the graph. It uses the default text size. [`quality::measure_network`]
also checks station IDs, names and service paths. For other sizes, pass
the renderer's base text size in grid cells to [`quality::measure_with_text_size`].
Label multipliers still apply.

For [`quality::measure_preview`], keep the original [`graph::Graph`] as
the geographic reference. Clone the [`Network`] and append each new station.
Add the line with its full path, including existing stops. The old network
alone would flag Pier and its track as unexpected, even with the new line ID.

```rust
use auto_metro_map::{
    graph, grow::{add_line, add_line_with_report, preview_line, NewLine, Stop},
    lay_out, model::{Line, Station}, quality, Network, Options,
};
use serde_json::{json, to_vec};

let net: Network = serde_json::from_value(json!({
    "name": "Harbour",
    "stations": [
        {"id":"a", "name":"Arch", "lon":0.00, "lat":0.0},
        {"id":"b", "name":"Bay",  "lon":0.01, "lat":0.0}
    ],
    "lines": [{"id":"A", "name":"Main", "color":"#206090", "paths":[["a","b"]]}]
})).unwrap();
let options = Options { label_scales: vec![1.0, 1.2], ..Options::default() };
let graph = graph::build(&net).unwrap();
let original = lay_out(&net, &options).unwrap();
let before = to_vec(&original).unwrap();

// Check the finished drawing and try printing the names larger.
let basic = quality::measure(&graph, &original);
let full = quality::measure_network(&net, &graph, &original);
assert_eq!((basic.hard_violations, full.hard_violations), (0, 0));
let larger = quality::measure_with_text_size(&net, &graph, &original, 0.45);
assert!(larger.label_fill > full.label_fill);

let line = NewLine {
    id: "B".into(), name: "Shuttle".into(), short: "B".into(), color: "#903050".into(),
    stops: vec![Stop::Existing("b".into()), Stop::New { id: "p".into(), name: "Pier".into() }],
};

let grown = add_line(&original, &line, &options).unwrap();
let addition = add_line_with_report(&original, &line, &options).unwrap();
let preview = preview_line(&original, &line, &options).unwrap();
assert_eq!(to_vec(&grown).unwrap(), to_vec(&addition.map).unwrap());
assert_eq!(to_vec(&addition).unwrap(), to_vec(&preview).unwrap());
assert_eq!(preview.level, 0);
assert!(preview.blockages.is_empty());
assert!(preview.moved_labels.is_empty());
// Bay becomes a transfer. Its larger type waits until the next full layout.
assert_eq!(preview.pending_label_tiers, ["b"]);
assert_eq!(to_vec(&grown.lines[..original.lines.len()]).unwrap(), to_vec(&original.lines).unwrap());
assert_eq!(to_vec(&grown.labels[..original.labels.len()]).unwrap(), to_vec(&original.labels).unwrap());
assert_eq!(to_vec(&grown.tracks[..original.tracks.len()]).unwrap(), to_vec(&original.tracks).unwrap());
for (old, new) in original.stations.iter().zip(&grown.stations) {
    assert_eq!((&old.id, old.at), (&new.id, new.at));
}

let added_ids = [line.id.as_str()];
let stale = quality::measure_preview(&net, &graph, &preview.map, options.text_size, &added_ids);
assert_eq!((stale.extra_stations, stale.extra_hops), (1, 1));

let mut expanded = net.clone();
expanded.stations.push(Station {
    id: "p".into(), name: "Pier".into(), lon: 0.02, ..Station::default()
});
expanded.lines.push(Line {
    id: line.id.clone(), name: line.name.clone(), short: line.short.clone(), color: line.color.clone(),
    paths: vec![vec!["b".into(), "p".into()]], ..Line::default()
});
let check = quality::measure_preview(&expanded, &graph, &preview.map, options.text_size, &added_ids);
assert_eq!((check.stations, check.hops), (3, 2));
assert_eq!(check.hard_violations, 0, "{:?}", check.hard_errors().collect::<Vec<_>>());
assert_eq!(to_vec(&original).unwrap(), before);
```

## Distinguish a compromise from a failed interval

Consider three fixed sites. With Cove close to Bay the first track
cannot clear Cove's marker. Level 5 still gives a drawing. Each
[`grow::Blockage`] names an obstacle and the stop indices it affects.
With an even smaller gap the second track disappears.

For [`grow::PreviewError::InvisibleHop`], highlight stops `from` and
`from + 1` in [`grow::NewLine::stops`]. Indices start at zero. Arch to
Bay is visible, but Bay and Cove round to the same point in the SVG.
Both add functions return [`Error::NoLayout`] without the interval index.
[`grow::PreviewError::Input`] wraps the same error they return directly.

```rust
use auto_metro_map::{
    grow::{add_line, add_line_with_report, preview_line, NewLine, PreviewError, Stop},
    model::MapStation, Error, Map, Options,
};
use serde_json::to_vec;

let options = Options::default();
let sites = |gap| Map {
    stations: [("arch", -2.0), ("bay", 0.0), ("cove", gap)]
        .into_iter().map(|(id, x)| MapStation {
            id: id.into(), at: [x, 0.0], lines: vec![],
        }).collect(),
    ..Map::default()
};
let mut line = NewLine {
    id: "S".into(), name: "Shuttle".into(), short: "S".into(), color: "#903050".into(),
    stops: ["arch", "bay", "cove"].map(|id| Stop::Existing(id.into())).into(),
};
let crowded = sites(0.1);
let before = to_vec(&crowded).unwrap();
let draft = add_line_with_report(&crowded, &line, &options).unwrap();
assert_eq!(draft.level, 5);
assert!(draft.blockages.iter().any(|b| (b.from, b.to) == (0, 1) && !b.obstacle.is_empty()));
assert_eq!(to_vec(&crowded).unwrap(), before);

let map = sites(0.0001);
let before = to_vec(&map).unwrap();
assert!(matches!(preview_line(&map, &line, &options),
    Err(PreviewError::InvisibleHop { from: 1 })));
assert_eq!(add_line_with_report(&map, &line, &options).unwrap_err(), Error::NoLayout);
assert_eq!(add_line(&map, &line, &options).unwrap_err(), Error::NoLayout);

// Input errors keep their cause.
line.stops[2] = Stop::Existing("pier".into());
let missing = Error::UnknownStation { line: "S".into(), station: "pier".into() };
assert!(matches!(preview_line(&map, &line, &options),
    Err(PreviewError::Input(error)) if error == missing));
assert_eq!(add_line_with_report(&map, &line, &options).unwrap_err(), missing);
assert_eq!(add_line(&map, &line, &options).unwrap_err(), missing);
assert_eq!(to_vec(&map).unwrap(), before);
```

## Decide which crossings need a geographic route

In [`quality::measure_preview`], `added_ids` lists the line IDs of **all**
services drawn without a geographic route, even when they only join existing stops.
The IDs refer to the expanded network. A map line's `added` flag alone
has no effect. An empty slice applies the full crossing checks.
The older [`quality::measure_network`] convention can only infer additions
when both lines and stops were appended and the new line serves a new stop.

Here the old local takes the long way from North to South via Hill.
Both ends lie east of the Main line geographically. On the schematic
the direct shuttle crosses Main once. A through crossing with a distinct
service counts as `added_crossings` if one course carries only listed
lines. Tangencies, overlaps and self-crossings still need checking.

[`quality::Report::hard_errors`] yields each nonzero hard fault as a
`(name, count)` pair. Sum the counts to get `hard_violations`. Check
these before comparing scores.

```rust
use auto_metro_map::{
    graph, grow::{preview_line, NewLine, Stop},
    model::{Line, MapLine, MapStation, Track}, quality, Map, Network, Options,
};
use serde_json::{json, to_vec};

let net: Network = serde_json::from_value(json!({
    "name": "Hill",
    "stations": [
        {"id":"w", "name":"West",  "lon":-0.01, "lat": 0.00},
        {"id":"e", "name":"East",  "lon": 0.01, "lat": 0.00},
        {"id":"n", "name":"North", "lon": 0.02, "lat": 0.02},
        {"id":"h", "name":"Hill",  "lon": 0.04, "lat": 0.00},
        {"id":"s", "name":"South", "lon": 0.02, "lat":-0.02}
    ],
    "lines": [
        {"id":"A", "name":"Main",  "color":"#206090", "paths":[["w","e"]]},
        {"id":"B", "name":"Local", "color":"#258369", "paths":[["n","h","s"]]}
    ]
})).unwrap();
let graph = graph::build(&net).unwrap();
// Fix the schematic positions so the crossing is easy to reproduce.
let [w, e, n, h, s] = [[-2., 0.], [2., 0.], [0., -4.], [4., 0.], [0., 4.]];
let map = Map {
    lines: net.lines.iter().map(|l| MapLine { id: l.id.clone(), ..MapLine::default() }).collect(),
    stations: graph.nodes.iter().zip([w, e, n, h, s]).map(|(node, at)| MapStation {
        id: net.stations[node.station.unwrap()].id.clone(), at, lines: node.lines.clone(),
    }).collect(),
    tracks: vec![
        Track { points: vec![w, e], lines: vec![0] },
        Track { points: vec![n, h], lines: vec![1] },
        Track { points: vec![h, s], lines: vec![1] },
    ],
    ..Map::default()
};
assert_eq!(quality::measure_network(&net, &graph, &map).hard_violations, 0);
let before = to_vec(&map).unwrap();
let options = Options::default();
let shuttle = NewLine {
    id: "X".into(), name: "Direct".into(), short: "X".into(), color: "#903050".into(),
    stops: vec![Stop::Existing("n".into()), Stop::Existing("s".into())],
};
let preview = preview_line(&map, &shuttle, &options).unwrap();
let mut expanded = net.clone();
expanded.lines.push(Line {
    id: shuttle.id.clone(), paths: vec![vec!["n".into(), "s".into()]], ..Line::default()
});

let measure = |ids: &[&str]| quality::measure_preview(
    &expanded, &graph, &preview.map, options.text_size, ids
);
assert!(preview.map.lines.last().unwrap().added);
let strict = measure(&[]);
assert_eq!((strict.added_crossings, strict.hard_violations), (0, 1));
assert_eq!(strict.hard_errors().collect::<Vec<_>>(), [("false_crossings", 1)]);
assert_eq!(strict.hard_violations, strict.hard_errors().map(|(_, n)| n).sum::<usize>());
let check = measure(&["X"]);
assert_eq!((check.added_crossings, check.false_crossings), (1, 0));
assert_eq!(check.hard_violations, 0);
assert!(check.hard_errors().next().is_none());
assert_eq!(to_vec(&map).unwrap(), before);
```

## Measure the printed page

Pass the visible network, its matching graph, the drawn map and the base
text size to [`quality::measure_paper`]. This works even on a natural page.
[`lay_out_detailed`] fills [`quality::Report::paper`] only for a requested
aspect ratio. After a successful preview, read the updated [`Map::aspect`]
and [`Map::paper_omissions`] from the returned map.

`long_hop_ratio` divides the mean length of the longest tenth of distinct
physical hops by the median hop length. With three hops the longest tenth
rounds up to one hop. `centre_area` is the fraction of the page inside the
convex hull of the densest group of interchanges, including walking
transfers. With fewer than three interchanges all stations are candidates.

```rust
use auto_metro_map::{graph, lay_out_detailed, quality, Network, Options};
use serde_json::json;

let net: Network = serde_json::from_value(json!({
    "name": "Triangle",
    "stations": [
        {"id":"a", "name":"Arch", "lon":0.00, "lat":0.00},
        {"id":"b", "name":"Bay",  "lon":0.01, "lat":0.00},
        {"id":"c", "name":"Cove", "lon":0.01, "lat":0.01}
    ],
    "lines": [
        {"id":"A", "name":"Main",    "color":"#206090", "paths":[["a","b"]]},
        {"id":"B", "name":"Harbour", "color":"#258369", "paths":[["b","c"]]},
        {"id":"C", "name":"Direct",  "color":"#903050", "paths":[["c","a"]]}
    ]
})).unwrap();
let graph = graph::build(&net).unwrap();
let mut options = Options::default();
let natural = lay_out_detailed(&net, &options).unwrap();
assert!(natural.report.paper.is_none());
let baseline = quality::measure_paper(&net, &graph, &natural.map, options.text_size);
assert!(baseline.long_hop_ratio >= 1.0);
assert!(baseline.centre_area > 0.0 && baseline.centre_area <= 1.0);

options.target_aspect_ratio = Some(1.5);
let fitted = lay_out_detailed(&net, &options).unwrap();
let paper = fitted.report.paper.unwrap();
let measured = quality::measure_paper(&net, &graph, &fitted.map, options.text_size);
assert!((paper.long_hop_ratio - measured.long_hop_ratio).abs() < 1e-9);
assert!((paper.centre_area - measured.centre_area).abs() < 1e-9);
```
