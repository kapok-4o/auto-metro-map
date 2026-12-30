
# Drawing a map in stages

Use [`lay_out`] for a finished map or [`lay_out_detailed`] to look up an
input station or line in that map. To try a different spacing or lane order,
run the stages below. Each example uses only public APIs and `serde_json`.

## Follow a platform through the drawing

Two services share the track from West to Quay and then fork. The input
lists Z first, but A visits Quay first during graph construction. The two
nearby platforms share a name, so A's platform represents both.

| Starting point | How to find the next item |
| --- | --- |
| Input station `i` | [`graph::Graph::node_of`] gives an optional node. Unserved stations have none. |
| Graph node `v` | [`graph::Node::station`] gives the representative input index. A crossing has none. |
| Graph edge `e` | `paths[e]` and `lanes[e]` describe the same track in the direction of `ends`. |
| Line index on a node or edge | Look up the service in the original `net.lines` table. |
| Input station or line in a full layout | Use [`Layout::station_of`] or [`Layout::line_of`]. A cut can leave a station with no index. A split station points to its first marker. |

For a split station, [`Map::station_groups`] lists the markers that share
one station ID. Count the group once when reporting station totals.

[`space::open_up`] can return the
original geometry if it cannot widen a gap. Always use the resulting
geometry for both lane order and labels. The library's map assembly is
private, so this example fills the public [`Map`] fields needed for this
network. It has no walking links, water or cuts.

```rust
use auto_metro_map::{
    graph, label, lay_out, lay_out_detailed, order, quality, route, shape, space, svg,
    model::{MapLine, MapStation, Track}, validate, Map, Network, Options,
};
use serde_json::json;

let net: Network = serde_json::from_value(json!({
    "name": "Quay",
    "stations": [
        {"id":"qs", "name":"Quay",  "lon":0.0101, "lat": 0.00},
        {"id":"n",  "name":"North", "lon":0.02,   "lat": 0.01},
        {"id":"w",  "name":"West",  "lon":0.00,   "lat": 0.00},
        {"id":"qn", "name":"Quay",  "lon":0.01,   "lat": 0.00},
        {"id":"s",  "name":"South", "lon":0.02,   "lat":-0.01}
    ],
    "lines": [
        {"id":"Z", "short":"Z", "name":"South", "color":"#b04060", "paths":[["w","qs","s"]]},
        {"id":"A", "short":"A", "name":"North", "color":"#206090", "paths":[["w","qn","n"]]}
    ]
})).unwrap();
assert!(validate(&net).is_empty());
let options = Options::default();

// 1. Go from an input platform to a node, then back to its representative.
let graph = graph::build(&net).unwrap();
let platform = 0; // qs
let quay = graph.node_of[platform].unwrap();
assert_eq!(graph.node_of[3], Some(quay)); // qn
assert_eq!(graph.nodes.len(), 4);
let representative = graph.nodes[quay].station.unwrap();
assert_eq!(net.stations[representative].id, "qn");
assert_eq!(graph.nodes[quay].lines, [0, 1]);

// 2. Plan one target per node.
let targets = shape::plan(&graph, &options);
assert_eq!(targets.len(), graph.nodes.len());

// 3. Routing gives one position per node and one path per edge.
let routed = route::lay_out(&graph, &targets, &options).unwrap();
assert_eq!(routed.at.len(), targets.len());
assert_eq!(routed.paths.len(), graph.edges.len());

// 4. Ask for more room at Quay. Pass the node, even for platform qs.
let fitted = space::fit(&net, &graph, &routed, &options);
let opened = space::open_up(&net, &graph, &fitted, &[quay], &options);
for (edge, path) in graph.edges.iter().zip(&opened.paths) {
    let [a, b] = edge.ends;
    assert_eq!(path.first(), Some(&opened.at[a]));
    assert_eq!(path.last(), Some(&opened.at[b]));
}
let west = graph.node_of[2].unwrap();
let gap = |r: &route::Routed| {
    let [x, y] = r.at[quay];
    (x - r.at[west][0]).hypot(y - r.at[west][1])
};
assert!(gap(&opened) > gap(&fitted));

// 5. Read each row from left to right facing from ends[0] to ends[1].
let lanes = order::bundle(&graph, &opened);
let shared = graph.edges.iter().position(|e| e.lines.len() == 2).unwrap();
assert_eq!(graph.edges[shared].ends, [west, quay]);
assert_eq!(lanes[shared], [1, 0]); // A on the left, Z on the right
assert_eq!(order::count_crossings(&graph, &opened, &lanes), 0);
let mut swapped = lanes.clone();
swapped[shared].reverse();
assert_eq!(order::count_crossings(&graph, &opened, &swapped), 1);

// 6. Labels refer to station IDs. A name can be omitted if it won't fit.
let labels = label::place(&net, &graph, &opened, &lanes, &options);
let name = labels.iter().find(|l| l.station == "qn").unwrap();
assert_eq!(name.text, ["Quay"]);
assert!(labels.iter().all(|l| l.station != "qs"));

// 7. The renderer takes a Map. Keep the input line order for this drawing.
let manual = Map {
    name: net.name.clone(),
    lines: net.lines.iter().map(|l| MapLine {
        id: l.id.clone(), name: l.name.clone(), short: l.short.clone(),
        color: l.color.clone(), mode: l.mode, added: false,
    }).collect(),
    stations: graph.nodes.iter().enumerate().filter_map(|(i, node)| {
        let station = &net.stations[node.station?];
        Some(MapStation { id: station.id.clone(), at: opened.at[i], lines: node.lines.clone() })
    }).collect(),
    tracks: opened.paths.iter().zip(&lanes).map(|(points, lines)| Track {
        points: points.clone(), lines: lines.clone(),
    }).collect(),
    labels,
    ..Map::default()
};
let check = quality::measure_network(&net, &graph, &manual);
assert_eq!((check.hard_violations, check.stations, check.hops), (0, 4, 3));
let light = svg::render(&manual, &svg::Theme::light());
let dark = svg::render(&manual, &svg::Theme::dark());
assert_ne!(light, dark);
assert!(light.starts_with("<svg ") && dark.starts_with("<svg "));
assert!(light.contains("fill=\"#ffffff\""));
assert!(dark.contains("fill=\"#141a24\""));
assert!(light.contains(">Quay</") && dark.contains(">Quay</"));

// The full layout can retry spacing and routing. Compare the services by ID.
let full = lay_out_detailed(&net, &options).unwrap();
assert_eq!(full.report.hard_violations, 0);
assert_eq!((full.report.stations, full.report.hops), (check.stations, check.hops));
assert_eq!((check.labelled, full.report.labelled), (4, 4));
assert_eq!(full.station_of[platform], full.station_of[3]);
assert_eq!(full.map.stations[full.station_of[platform].unwrap()].id, "qn");
assert_eq!(full.line_of, [1, 0]);
for (input, &mapped) in full.line_of.iter().enumerate() {
    assert_eq!(manual.lines[input].id, full.map.lines[mapped].id);
}
let map = lay_out(&net, &options).unwrap();
assert_eq!(serde_json::to_vec(&map).unwrap(), serde_json::to_vec(&full.map).unwrap());
let theme = svg::Theme::light();
assert_eq!(svg::render(&map, &theme), svg::render(&full.map, &theme));
```

## Look up a station after a cut

[`graph::build`] sees the original paths. The full layout applies [`Options::cuts`]
before building its graph. A station disappears only when it loses its last
service. Here cutting off Pier also changes the index of the retained Hub.
The arrow uses a map line index and station IDs.

```rust
use auto_metro_map::{graph, lay_out_detailed, Cut, Error, LayoutError, Network, Options};
use serde_json::json;

let net: Network = serde_json::from_value(json!({
    "name": "Harbour",
    "stations": [
        {"id":"h", "name":"Hub",  "lon":0.01, "lat":0.00},
        {"id":"s", "name":"Spur", "lon":0.01, "lat":0.01},
        {"id":"p", "name":"Pier", "lon":0.00, "lat":0.00},
        {"id":"e", "name":"East", "lon":0.02, "lat":0.00}
    ],
    "lines": [
        {"id":"B", "name":"Spur", "color":"#258369", "paths":[["h","s"]]},
        {"id":"A", "name":"Main", "color":"#206090", "paths":[["p","h","e"]]}
    ]
})).unwrap();
let original = graph::build(&net).unwrap();
assert_eq!(original.node_of[0], Some(1)); // Hub
assert_eq!(original.node_of[2], Some(0)); // Pier

let cut = Cut { line: "A".into(), station: "h".into(), toward: "p".into() };
let mut options = Options { cuts: vec![cut], ..Options::default() };
let layout = lay_out_detailed(&net, &options).unwrap();
assert_eq!(layout.station_of, [Some(0), Some(2), None, Some(1)]);
assert_eq!(layout.line_of, [1, 0]);
let hub = &layout.map.stations[layout.station_of[0].unwrap()];
assert_eq!(hub.id, "h");
assert_eq!(hub.lines, [0, 1]);
assert_eq!(layout.map.continuations.len(), 1);
let arrow = &layout.map.continuations[0];
assert_eq!(arrow.line, layout.line_of[1]);
assert_eq!(arrow.station, hub.id);
assert_eq!(arrow.toward, "p");
assert_eq!(arrow.text, "往 Pier");

// A cut must point toward an actual terminus of the selected line.
options.cuts[0].toward = "s".into();
assert!(matches!(lay_out_detailed(&net, &options),
    Err(LayoutError::Input(Error::InvalidCut(bad))) if bad == options.cuts[0]));
```

## Follow a service through a crossing

[`order::count_crossings`] counts pairs of lines crossing as they separate
at the end of shared track. A geographic crossing can occur even on a
single line. Here two branches cross without a stop. [`graph::Graph::straight_on`]
uses the original directions to choose the outgoing **edge** on the same
line, even before routing.

```rust
use auto_metro_map::{graph, route, shape, Error, Network, Options};
use serde_json::json;

let net: Network = serde_json::from_value(json!({
    "name": "Cross",
    "stations": [
        {"id":"w", "name":"West",  "lon":-0.01, "lat": 0.00},
        {"id":"e", "name":"East",  "lon": 0.01, "lat": 0.00},
        {"id":"n", "name":"North", "lon": 0.00, "lat": 0.01},
        {"id":"s", "name":"South", "lon": 0.00, "lat":-0.01}
    ],
    "lines": [
        {"id":"X", "name":"Cross", "color":"#206090", "paths":[["w","e"],["n","s"]]}
    ]
})).unwrap();
let graph = graph::build(&net).unwrap();
assert_eq!((graph.nodes.len(), graph.edges.len()), (5, 4));
let crossing = graph.nodes.iter().position(|node| node.station.is_none()).unwrap();
assert!(graph.nodes[crossing].lines.is_empty()); // No stopping services
let west = graph.node_of[0].unwrap();
let east = graph.node_of[1].unwrap();
let incoming = graph.edges.iter().position(|e| e.ends.contains(&west)).unwrap();
let line = 0; // X in net.lines
let outgoing = graph.straight_on(crossing, incoming, line).unwrap();
assert!(graph.edges[outgoing].ends.contains(&east));
assert_eq!(graph.straight_on(crossing, outgoing, line), Some(incoming));
assert_eq!(graph.straight_on(crossing, incoming, 1), None); // X is the only line
assert_eq!(graph.straight_on(west, incoming, line), None);

let options = Options::default();
let targets = shape::plan(&graph, &options);
let stations_only = &targets[..net.stations.len()];
assert_eq!(route::lay_out(&graph, stations_only, &options).unwrap_err(), Error::NoLayout);
let routed = route::lay_out(&graph, &targets, &options).unwrap();
assert_eq!(routed.at.len(), 5);
assert!(routed.paths[outgoing].contains(&routed.at[crossing]));
```

## Tell an input error from a rejected drawing

Call [`validate()`] separately for up to [`MAX_VALIDATION_ERRORS`] diagnostics
with zero-based field paths in the original input. Layout checks the options
and builds the graph independently. [`LayoutError::Input`] preserves errors
from those steps. [`LayoutError::Invalid`] carries the rejected drawing’s
quality report. [`lay_out`] returns [`Error::NoLayout`] in that case.

```rust
use auto_metro_map::{graph, lay_out, lay_out_detailed, validate, Error, LayoutError, Network, Options};
use serde_json::json;

let mut net: Network = serde_json::from_value(json!({
    "name": "Shuttle",
    "stations": [
        {"id":"a", "name":"Arch", "lon":0.00, "lat":0.00},
        {"id":"b", "name":"Barn", "lon":0.01, "lat":0.00},
        {"id":"c", "name":"Cove", "lon":0.02, "lat":0.00}
    ],
    "lines": [
        {"id":"S", "name":"Shuttle", "color":"#206090", "paths":[["a","b","x"]]}
    ]
})).unwrap();
let options = Options::default();
let errors = validate(&net);
assert_eq!((errors[0].code, errors[0].path.as_str()), ("unknown", "lines[0].paths[0][2]"));
let unknown = Error::UnknownStation { line: "S".into(), station: "x".into() };
assert_eq!(graph::build(&net).unwrap_err(), unknown);
assert_eq!(lay_out(&net, &options).unwrap_err(), unknown);
assert!(matches!(lay_out_detailed(&net, &options), Err(LayoutError::Input(e)) if e == unknown));

// Removing x leaves Cove without service. The graph can still be built.
net.lines[0].paths[0].pop();
let errors = validate(&net);
assert_eq!((errors[0].code, errors[0].path.as_str()), ("orphan", "stations[2].id"));
assert_eq!(graph::build(&net).unwrap().node_of[2], None);
let error = lay_out_detailed(&net, &options).unwrap_err();
let LayoutError::Invalid(report) = error else { panic!("expected a rejected drawing") };
assert_eq!(report.missing_stations, 1);
assert!(report.hard_violations > 0);
assert_eq!(lay_out(&net, &options).unwrap_err(), Error::NoLayout);
```
