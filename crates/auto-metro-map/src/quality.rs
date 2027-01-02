//! Independent checks on the finished geometry. Distances are in grid cells.
//!
//! Use [`measure_network`] for comparisons. The original [`measure`] entry point
//! cannot recover station IDs or service paths from a graph alone.
//! Collisions count distinct object pairs, so inserting a vertex or wrapping
//! a name does not multiply a penalty. Crossings count distinct locations.
//!
//! A misleading name costs the same 1,000 points as any other hard fault.
//! Of the 22 points for bends, reserve 4 for
//! bends at transfers, where several routes compete for the reader's eye.
//! Of the 5 points for text orientation, keep 3 for horizontal text and
//! spend 2 on consistency. Even a row of horizontal names can switch sides.
//! Additional diagnostics leave the soft score and its historical spacing
//! quantiles unchanged. A non-crossing contact is a hard fault in its own
//! right, so it cannot also contribute to the false crossing count.

use crate::{
    graph::Graph,
    math,
    model::{Anchor, Label, Map, Network, Options, Point},
    text,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

mod paper;
mod rings;

pub use rings::RingShape;

pub use paper::{measure_paper, PaperMetrics};
pub(crate) use paper::{median, Centre};

const EPS: f64 = 1e-8;
const MARKER: f64 = 0.2;
const LINE_WIDTH: f64 = 0.16;

fn unit_symmetry() -> f64 {
    1.
}

fn zero(value: &usize) -> bool {
    *value == 0
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Report {
    #[serde(default, skip_serializing_if = "zero")]
    pub split_stations: usize,
    /// Physical station ID to number of markers, only for split stations.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub station_markers: BTreeMap<String, usize>,
    #[serde(default, skip_serializing_if = "zero")]
    pub invalid_station_groups: usize,
    #[serde(default, skip_serializing_if = "zero")]
    pub connector_hits: usize,
    #[serde(default, skip_serializing_if = "zero")]
    pub long_connectors: usize,
    pub stations: usize,
    /// Physical station pairs. Repeated services and shared track count once.
    pub hops: usize,
    pub missing_stations: usize,
    /// Occurrences after the first one for a known station.
    #[serde(default)]
    pub duplicate_stations: usize,
    /// Station IDs outside the reference network.
    #[serde(default)]
    pub extra_stations: usize,
    /// Markers with missing, repeated, invalid or spurious stopping lines.
    #[serde(default)]
    pub wrong_station_lines: usize,
    /// Labels that do not spell a name of their station.
    #[serde(default)]
    pub wrong_labels: usize,
    /// Expected station pairs missing at least one service.
    pub missing_hops: usize,
    /// Unmatched or duplicate courses, including extra services on a course.
    pub extra_hops: usize,
    pub off_axis_segments: usize,
    pub station_hits: usize,
    pub track_overlaps: usize,
    pub false_crossings: usize,
    /// Through crossings between an added service and a different service.
    #[serde(default)]
    pub added_crossings: usize,
    /// Unrelated courses meet but do not pass through one another.
    #[serde(default)]
    pub touching_corners: usize,
    pub label_track_overlaps: usize,
    pub label_marker_overlaps: usize,
    pub label_label_overlaps: usize,
    /// Count a nonblank name once if a different station centre is closer
    /// to any row than the owner is to its closest row (ties within 1e-8
    /// cells are allowed), or if a station marker or another track
    /// centreline intervenes between the owner marker and that nearest row.
    #[serde(default)]
    pub ambiguous_labels: usize,
    /// A continuation arrow whose tail does not clearly belong to its station.
    #[serde(default)]
    pub ambiguous_continuations: usize,
    /// Interior angles below 90 degrees, including reversals.
    pub acute_angles: usize,
    pub wrong_station_order: usize,
    pub hard_violations: usize,
    /// Fraction of the drawn length on one of the eight allowed bearings.
    pub on_axis: f64,
    pub bends: usize,
    /// Bends with a straight arm shorter than half a cell, counted once per corner.
    #[serde(default)]
    pub short_bends: usize,
    /// Pairs of bends restoring the original heading within three cells
    /// along the track. Count a shared middle stretch once.
    #[serde(default)]
    pub kinks: usize,
    /// Independent cycles in the drawn walking links.
    #[serde(default)]
    pub walk_triangles: usize,
    /// Common length in cells where parallel track centrelines are less
    /// than one cell apart but their strokes do not touch.
    #[serde(default)]
    pub near_parallel: f64,
    /// Subset of bends made by stopping services at transfer stations.
    #[serde(default)]
    pub bends_at_interchanges: usize,
    /// Change of heading, complementary to the interior angle.
    pub bends_over_90: usize,
    /// Length relative to the shortest eight-directional route, at least 1.
    pub worst_detour: f64,
    pub detours_over_1_5: usize,
    /// P90 / P10 of station-to-station course lengths.
    pub spacing: f64,
    /// Median of each line's longest / shortest stop interval, weighting
    /// lines equally and pooling the services of each line.
    #[serde(default)]
    pub spacing_median: f64,
    /// Largest of the per-line ratios used for the median.
    #[serde(default)]
    pub spacing_worst: f64,
    /// Fraction of a 160 by 160 grid over the drawing bounds farther than
    /// two cells from tracks, station markers, text or walking links.
    #[serde(default)]
    pub empty: f64,
    /// Sum of station name box areas divided by the rendered SVG viewBox area.
    #[serde(default)]
    pub label_fill: f64,
    /// Smallest gap between horizontal name rows, in units of the larger
    /// adjacent character (an M for Latin text).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minimum_name_gap: Option<f64>,
    /// Pairs of names on one baseline leaving less than a character of white.
    #[serde(default)]
    pub crowded_name_pairs: usize,
    /// Largest error from the geographic bearing of a folded terminus.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maximum_fold_angle: Option<f64>,
    #[serde(default)]
    pub folded_termini: usize,
    #[serde(default)]
    pub wrong_fold_directions: usize,
    /// Distinct placed stations with at least one nonblank name.
    pub labelled: usize,
    /// Unlabelled interchanges and service termini, counted once per station.
    #[serde(default)]
    pub missing_important_names: usize,
    #[serde(default)]
    pub missing_ordinary_names: usize,
    /// Oblique names at stations with only vertical track.
    #[serde(default)]
    pub slanted_on_vertical: usize,
    /// Opposite sides of a straight stretch, including services running
    /// straight through an interchange. A change in angle alone is ignored.
    #[serde(default)]
    pub side_switches: usize,
    pub horizontal_ratio: f64,
    /// Adjacent ordinary stops on a straight line whose names change side
    /// or baseline orientation modulo 180°. A simultaneous change counts once.
    #[serde(default)]
    pub label_flips: usize,
    /// Mean absolute bearing error between consecutive transfers, in degrees.
    pub direction_error: f64,
    /// Mean corner error in degrees plus 22.5 times the sum of the mean
    /// relative deviations of side lengths and stop intervals. Average
    /// complete rings equally. Zero when there are no complete rings.
    pub ring_error: f64,
    /// Lowest filled-area intersection over union under either axial
    /// reflection of any complete ring. One for a map without rings.
    #[serde(default = "unit_symmetry")]
    pub ring_symmetry: f64,
    /// Largest centre separation in units of the narrower ring's width.
    /// Zero with fewer than two rings. Neither diagnostic changes the score.
    #[serde(default)]
    pub ring_centres: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ring_shapes: Vec<RingShape>,
    /// Pairwise swaps on shared track and where services join or split.
    pub parallel_crossings: usize,
    /// Inverted pairs within an unchanged bundle at unmarked crossings.
    #[serde(default)]
    pub between_station_swaps: usize,
    /// Inverted pairs continuing together through a station, excluding forks.
    #[serde(default)]
    pub station_swaps: usize,
    /// Higher is better. A perfect drawing scores 100.
    pub score: f64,
    /// Page diagnostics, present on a layout requested with a paper ratio.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paper: Option<PaperMetrics>,
}

// Following a route matters most, then recognizing
// rings and spacing. A change of lane is less disruptive than a lost name.
// Each hard fault outweighs even the entire soft budget on a large network.
const HARD: f64 = 1000.0;
const BENDS: f64 = 18.0;
const TRANSFER_BENDS: f64 = 4.0;
const DETOUR_MAX: f64 = 6.0;
const DETOUR_COUNT: f64 = 6.0;
const RING: f64 = 15.0;
const SPACING: f64 = 14.0;
const DIRECTION: f64 = 12.0;
const MISSING_NAMES: f64 = 10.0;
const TILTED_NAMES: f64 = 3.0;
const LABEL_FLIPS: f64 = 2.0;
const LANE_CHANGES: f64 = 4.0;

impl Report {
    /// Use the same list for scoring and per-failure diagnostics.
    pub fn hard_errors(&self) -> impl Iterator<Item = (&'static str, usize)> {
        [
            ("invalid_station_groups", self.invalid_station_groups),
            ("connector_hits", self.connector_hits),
            ("long_connectors", self.long_connectors),
            ("missing_stations", self.missing_stations),
            ("duplicate_stations", self.duplicate_stations),
            ("extra_stations", self.extra_stations),
            ("wrong_station_lines", self.wrong_station_lines),
            ("wrong_labels", self.wrong_labels),
            ("missing_hops", self.missing_hops),
            ("extra_hops", self.extra_hops),
            ("off_axis_segments", self.off_axis_segments),
            ("station_hits", self.station_hits),
            ("track_overlaps", self.track_overlaps),
            ("false_crossings", self.false_crossings),
            ("touching_corners", self.touching_corners),
            ("label_track_overlaps", self.label_track_overlaps),
            ("label_marker_overlaps", self.label_marker_overlaps),
            ("label_label_overlaps", self.label_label_overlaps),
            ("ambiguous_labels", self.ambiguous_labels),
            ("ambiguous_continuations", self.ambiguous_continuations),
            ("acute_angles", self.acute_angles),
            ("wrong_station_order", self.wrong_station_order),
        ]
        .into_iter()
        .filter(|&(_, n)| n != 0)
    }

    fn finish(&mut self) {
        self.hard_violations = self.hard_errors().map(|(_, count)| count).sum();
        let per_hop = |count: usize| count as f64 / self.hops.max(1) as f64;
        // x/(1+x) keeps even large counts comparable without a flat cutoff.
        let cost = |x: f64| 1.0 - 1.0 / (1.0 + x.max(0.0));
        let coverage = self.labelled as f64 / self.stations.max(1) as f64;
        let missing = self.stations.saturating_sub(self.labelled) as f64 / self.stations.max(1) as f64;
        self.score = 100.0
            - HARD * self.hard_violations as f64
            - BENDS * cost(per_hop(self.bends))
            - TRANSFER_BENDS * cost(per_hop(self.bends_at_interchanges))
            - DETOUR_MAX * cost(self.worst_detour - 1.0)
            - DETOUR_COUNT * cost(per_hop(self.detours_over_1_5))
            - RING * cost(self.ring_error / 45.0)
            - SPACING * cost(self.spacing - 1.0)
            - DIRECTION * self.direction_error / 180.0
            - MISSING_NAMES * missing
            - TILTED_NAMES * coverage * (1.0 - self.horizontal_ratio)
            - LABEL_FLIPS * cost(per_hop(self.label_flips))
            - LANE_CHANGES * cost(per_hop(self.parallel_crossings));
    }
}

/// Compatibility entry point. Assumes station order from Map::assemble and
/// line indices from the graph. Branch continuations require the network.
pub fn measure(graph: &Graph, map: &Map) -> Report {
    measure_page(None, graph, map, Options::default().text_size, &Lines::new())
}

/// Supply the graph of this network for a normal measurement. Older preview
/// callers supply the original graph and append both stops and services to
/// the network. Only appended lines serving those new stops can qualify.
pub fn measure_network(network: &Network, graph: &Graph, map: &Map) -> Report {
    let base = graph.node_of.len();
    let mut added = Lines::new();
    if base > 0 && base < network.stations.len() {
        let last = graph.nodes.iter().flat_map(|n| &n.lines).chain(graph.edges.iter().flat_map(|e| &e.lines)).max();
        if let Some(&last) = last {
            let new_stops: BTreeSet<_> = network.stations[base..].iter().map(|s| &s.id).collect();
            for (i, line) in network.lines.iter().enumerate() {
                if i > last && line.paths.iter().flatten().any(|s| new_stops.contains(s)) {
                    added.insert(i);
                }
            }
        }
    }
    measure_page(Some(network), graph, map, Options::default().text_size, &added)
}

/// The caller supplies the IDs of services without a geographic route.
/// Include their paths and stops in the network, even for a preview that
/// connects only existing stations. An empty slice checks the full map.
pub fn measure_preview(network: &Network, graph: &Graph, map: &Map, text_size: f64, added_ids: &[&str]) -> Report {
    let added = network.lines.iter().enumerate().filter_map(|(i, l)| added_ids.contains(&l.id.as_str()).then_some(i)).collect();
    measure_page(Some(network), graph, map, text_size, &added)
}

/// Apply the chosen base text size and the multipliers stored with labels.
pub fn measure_with_text_size(network: &Network, graph: &Graph, map: &Map, text_size: f64) -> Report {
    measure_page(Some(network), graph, map, text_size, &Lines::new())
}

// Intermediate candidates only need the geometric checks. Paper and the
// final layout already have the renderer's page measurement.
pub(crate) fn measure_geometry(network: &Network, graph: &Graph, map: &Map, text_size: f64) -> Report {
    evaluate(Some(network), graph, map, text_size, &Lines::new())
}

fn measure_page(network: Option<&Network>, graph: &Graph, map: &Map, text_size: f64, added: &Lines) -> Report {
    let mut report = evaluate(network, graph, map, text_size, added);
    let target = map.aspect.map(|fit| fit.target);
    report.label_fill = crate::svg::page_details(map, text_size, target).label_fill(target);
    report.empty = measure_empty(map, text_size);
    crate::space::rows::measure(&map.labels, text_size, &mut report);
    if let Some(network) = network {
        crate::space::fold::measure(network, graph, map, &mut report);
    }
    report
}

type Pair = [usize; 2];
type Lines = BTreeSet<usize>;

fn pair(a: usize, b: usize) -> Pair {
    [a.min(b), a.max(b)]
}

// A single line can run both local and express trains. Keep each path's
// stopping pattern even when both services use the same physical course.
struct Service {
    line: usize,
    path: Vec<usize>,
    calls: BTreeSet<usize>,
}

#[derive(Default)]
struct Reference<'a> {
    network: Option<&'a Network>,
    ids: BTreeMap<&'a str, usize>,
    real: BTreeMap<usize, Point>,
    stops: BTreeMap<usize, Lines>,
    hops: BTreeMap<Pair, Lines>,
    // Middle station, then the two neighbours in either travel direction.
    turns: BTreeMap<(usize, Pair), Lines>,
    transfers: BTreeSet<Pair>,
    interchanges: BTreeSet<usize>,
    paths: Vec<Service>,
    rings: BTreeSet<(usize, Vec<usize>)>,
    crossings: BTreeSet<(Pair, Pair)>,
}

impl<'a> Reference<'a> {
    fn new(network: Option<&'a Network>, graph: &Graph, map: &'a Map) -> Self {
        let mut r = Self { network, ..Self::default() };
        for n in &graph.nodes {
            if let Some(i) = n.station {
                r.real.insert(i, n.at);
            }
        }
        if let Some(net) = network {
            // Read service membership independently of graph edges and map order.
            for (i, s) in net.stations.iter().enumerate() {
                r.ids.insert(&s.id, i);
                r.stops.entry(i).or_default();
            }
            let mut paths = Vec::new();
            for (line, service) in net.lines.iter().enumerate() {
                // An unknown ID breaks a path. Skipping over it would invent
                // a direct service between the two adjacent known stops.
                for path in service.paths.iter().flat_map(|p| p.split(|s| !r.ids.contains_key(s.as_str()))) {
                    let mut ids: Vec<_> = path.iter().filter_map(|s| r.ids.get(s.as_str()).copied()).collect();
                    ids.dedup();
                    for &i in &ids {
                        r.stops.entry(i).or_default().insert(line);
                    }
                    paths.push((line, ids));
                }
            }
            r.interchanges.extend(net.links.iter().flatten().filter_map(|id| r.ids.get(id.as_str()).copied()));
            r.mark_interchanges();
            let neighbours = neighbours(graph);
            for (line, calls) in paths {
                let path = Self::with_passed_stations(&neighbours, line, &calls);
                for w in path.windows(2) {
                    r.hops.entry(pair(w[0], w[1])).or_default().insert(line);
                }
                r.add_path(line, path, calls.into_iter().collect());
            }
        } else {
            let mut stations = map.stations.iter();
            for n in &graph.nodes {
                if let Some(i) = n.station {
                    r.stops.entry(i).or_default().extend(&n.lines);
                    if let Some(s) = stations.next() {
                        r.ids.entry(&s.id).or_insert(i);
                    }
                }
            }
        }
        if network.is_none() || graph.nodes.iter().any(|n| n.station.is_none()) {
            r.graph_hops(graph, network.is_none());
        }
        if network.is_none() {
            r.interchanges.extend(graph.links.iter().flatten().filter_map(|&i| graph.nodes.get(i)?.station));
            r.mark_interchanges();
            r.infer_paths();
        }
        r
    }

    // A fast service may share the track of a stopping one. The stations it
    // runs through belong to its course, although it does not call there. A hop
    // the graph does not realize stays direct, and so counts as missing later.
    fn with_passed_stations(neighbours: &Neighbours, line: usize, path: &[usize]) -> Vec<usize> {
        let mut course: Vec<_> = path.first().copied().into_iter().collect();
        for w in path.windows(2) {
            let mut from = BTreeMap::from([(w[0], w[0])]);
            let mut queue = VecDeque::from([w[0]]);
            while let Some(s) = queue.pop_front().filter(|_| !from.contains_key(&w[1])) {
                for &next in neighbours.get(&(line, s)).into_iter().flatten() {
                    if (next == w[1] || !path.contains(&next)) && !from.contains_key(&next) {
                        from.insert(next, s);
                        queue.push_back(next);
                    }
                }
            }
            let mut passed = Vec::new();
            let mut s = *from.get(&w[1]).unwrap_or(&w[0]);
            while s != w[0] {
                passed.push(s);
                s = from[&s];
            }
            course.extend(passed.into_iter().rev());
            course.push(w[1]);
        }
        course
    }

    fn mark_interchanges(&mut self) {
        self.interchanges.extend(self.stops.iter().filter_map(|(&s, lines)| (lines.len() > 1).then_some(s)));
    }

    fn add_path(&mut self, line: usize, path: Vec<usize>, calls: BTreeSet<usize>) {
        let ring = path.len() >= 4 && path.first() == path.last();
        let mut transfers: Vec<_> = path.iter().copied().filter(|s| self.interchanges.contains(s)).collect();
        if ring {
            if let Some(&first) = transfers.first() {
                transfers.push(first);
            }
            // A service returning along its entry track ends at the
            // terminus. Joining its two ends would invent a reversal.
            if path[1] != path[path.len() - 2] {
                self.turns.entry((path[0], pair(path[path.len() - 2], path[1]))).or_default().insert(line);
            }
        }
        for w in transfers.windows(2) {
            if w[0] != w[1] {
                self.transfers.insert(pair(w[0], w[1]));
            }
        }
        for w in path.windows(3) {
            self.turns.entry((w[1], pair(w[0], w[2]))).or_default().insert(line);
        }
        // A service can enter a loop from a tail and leave it again. Keep
        // simple cycles only, excluding reversals and walks around two loops.
        let mut last = BTreeMap::new();
        let mut start = 0;
        for (end, &station) in path.iter().enumerate() {
            let Some(previous) = last.insert(station, end) else { continue };
            if previous >= start && end - previous >= 3 {
                // Both directions and all choices of first stop describe
                // the same ring. Start at the lowest station index.
                let mut cycle = path[previous..end].to_vec();
                if let Some((i, _)) = cycle.iter().enumerate().min_by_key(|(_, s)| *s) {
                    cycle.rotate_left(i);
                }
                if cycle[1] > cycle[cycle.len() - 1] {
                    cycle[1..].reverse();
                }
                cycle.push(cycle[0]);
                self.rings.insert((line, cycle));
                start = end;
            } else {
                start = start.max(previous + 1);
            }
        }
        self.paths.push(Service { line, path, calls });
    }

    // A crossing node divides a geographic hop, but has no station marker.
    // Follow the same service through it, stopping at the next actual station.
    fn graph_hops(&mut self, graph: &Graph, infer: bool) {
        let mut adj = BTreeMap::<(usize, usize), Vec<usize>>::new();
        for e in &graph.edges {
            let [a, b] = e.ends;
            if a >= graph.nodes.len() || b >= graph.nodes.len() {
                continue;
            }
            for &l in &e.lines {
                adj.entry((a, l)).or_default().push(b);
                adj.entry((b, l)).or_default().push(a);
            }
        }
        let mut via = BTreeMap::<usize, BTreeSet<Pair>>::new();
        for (&(start, l), next) in &adj {
            let Some(a) = graph.nodes.get(start).and_then(|n| n.station) else { continue };
            for &first in next {
                let (mut prev, mut cur) = (start, first);
                let mut visited = BTreeSet::new();
                while let Some(node) = graph.nodes.get(cur) {
                    if let Some(b) = node.station {
                        let hop = pair(a, b);
                        if infer {
                            self.hops.entry(hop).or_default().insert(l);
                        }
                        for v in visited {
                            via.entry(v).or_default().insert(hop);
                        }
                        break;
                    }
                    if !visited.insert(cur) {
                        break;
                    }
                    // A line can cross itself, so go on along the straightest track.
                    let ahead = sub(node.at, graph.nodes[prev].at);
                    let onward = adj[&(cur, l)].iter().filter(|&&n| n != prev);
                    let bend = |n: usize| turn(ahead, sub(graph.nodes[n].at, node.at)).abs();
                    let Some(&following) = onward.min_by(|&&a, &&b| bend(a).total_cmp(&bend(b))) else { break };
                    (prev, cur) = (cur, following);
                }
            }
        }
        for hops in via.values() {
            for &a in hops {
                for &b in hops.range(..a) {
                    self.crossings.insert((b, a));
                }
            }
        }
    }

    fn infer_paths(&mut self) {
        // With no path list, continue only where a service has a unique exit.
        let mut adj = BTreeMap::<(usize, usize), Vec<usize>>::new();
        let mut unused = BTreeSet::new();
        for (&[a, b], lines) in &self.hops {
            for &l in lines {
                adj.entry((l, a)).or_default().push(b);
                adj.entry((l, b)).or_default().push(a);
                unused.insert((l, [a, b]));
            }
        }
        for (&(l, start), next) in adj.iter().filter(|(_, v)| v.len() != 2).chain(adj.iter()) {
            for &first in next {
                if !unused.remove(&(l, pair(start, first))) {
                    continue;
                }
                let mut path = vec![start, first];
                let (mut a, mut b) = (start, first);
                while let Some(&[u, v]) = adj.get(&(l, b)).map(Vec::as_slice) {
                    let c = if a == u { v } else { u };
                    if !unused.remove(&(l, pair(b, c))) {
                        break;
                    }
                    path.push(c);
                    (a, b) = (b, c);
                }
                let calls = path.iter().copied().filter(|s| self.stops.get(s).is_some_and(|lines| lines.contains(&l))).collect();
                self.add_path(l, path, calls);
            }
        }
    }
}

type Neighbours = BTreeMap<(usize, usize), Vec<usize>>;

// The next stations along each line, as (line, station), looking through crossings.
fn neighbours(graph: &Graph) -> Neighbours {
    let mut r = Reference::default();
    r.graph_hops(graph, true);
    let mut neighbours = Neighbours::new();
    for (&[a, b], lines) in &r.hops {
        for &l in lines {
            neighbours.entry((l, a)).or_default().push(b);
            neighbours.entry((l, b)).or_default().push(a);
        }
    }
    neighbours
}

fn sub(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}
fn add(a: Point, b: Point) -> Point {
    [a[0] + b[0], a[1] + b[1]]
}
fn scale(a: Point, k: f64) -> Point {
    [a[0] * k, a[1] * k]
}
fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}
fn cross(a: Point, b: Point) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}
fn norm(a: Point) -> f64 {
    math::hypot(a[0], a[1])
}
fn near(a: Point, b: Point) -> bool {
    let [x, y] = sub(a, b);
    x.abs().max(y.abs()) <= 2. * EPS && math::hypot(x, y) <= EPS
}
fn valid(p: Point) -> bool {
    p.iter().all(|v| v.is_finite())
}
fn turn(a: Point, b: Point) -> f64 {
    math::atan2(cross(a, b), dot(a, b)).to_degrees()
}

#[derive(Clone, Copy)]
struct Segment(Point, Point);

impl Segment {
    fn bounds(self, margin: f64) -> Bounds {
        let low = std::array::from_fn(|i| self.0[i].min(self.1[i]) - margin);
        let high = std::array::from_fn(|i| self.0[i].max(self.1[i]) + margin);
        Bounds { low, high }
    }
    fn vector(self) -> Point {
        sub(self.1, self.0)
    }
    fn distance(self, p: Point) -> f64 {
        let d = self.vector();
        let u = sub(p, self.0);
        let t = (dot(d, u) / dot(d, d)).clamp(0.0, 1.0);
        norm(sub(u, scale(d, t)))
    }
    fn contact(self, other: Self, width: f64) -> Contact {
        let (a, b) = (self.vector(), other.vector());
        let d = sub(other.0, self.0);
        let det = cross(a, b);
        let (la, lb) = (norm(a), norm(b));
        if det.abs() <= EPS * la * lb {
            // Parallel ink overlaps only along a positive common interval.
            // Two segments joined end to end are not an overlap.
            let u = scale(a, 1.0 / la);
            let (x, y) = (dot(u, d), dot(u, sub(other.1, self.0)));
            if x.min(y).max(0.0) + EPS < x.max(y).min(la) && cross(u, d).abs() < width.max(EPS) {
                return Contact::Overlap;
            }
        } else {
            let (t, s) = (cross(d, b) / det, cross(d, a) / det);
            if (-EPS..=1.0 + EPS).contains(&t) && (-EPS..=1.0 + EPS).contains(&s) {
                return Contact::Point(add(self.0, scale(a, t)));
            }
        }
        Contact::None
    }
}

pub(crate) enum Contact {
    None,
    Overlap,
    Point(Point),
}

/// Centreline contact, without a stroke width. Collinear endpoint touches
/// are handled by the caller since they do not overlap any ink.
pub(crate) fn track_contact([a, b]: [Point; 2], [c, d]: [Point; 2]) -> Contact {
    Segment(a, b).contact(Segment(c, d), 0.)
}

pub(crate) fn track_gap([a, b]: [Point; 2], [u, v]: [Point; 2]) -> f64 {
    let (a, b) = (Segment(a, b), Segment(u, v));
    if matches!(a.contact(b, EPS), Contact::None) {
        a.distance(b.0).min(a.distance(b.1)).min(b.distance(a.0)).min(b.distance(a.1))
    } else {
        0.
    }
}

#[derive(Clone, Copy)]
struct Bounds {
    low: Point,
    high: Point,
}

impl Bounds {
    fn intersects(self, other: Self) -> bool {
        (0..2).all(|i| self.low[i] <= other.high[i] && other.low[i] <= self.high[i])
    }
}

struct Run {
    added: bool,
    points: Vec<Point>,
    ends: [Option<usize>; 2],
    // Both orders face in the direction of travel along points.
    first: Vec<usize>,
    last: Vec<usize>,
}

impl Run {
    fn hop(&self) -> Option<Pair> {
        Some(pair(self.ends[0]?, self.ends[1]?))
    }
    fn radius(&self) -> f64 {
        self.first.len() as f64 * LINE_WIDTH / 2.0
    }
    fn reverse(&mut self) {
        self.points.reverse();
        self.ends.reverse();
        std::mem::swap(&mut self.first, &mut self.last);
        self.first.reverse();
        self.last.reverse();
    }
    fn endpoint(&self, station: usize) -> Point {
        if self.ends[0] == Some(station) {
            self.points[0]
        } else {
            *self.points.last().unwrap()
        }
    }
    fn outgoing(&self, station: usize) -> Point {
        let p = &self.points;
        if self.ends[0] == Some(station) {
            sub(p[1], p[0])
        } else {
            sub(p[p.len() - 2], p[p.len() - 1])
        }
    }
    fn order(&self, station: usize) -> Vec<usize> {
        if self.ends[0] == Some(station) {
            self.first.clone()
        } else {
            self.last.iter().rev().copied().collect()
        }
    }
}

fn inversions(a: &[usize], b: &[usize], lines: &Lines) -> usize {
    if lines.len() < 2 || a.len() < 2 || b.len() < 2 {
        return 0;
    }
    let positions: BTreeMap<_, _> = b.iter().enumerate().map(|(i, l)| (l, i)).collect();
    let common: Vec<_> = a.iter().filter(|l| lines.contains(l)).filter_map(|l| positions.get(l).copied()).collect();
    common.iter().enumerate().map(|(i, x)| common[..i].iter().filter(|&y| y > x).count()).sum()
}

// Resolve both stop lists and track bundles through the same line table.
// An invalid index must never alias an existing service.
fn line_indices(network: Option<&Network>, map: &Map) -> Vec<usize> {
    let Some(net) = network else { return (0..map.lines.len()).collect() };
    let lines: BTreeMap<_, _> = net.lines.iter().enumerate().map(|(i, l)| (&l.id, i)).collect();
    map.lines.iter().map(|l| lines.get(&l.id).copied().unwrap_or(usize::MAX)).collect()
}

fn runs(map: &Map, lines: &[usize], added: &Lines, mut markers: Vec<(usize, Point)>, report: &mut Report) -> Vec<Run> {
    // Several positions may now identify the same physical stop. Look up
    // only the column under the endpoint, keeping the old lowest-index tie.
    markers.sort_unstable_by(|a, b| a.1[0].total_cmp(&b.1[0]));
    let lookup = |p: Point| {
        let start = markers.partition_point(|&(_, at)| at[0] - p[0] < -EPS);
        markers[start..]
            .iter()
            .take_while(|&&(_, at)| at[0] - p[0] <= EPS)
            .filter_map(|&(id, at)| near(p, at).then_some(id))
            .min()
    };
    let mut runs = Vec::new();
    for t in &map.tracks {
        let mut points = t.points.clone();
        points.dedup_by(|a, b| near(*a, *b));
        if points.len() < 2 || !points.iter().copied().all(valid) || t.lines.is_empty() {
            report.extra_hops += 1;
            continue;
        }
        let ends = [lookup(points[0]), lookup(points[points.len() - 1])];
        let first: Vec<_> = t.lines.iter().map(|&i| lines.get(i).copied().unwrap_or(usize::MAX)).collect();
        // A shared bundle carrying any original service is still original track.
        let added = first.iter().all(|i| added.contains(i));
        runs.push(Run { added, points, ends, last: first.clone(), first });
    }

    // Rejoin pieces at unmarked crossings. A line can cross itself there, so
    // among the pieces with the same lines the straightest one carries on.
    let mut joined = Vec::new();
    while let Some(mut run) = runs.pop() {
        if run.ends.iter().all(Option::is_some) {
            joined.push(run);
            continue;
        }
        let set: Lines = run.first.iter().copied().collect();
        for _ in 0..2 {
            while run.ends[1].is_none() {
                let [.., before, at] = run.points[..] else { break };
                let onward = |p: Point| turn(sub(at, before), sub(p, at)).abs();
                let matches = runs.iter().enumerate().filter_map(|(i, t)| {
                    let n = t.points.len();
                    let (reverse, next) = if near(at, t.points[0]) {
                        (false, t.points[1])
                    } else if near(at, t.points[n - 1]) {
                        (true, t.points[n - 2])
                    } else {
                        return None;
                    };
                    (t.first.iter().copied().collect::<Lines>() == set).then(|| (i, reverse, onward(next)))
                });
                let Some((i, reverse, _)) = matches.min_by(|a, b| a.2.total_cmp(&b.2)) else { break };
                let mut next = runs.swap_remove(i);
                if reverse {
                    next.reverse()
                }
                let swaps = inversions(&run.last, &next.first, &set);
                report.between_station_swaps += swaps;
                report.parallel_crossings += swaps;
                run.points.extend(next.points.into_iter().skip(1));
                run.added &= next.added;
                run.last = next.last;
                run.ends[1] = next.ends[1];
            }
            run.reverse();
        }
        joined.push(run);
    }
    joined
}

// Check the declaration independently of the layout graph. In particular a
// forged group cannot explain a duplicated low-degree station or a lost arm.
fn check_groups(
    map: &Map,
    discs: &[(Point, f64)],
    graph: &Graph,
    reference: &Reference,
    lines: &[usize],
    report: &mut Report,
) -> BTreeSet<usize> {
    let mut secondary = BTreeSet::new();
    let mut connectors = Vec::new();
    for group in &map.station_groups {
        let Some(first) = group.first().and_then(|&i| map.stations.get(i)) else {
            report.invalid_station_groups += 1;
            continue;
        };
        let Some(&id) = reference.ids.get(first.id.as_str()) else {
            report.invalid_station_groups += 1;
            continue;
        };
        let degree = graph.edges.iter().flat_map(|e| e.ends).filter(|&v| graph.nodes[v].station == Some(id)).count();
        if degree <= 8
            || group.len() != (degree - 2).div_ceil(6)
            || report.station_markers.insert(first.id.clone(), group.len()).is_some()
        {
            report.invalid_station_groups += 1;
            continue;
        }
        let labels = map.labels.iter().filter(|l| l.station == first.id && l.text.iter().any(|s| !s.trim().is_empty())).count();
        if labels > 1 || labels == 0 && reference.network.is_some_and(|net| !net.stations[id].name.trim().is_empty()) {
            report.wrong_labels += 1;
        }
        let mut calls = Lines::new();
        let mut primary_only = Lines::new();
        for (j, &index) in group.iter().enumerate() {
            let Some(stop) = map.stations.get(index) else {
                report.invalid_station_groups += 1;
                continue;
            };
            let incident = map
                .tracks
                .iter()
                .filter(|t| [t.points.first(), t.points.last()].into_iter().flatten().any(|&p| near(p, stop.at)));
            let ports = incident.clone().count() + usize::from(j > 0) + usize::from(j + 1 < group.len());
            if stop.id != first.id
                || !valid(stop.at)
                || !(2..=8).contains(&ports)
                || j > 0 && (index <= group[0] || !secondary.insert(index))
            {
                report.invalid_station_groups += 1;
            }
            let present: Lines = stop.lines.iter().filter_map(|&i| lines.get(i).copied()).collect();
            let serving: Lines = incident
                .flat_map(|t| &t.lines)
                .filter_map(|&i| lines.get(i).copied())
                .filter(|l| reference.stops[&id].contains(l))
                .collect();
            // A service with no incident rail (a one-stop path) lives on
            // the primary marker. No other marker may claim such a service.
            if j == 0 {
                primary_only.extend(present.difference(&serving).copied());
            }
            if present.len() != stop.lines.len()
                || !serving.is_subset(&present)
                || j > 0 && (present != serving || !serving.is_disjoint(&primary_only))
            {
                report.wrong_station_lines += 1;
            }
            calls.extend(present);
        }
        if reference.stops[&id] != calls {
            report.wrong_station_lines += 1;
        }
        for &ends in group.array_windows() {
            let [a, b] = ends;
            let (Some(u), Some(v)) = (map.stations.get(a), map.stations.get(b)) else { continue };
            let link = Segment(u.at, v.at);
            let length = norm(link.vector());
            report.long_connectors += usize::from(length > 1.5 + EPS);
            if length < 0.4 - EPS || map.links.iter().filter(|&&[i, j]| pair(i, j) == pair(a, b)).count() != 1 {
                report.invalid_station_groups += 1;
            }
            let blocked = discs.iter().enumerate().any(|(i, &(p, r))| !ends.contains(&i) && link.distance(p) < r + 0.05)
                || map.tracks.iter().any(|track| {
                    track.points.array_windows().any(|&[p, q]| {
                        let width = 0.05 + LINE_WIDTH * track.lines.len() as f64 / 2.;
                        match link.contact(Segment(p, q), width) {
                            Contact::Overlap => true,
                            Contact::Point(x) => {
                                // The track and connector may share their endpoint,
                                // but must diverge before the two outlines merge.
                                let Some(end) =
                                    [u.at, v.at].into_iter().find(|&end| near(end, x) && (near(end, p) || near(end, q)))
                                else {
                                    return true;
                                };
                                let rail = sub(if near(end, p) { q } else { p }, end);
                                let arm = sub(if near(end, u.at) { v.at } else { u.at }, end);
                                dot(arm, rail) > 0. && cross(arm, rail).abs() < 0.25 * length * norm(rail)
                            }
                            Contact::None => false,
                        }
                    })
                })
                || connectors.iter().any(|&other| match link.contact(other, 0.1) {
                    Contact::Overlap => true,
                    Contact::Point(x) => !near(x, u.at) && !near(x, v.at),
                    Contact::None => false,
                });
            report.connector_hits += usize::from(blocked);
            connectors.push(link);
        }
    }
    report.split_stations = report.station_markers.len();
    secondary
}

// Keep the original grid clearance for the two older styles. Schematic
// audits compare the editable station positions and rows in grid space.
// The painter separately checks their final offsets on rounded strands.
fn station_discs(map: &Map, fallback: f64) -> Vec<(Point, f64)> {
    if map.style == crate::Style::Schematic {
        crate::svg::StationInk::grid_discs(map)
    } else {
        map.stations.iter().map(|s| (s.at, fallback)).collect()
    }
}

fn evaluate(network: Option<&Network>, graph: &Graph, map: &Map, text_size: f64, added: &Lines) -> Report {
    // Resolve platforms after identifying preview lines. Collapsing stops
    // first would hide the boundary between original and appended stations.
    let physical = network.and_then(|net| graph.physical_stops(net));
    let (network, graph) = match &physical {
        Some((net, graph)) => (Some(net), graph),
        None => (network, graph),
    };
    let r = Reference::new(network, graph, map);
    let lines = line_indices(network, map);
    let mut report = Report { stations: r.stops.len(), hops: r.hops.len(), ..Report::default() };
    let mut seen = BTreeSet::new();
    let mut placed = BTreeMap::new();
    let mut discs = station_discs(map, MARKER * map.pen_scale());
    let secondary = check_groups(map, &discs, graph, &r, &lines, &mut report);
    for (i, s) in map.stations.iter().enumerate() {
        if secondary.contains(&i) {
            continue;
        }
        let Some(&id) = r.ids.get(s.id.as_str()) else {
            report.extra_stations += 1;
            continue;
        };
        report.duplicate_stations += usize::from(!seen.insert(id));
        let stops: Lines = s.lines.iter().filter_map(|&i| lines.get(i).copied()).collect();
        if !report.station_markers.contains_key(&s.id)
            && (stops.len() != s.lines.len() || stops.contains(&usize::MAX) || r.stops.get(&id) != Some(&stops))
        {
            report.wrong_station_lines += 1;
        }
        if valid(s.at) {
            placed.entry(id).or_insert(s.at);
        }
    }
    report.missing_stations = r.stops.len().saturating_sub(placed.len());
    let mut markers: Vec<_> = placed.iter().map(|(&id, &at)| (id, at)).collect();
    for i in secondary {
        let s = &map.stations[i];
        if let Some(&id) = r.ids.get(s.id.as_str()).filter(|_| valid(s.at)) {
            markers.push((id, s.at));
        }
    }
    let runs = runs(map, &lines, added, markers, &mut report);
    let mut candidates = BTreeMap::<Pair, Vec<&Run>>::new();
    for run in &runs {
        let Some(hop) = run.hop().filter(|h| r.hops.contains_key(h)) else {
            report.extra_hops += 1;
            continue;
        };
        candidates.entry(hop).or_default().push(run);
    }
    let mut by_hop = BTreeMap::new();
    for (&hop, expected) in &r.hops {
        let Some(courses) = candidates.get(&hop) else {
            report.missing_hops += 1;
            continue;
        };
        // Match the best course first. A spurious duplicate must not turn
        // the correct course into a second error just because it came last.
        let mut present = Lines::new();
        let mut best = None;
        for &course in courses {
            let lines: Lines = course.first.iter().copied().collect();
            present.extend(&lines);
            let surplus = lines.len() != course.first.len() || !lines.is_subset(expected);
            let rank = (surplus, expected.difference(&lines).count());
            if best.is_none_or(|old| rank < old) {
                best = Some(rank);
                by_hop.insert(hop, course);
            }
        }
        report.missing_hops += usize::from(!expected.is_subset(&present));
        report.extra_hops += courses.len() - usize::from(matches!(best, Some((false, _))));
    }
    let segments = measure_courses(&runs, map.pen_scale(), &mut report);
    services(&r, &by_hop, &mut report);
    report.walk_triangles = walking_loops(map);
    junctions(&r, &placed, &by_hop, &mut report);
    collisions(&r, map, &discs, &runs, &segments, &mut report);
    let names = labels(&r, &placed, map, &mut discs, (&runs, &segments), text_size, &mut report);
    name_patterns(&r, &by_hop, &names, &mut report);
    report.ambiguous_continuations = map
        .continuations
        .iter()
        .filter(|arrow| {
            let other = map.stations.iter().filter(|s| s.id != arrow.station).map(|s| s.at);
            !map.stations
                .iter()
                .find(|s| s.id == arrow.station)
                .is_some_and(|s| crate::continuation::owns_tail(s.at, arrow.shaft[0], other))
        })
        .count();
    report.finish();
    report
}

#[derive(Clone, Copy)]
struct Stroke {
    run: usize,
    part: usize,
    segment: Segment,
    radius: f64,
    bounds: Bounds,
}

// A crossing can split a straight arm into several pieces. Stop at the
// next corner or station, whichever comes first.
fn arm(mut points: impl Iterator<Item = Point>) -> f64 {
    let (Some(start), Some(next)) = (points.next(), points.next()) else { return 0. };
    let direction = sub(next, start);
    let mut end = next;
    for p in points {
        if turn(direction, sub(p, end)).abs() > EPS {
            break;
        }
        end = p;
    }
    norm(sub(end, start))
}

fn bend(angle: f64, arms: impl FnOnce() -> [f64; 2], report: &mut Report) {
    if angle.abs() > EPS {
        report.bends += 1;
        report.short_bends += usize::from(arms().iter().any(|&length| length < 0.5));
    }
    if angle.abs() > 90.0 + EPS {
        report.acute_angles += 1;
        report.bends_over_90 += 1;
    }
}

fn measure_courses(runs: &[Run], scale: f64, report: &mut Report) -> Vec<Stroke> {
    let mut strokes = Vec::new();
    let (mut total, mut straight) = (0.0, 0.0);
    let mut lengths = Vec::new();
    for (i, run) in runs.iter().enumerate() {
        let radius = run.radius() * scale;
        let mut length = 0.0;
        let mut previous = None;
        for (part, w) in run.points.windows(2).enumerate() {
            let segment = Segment(w[0], w[1]);
            let v = segment.vector();
            let d = norm(v);
            let [dx, dy] = v.map(f64::abs);
            if dx.min(dy) <= EPS || (dx - dy).abs() <= EPS {
                straight += d;
            } else {
                report.off_axis_segments += 1;
            }
            if let Some(prev) = previous {
                bend(
                    turn(prev, v),
                    || [arm(run.points[..=part].iter().rev().copied()), arm(run.points[part..].iter().copied())],
                    report,
                );
            }
            previous = Some(v);
            length += d;
            strokes.push(Stroke { run: i, part, segment, radius, bounds: segment.bounds(radius) });
        }
        let [dx, dy] = sub(run.points[0], run.points[run.points.len() - 1]).map(f64::abs);
        let shortest = dx.max(dy) + (std::f64::consts::SQRT_2 - 1.0) * dx.min(dy);
        // An off-axis shortcut can beat the octilinear lower bound. It
        // already costs a hard violation and earns no detour bonus.
        let detour = (length / shortest.max(EPS)).clamp(1.0, f64::MAX);
        report.worst_detour = report.worst_detour.max(detour);
        report.detours_over_1_5 += usize::from(detour > 1.5 + EPS);
        lengths.push(length);
        total += length;
    }
    report.on_axis = if total > 0.0 { (straight / total).min(1.0) } else { 1.0 };
    lengths.sort_by(f64::total_cmp);
    // Use the original empirical quantiles (zero-based floor of p*n).
    if let (Some(lo), Some(hi)) = (lengths.get(lengths.len() / 10), lengths.get(lengths.len() * 9 / 10)) {
        report.spacing = (hi / lo.max(EPS)).min(f64::MAX);
    }
    strokes
}

// Identify a physical piece in either direction. Shared trunks and repeated
// services must not multiply the same pair of bends.
type Piece = (Pair, usize);

fn count_kinks(edges: &[(Point, Piece)], closed: bool, found: &mut BTreeSet<[Piece; 2]>) {
    if edges.len() < 3 {
        return;
    }
    let n = edges.len();
    let previous = |i: usize| if i == 0 { n - 1 } else { i - 1 };
    let corners: Vec<_> = (usize::from(!closed)..n).filter(|&i| turn(edges[previous(i)].0, edges[i].0).abs() > EPS).collect();
    for (i, &start) in corners.iter().enumerate() {
        let end = match corners.get(i + 1) {
            Some(&end) => end,
            None if closed && corners.len() > 1 => corners[0],
            _ => break,
        };
        if turn(edges[previous(start)].0, edges[end].0).abs() > EPS {
            continue;
        }
        let span = if end > start { end - start } else { n - start + end };
        let length: f64 = edges[start..].iter().chain(edges).take(span).map(|e| norm(e.0)).sum();
        if length <= 3.0 + EPS {
            let mut key = [edges[start].1, edges[previous(end)].1];
            key.sort_unstable();
            found.insert(key);
        }
    }
}

fn services(r: &Reference, runs: &BTreeMap<Pair, &Run>, report: &mut Report) {
    let mut ranges = BTreeMap::<usize, (f64, f64)>::new();
    let mut kinks = BTreeSet::new();
    for Service { line, path, calls } in &r.paths {
        let mut edges = Vec::new();
        let mut closed = path.first() == path.last();
        let mut interval = None;
        for w in path.windows(2) {
            let hop = pair(w[0], w[1]);
            let Some(run) = runs.get(&hop).filter(|t| t.first.contains(line)) else {
                // Never bridge a missing track when comparing bearings or lengths.
                count_kinks(&edges, false, &mut kinks);
                edges.clear();
                closed = false;
                interval = None;
                continue;
            };
            if calls.contains(&w[0]) {
                interval = Some(0.);
            }
            let start = edges.len();
            let parts = run.points.windows(2).enumerate();
            if run.ends[0] == Some(w[0]) {
                edges.extend(parts.map(|(i, p)| (sub(p[1], p[0]), (hop, i))));
            } else {
                edges.extend(parts.rev().map(|(i, p)| (sub(p[0], p[1]), (hop, i))));
            }
            // Express services can pass several physical platforms between calls.
            if let Some(distance) = &mut interval {
                *distance += edges[start..].iter().map(|e| norm(e.0)).sum::<f64>();
                if calls.contains(&w[1]) && distance.is_finite() && *distance > EPS {
                    let (lo, hi) = ranges.entry(*line).or_insert((*distance, *distance));
                    *lo = lo.min(*distance);
                    *hi = hi.max(*distance);
                }
            }
        }
        count_kinks(&edges, closed, &mut kinks);
    }
    report.kinks = kinks.len();
    let mut ratios: Vec<_> = ranges.values().map(|(lo, hi)| (hi / lo).min(f64::MAX)).collect();
    ratios.sort_by(f64::total_cmp);
    if let Some(&worst) = ratios.last() {
        report.spacing_worst = worst;
        report.spacing_median = ratios[(ratios.len() - 1) / 2] * 0.5 + ratios[ratios.len() / 2] * 0.5;
    }
}

// Split a long link at intermediate walking stops. Drawing A-C over
// A-B-C on a straight line encloses no area. Count each independent
// cycle once, including cycles with more than three sides.
fn walking_loops(map: &Map) -> usize {
    let mut points = Vec::new();
    let mut links = BTreeSet::new();
    for &[a, b] in &map.links {
        let (Some(u), Some(v)) = (map.stations.get(a), map.stations.get(b)) else { continue };
        if !valid(u.at) || !valid(v.at) || near(u.at, v.at) {
            continue;
        }
        let [i, j] = [u.at, v.at].map(|p| {
            points.iter().position(|&q| near(p, q)).unwrap_or_else(|| {
                points.push(p);
                points.len() - 1
            })
        });
        links.insert(pair(i, j));
    }
    let mut edges = BTreeSet::new();
    for [a, b] in links {
        let segment = Segment(points[a], points[b]);
        let mut stops: Vec<_> = points
            .iter()
            .enumerate()
            .filter(|(_, &p)| segment.distance(p) <= EPS)
            .map(|(i, &p)| (norm(sub(p, points[a])), i))
            .collect();
        stops.sort_by(|u, v| u.0.total_cmp(&v.0));
        for w in stops.windows(2) {
            edges.insert(pair(w[0].1, w[1].1));
        }
    }
    let mut group: Vec<_> = (0..points.len()).collect();
    let mut loops = 0;
    for [a, b] in edges {
        let (from, to) = (group[a], group[b]);
        if from == to {
            loops += 1;
        } else {
            for id in &mut group {
                if *id == from {
                    *id = to;
                }
            }
        }
    }
    loops
}

pub(crate) fn walk_clear(map: &Map, ends: [usize; 2]) -> bool {
    let [a, b] = ends.map(|i| map.stations[i].at);
    let path = Segment(a, b);
    let inner = Segment(add(a, scale(sub(b, a), 1e-7)), add(b, scale(sub(a, b), 1e-7)));
    if map.stations.iter().enumerate().any(|(i, s)| !ends.contains(&i) && path.distance(s.at) < EPS) {
        return false;
    }
    let bounds = inner.bounds(EPS);
    map.tracks.iter().all(|track| {
        (track.points.contains(&a) && track.points.contains(&b))
            || track.points.array_windows().all(|&[p, q]| {
                let track = Segment(p, q);
                !bounds.intersects(track.bounds(EPS)) || matches!(inner.contact(track, EPS), Contact::None)
            })
    })
}

fn cyclic_order(mut rays: Vec<(usize, Point)>) -> Vec<usize> {
    rays.sort_by(|(i, a), (j, b)| math::atan2(a[1], a[0]).total_cmp(&math::atan2(b[1], b[0])).then(i.cmp(j)));
    let mut ids: Vec<_> = rays.iter().map(|v| v.0).collect();
    if let Some((start, _)) = ids.iter().enumerate().min_by_key(|(_, i)| *i) {
        ids.rotate_left(start);
    }
    ids
}

fn junctions(r: &Reference, placed: &BTreeMap<usize, Point>, runs: &BTreeMap<Pair, &Run>, report: &mut Report) {
    let mut branches = BTreeMap::<(usize, usize), Vec<(usize, f64)>>::new();
    for (&(s, [a, b]), lines) in &r.turns {
        let (Some(left), Some(right)) = (runs.get(&pair(s, a)), runs.get(&pair(s, b))) else { continue };
        // No turn at a single grid point when the service spans two markers.
        if report.split_stations > 0 && !near(left.endpoint(s), right.endpoint(s)) {
            continue;
        }
        let angle = turn(scale(left.outgoing(s), -1.0), right.outgoing(s));
        bend(
            angle,
            || {
                [left, right].map(|run| {
                    if run.ends[0] == Some(s) {
                        arm(run.points.iter().copied())
                    } else {
                        arm(run.points.iter().rev().copied())
                    }
                })
            },
            report,
        );
        if angle.abs() > EPS && r.interchanges.contains(&s) && r.stops.get(&s).is_some_and(|stops| !stops.is_disjoint(lines)) {
            report.bends_at_interchanges += 1;
        }
        if lines.len() > 1 {
            let mut incoming = left.order(s);
            incoming.reverse();
            let swaps = inversions(&incoming, &right.order(s), lines);
            report.station_swaps += swaps;
            report.parallel_crossings += swaps;
        }
        for (via, trunk, exit) in [(a, left, right), (b, right, left)] {
            if trunk.first.len() < 2 || a == b {
                continue;
            }
            let angle = turn(trunk.outgoing(s), exit.outgoing(s)).rem_euclid(360.0);
            let order = trunk.order(s);
            let entries = branches.entry((s, via)).or_default();
            for (lane, line) in order.iter().enumerate() {
                if lines.contains(line) && exit.first.contains(line) {
                    entries.push((lane, angle));
                }
            }
        }
    }
    // Read clockwise around a station. When two lanes leave a bundle
    // for different branches, the exits must occur in reverse lane order
    // to avoid a crossing. Equal angles were handled as a shared exit.
    for exits in branches.values() {
        for (i, &(lane, angle)) in exits.iter().enumerate() {
            for &(other, to) in &exits[..i] {
                if (angle - to).abs() > EPS && lane != other && (lane < other) == (angle < to) {
                    report.parallel_crossings += 1;
                }
            }
        }
    }
    let mut markers = Vec::new();
    let mut rays = BTreeMap::<usize, Vec<(usize, Point, Point)>>::new();
    for (&[a, b], run) in runs {
        if let (Some(&x), Some(&y)) = (r.real.get(&a), r.real.get(&b)) {
            for (s, t, v) in [(a, b, sub(y, x)), (b, a, sub(x, y))] {
                if norm(v) > EPS {
                    // The geographic rotation applies separately at each marker.
                    let mut key = s;
                    if report.split_stations > 0 {
                        let at = run.endpoint(s);
                        if !placed.get(&s).is_some_and(|&p| near(p, at)) {
                            let i = markers.iter().position(|&p| near(p, at)).unwrap_or_else(|| {
                                markers.push(at);
                                markers.len() - 1
                            });
                            key = usize::MAX - i;
                        }
                    }
                    rays.entry(key).or_default().push((t, v, run.outgoing(s)));
                }
            }
        }
    }
    for station in rays.values().filter(|v| v.len() >= 3) {
        let real = cyclic_order(station.iter().map(|&(n, v, _)| (n, v)).collect());
        let drawn = cyclic_order(station.iter().map(|&(n, _, v)| (n, v)).collect());
        report.wrong_station_order += usize::from(real != drawn);
    }
    let mut count = 0;
    for &[a, b] in &r.transfers {
        let (Some(&x), Some(&y), Some(&u), Some(&v)) = (r.real.get(&a), r.real.get(&b), placed.get(&a), placed.get(&b)) else {
            continue;
        };
        let (actual, drawn) = (sub(y, x), sub(v, u));
        if norm(actual) > EPS && norm(drawn) > EPS {
            let angle = turn(actual, drawn).abs();
            if angle.is_finite() {
                if angle > EPS {
                    report.direction_error += angle;
                }
                count += 1;
            }
        }
    }
    report.direction_error /= count.max(1) as f64;
    report.ring_symmetry = unit_symmetry();
    for (line, path) in &r.rings {
        if let Some((error, stops, points)) = ring_error(path, runs, |s| r.stops.get(&s).is_some_and(|ls| ls.contains(line))) {
            report.ring_error += error;
            rings::record(report, *line, stops, &points);
        }
    }
    report.ring_error /= report.ring_shapes.len().max(1) as f64;
}

// Distances along the closed course between successive cuts. In particular
// the first station can lie in the middle of a side, not at a corner.
fn unevenness(distance: &[f64], cuts: &[usize]) -> f64 {
    let (Some(&perimeter), Some(&first)) = (distance.last(), cuts.first()) else { return 0.0 };
    let mean = perimeter / cuts.len() as f64;
    if mean <= EPS || !mean.is_finite() {
        return 0.0;
    }
    let mut previous = distance[first];
    let mut deviation = 0.0;
    for next in cuts[1..].iter().map(|&i| distance[i]).chain([perimeter + distance[first]]) {
        deviation += (next - previous - mean).abs();
        previous = next;
    }
    deviation / perimeter
}

fn ring_error(path: &[usize], runs: &BTreeMap<Pair, &Run>, stops: impl Fn(usize) -> bool) -> Option<(f64, usize, Vec<Point>)> {
    let mut points = Vec::new();
    let mut vectors = Vec::new();
    let mut stations = Vec::new();
    for w in path.windows(2) {
        let run = runs.get(&pair(w[0], w[1]))?;
        if stops(w[0]) {
            stations.push(vectors.len());
        }
        let edges = run.points.windows(2);
        if run.ends[0] == Some(w[0]) {
            points.extend(edges.clone().map(|p| p[0]));
            vectors.extend(edges.map(|p| sub(p[1], p[0])));
        } else {
            points.extend(edges.clone().rev().map(|p| p[1]));
            vectors.extend(edges.rev().map(|p| sub(p[0], p[1])));
        }
    }
    let mut corners = Vec::new();
    let mut turns = Vec::new();
    let mut previous = *vectors.last()?;
    for (i, &v) in vectors.iter().enumerate() {
        let angle = turn(previous, v);
        if angle.abs() > EPS {
            corners.push(i);
            turns.push(angle);
        }
        previous = v;
    }
    // Match the eight strongest turns to eight equal corners. Missing corners
    // are 0 degrees, and every extra or backwards turn also costs its angle.
    let cost = |sign: f64| {
        let mut angles: Vec<_> = turns.iter().map(|v| sign * v).collect();
        angles.resize(angles.len().max(8), 0.0);
        angles.sort_by(|a, b| b.total_cmp(a));
        angles.iter().enumerate().map(|(i, a)| (a - if i < 8 { 45.0 } else { 0.0 }).abs()).sum::<f64>() / 8.0
    };
    // Accept either equal physical lengths or equal grid spans (one
    // diagonal cell trims one cell from each adjoining axis). Choose one
    // convention for the whole ring, never separately for individual sides.
    // Each mean relative deviation of 100% costs half a 45-degree corner.
    let irregularity = |length: fn(Point) -> f64| {
        let mut distance = vec![0.0];
        let mut total = 0.0;
        for &v in &vectors {
            total += length(v);
            distance.push(total);
        }
        unevenness(&distance, &corners) + unevenness(&distance, &stations)
    };
    let variation = irregularity(norm).min(irregularity(|[x, y]| x.abs() + y.abs()));
    Some((cost(1.0).min(cost(-1.0)) + 22.5 * variation, stations.len(), points))
}

fn real_crossing(r: &Reference, a: &Run, b: &Run) -> bool {
    let (Some(h), Some(k)) = (a.hop(), b.hop()) else { return false };
    if r.crossings.contains(&(h.min(k), h.max(k))) {
        return true;
    }
    let geo = |[x, y]: Pair| Some(Segment(*r.real.get(&x)?, *r.real.get(&y)?));
    let (Some(u), Some(v)) = (geo(h), geo(k)) else { return false };
    matches!(u.contact(v, 0.0), Contact::Point(p) if [u.0, u.1, v.0, v.1].iter().all(|&q| !near(q, p)))
}

// A crossing alternates A B A B around the contact, even if both lines
// bend there. Looking at just one segment pair loses that distinction.
fn touching(left: &Run, a: usize, right: &Run, b: usize, p: Point) -> bool {
    let rays = |run: &Run, part: usize| {
        let pts = &run.points;
        let first = if near(p, pts[part]) { part.checked_sub(1)? } else { part };
        let last = part + 1 + usize::from(near(p, pts[part + 1]));
        Some([sub(pts[first], p), sub(*pts.get(last)?, p)])
    };
    let (Some(u), Some(v)) = (rays(left, a), rays(right, b)) else { return true };
    // Coincident rays share a positive interval, already counted as overlap.
    if u.iter().any(|&x| v.iter().any(|&y| turn(x, y).abs() <= EPS)) {
        return false;
    }
    let angle = |d| turn(u[0], d).rem_euclid(360.);
    (angle(v[0]) < angle(u[1])) == (angle(v[1]) < angle(u[1]))
}

// Project the second segment onto the first, clipping both ends. The
// common length is additive if either track is split at a crossing.
fn parallel_length(a: Stroke, b: Stroke) -> f64 {
    let d = a.segment.vector();
    let length = norm(d);
    let axis = scale(d, 1.0 / length);
    let start = sub(b.segment.0, a.segment.0);
    let distance = cross(axis, start).abs();
    if distance <= a.radius + b.radius + EPS
        || distance >= 1.0 - EPS
        || cross(axis, b.segment.vector()).abs() > EPS * norm(b.segment.vector())
    {
        return 0.;
    }
    let (u, v) = (dot(start, axis), dot(sub(b.segment.1, a.segment.0), axis));
    let overlap = length.min(u.max(v)) - 0f64.max(u.min(v));
    if overlap > EPS {
        overlap
    } else {
        0.
    }
}

// Sort once by the left edge of the ink. The running maximum of the
// right edges lets us skip a whole prefix without missing a long stroke
// starting well to the left of the query.
struct StrokeIndex<'a> {
    strokes: &'a [Stroke],
    by_left: Vec<usize>,
    rightmost: Vec<f64>,
    hits: Vec<usize>,
}

impl<'a> StrokeIndex<'a> {
    fn new(strokes: &'a [Stroke]) -> Self {
        let mut by_left: Vec<_> = (0..strokes.len()).collect();
        by_left.sort_unstable_by(|&a, &b| strokes[a].bounds.low[0].total_cmp(&strokes[b].bounds.low[0]));
        let mut right = f64::NEG_INFINITY;
        let rightmost = by_left
            .iter()
            .map(|&i| {
                right = right.max(strokes[i].bounds.high[0]);
                right
            })
            .collect();
        Self { strokes, by_left, rightmost, hits: Vec::new() }
    }

    fn previous(&mut self, i: usize) -> impl Iterator<Item = usize> + '_ {
        let a = self.strokes[i];
        // Near parallels need a full cell. A wide bundle can extend even farther.
        self.query(a.segment.bounds(a.radius.max(1.)), i)
    }

    fn query(&mut self, query: Bounds, before: usize) -> impl Iterator<Item = usize> + '_ {
        let start = self.rightmost.partition_point(|&x| x < query.low[0]);
        let end = self.by_left.partition_point(|&j| self.strokes[j].bounds.low[0] <= query.high[0]);
        self.hits.clear();
        for &j in &self.by_left[start..end] {
            if j < before && query.intersects(self.strokes[j].bounds) {
                self.hits.push(j);
            }
        }
        // Preserve both floating-point addition order and the first contact
        // recorded when several segments meet at the same point.
        self.hits.sort_unstable();
        self.hits.iter().copied()
    }
}

fn collisions(r: &Reference, map: &Map, discs: &[(Point, f64)], runs: &[Run], strokes: &[Stroke], report: &mut Report) {
    let mut index = StrokeIndex::new(strokes);
    let mut overlaps = BTreeSet::new();
    let mut intersections = BTreeMap::<Pair, Vec<(Point, bool)>>::new();
    let mut hits = BTreeSet::new();
    // A marker can hit any stroke, including the last one. Only the set of
    // (run, station) hits matters here, so query once per marker.
    for (j, s) in map.stations.iter().enumerate() {
        let (center, marker) = discs[j];
        for i in index.query(Segment(center, center).bounds(marker), strokes.len()) {
            let a = &strokes[i];
            let left = &runs[a.run];
            // A platform covers only the stopping lanes. Express lanes in
            // the same bundle pass beside it. A separate run still counts.
            let served = r.ids.get(s.id.as_str()).is_some_and(|id| {
                left.ends.contains(&Some(*id))
                    && (report.split_stations == 0 || near(left.endpoint(*id), s.at))
                    && r.stops.get(id).is_some_and(|ls| left.first.iter().any(|l| ls.contains(l)))
            });
            if !served && a.segment.distance(center) <= marker + a.radius + EPS {
                hits.insert((a.run, j));
            }
        }
    }
    for (i, a) in strokes.iter().enumerate() {
        let left = &runs[a.run];
        let nearby = a.segment.bounds(1.);
        for j in index.previous(i) {
            let b = &strokes[j];
            let right = &runs[b.run];
            if nearby.intersects(b.bounds) {
                report.near_parallel += parallel_length(*a, *b);
            }
            if !a.bounds.intersects(b.bounds) {
                continue;
            }
            let key = pair(a.run, b.run);
            let separate = !left.first.iter().any(|l| right.first.contains(l));
            let mut contact = a.segment.contact(b.segment, a.radius + b.radius);
            // Collinear ends can also meet at a single point. Distinct
            // stations may have been drawn at the same coordinates.
            if separate && matches!(contact, Contact::None) {
                if let Some(p) = [a.segment.0, a.segment.1].into_iter().find(|&p| near(p, b.segment.0) || near(p, b.segment.1)) {
                    contact = Contact::Point(p);
                }
            }
            match contact {
                Contact::None => {}
                Contact::Overlap => {
                    overlaps.insert(key);
                }
                Contact::Point(p) => {
                    if a.run == b.run && a.part.abs_diff(b.part) == 1 {
                        continue;
                    }
                    let endpoint = |run: &Run| near(p, run.points[0]) || near(p, run.points[run.points.len() - 1]);
                    if a.run != b.run
                        && endpoint(left)
                        && endpoint(right)
                        && left.ends.iter().flatten().any(|&s| {
                            right.ends.contains(&Some(s))
                                && (!separate
                                    || r.stops.get(&s).is_some_and(|lines| {
                                        [left, right].iter().all(|run| run.first.iter().any(|l| lines.contains(l)))
                                    }))
                        })
                    {
                        continue;
                    }
                    let points = intersections.entry(key).or_default();
                    if !points.iter().any(|&(q, _)| near(p, q)) {
                        let corner = separate && touching(left, a.part, right, b.part, p);
                        points.push((p, corner));
                    }
                }
            }
        }
    }
    report.station_hits = hits.len();
    report.track_overlaps = overlaps.len();
    // A real crossing explains one meeting, not every subsequent recrossing.
    for ([i, j], points) in intersections {
        let touches = points.iter().filter(|(_, corner)| *corner).count();
        report.touching_corners += touches;
        let crossings = points.len() - touches;
        let (a, b) = (&runs[i], &runs[j]);
        // Adding a service cannot excuse an old crossing, a self-crossing
        // or a tangency. Only distinct services can pass through each other.
        if (a.added || b.added) && !a.first.iter().any(|line| b.first.contains(line)) {
            report.added_crossings += crossings;
        } else {
            report.false_crossings += crossings.saturating_sub(usize::from(real_crossing(r, a, b)));
        }
    }
}

// Each row is a separate oriented rectangle. Projecting into its local
// coordinates avoids charging empty space beside a short second row.
struct Row {
    center: Point,
    x: Point,
    y: Point,
    half: Point,
    bounds: Bounds,
}

impl Row {
    fn new(label: &Label, line: usize, text: &str, size: f64) -> Option<Self> {
        let baseline = (line as f64 * text::LEADING - 0.3 * label.row_size(line, 1.)) * size;
        let size = label.row_size(line, size);
        let w = crate::text::text_width(text, size);
        if text.trim().is_empty() || w <= 0.0 || !w.is_finite() {
            return None;
        }
        let (sin, cos) = math::sin_cos(label.angle.to_radians());
        let (x, y) = ([cos, sin], [-sin, cos]);
        let dx = match label.anchor {
            Anchor::Start => 0.5,
            Anchor::Middle => 0.0,
            Anchor::End => -0.5,
        };
        // Baseline with 0.8 em ascent, 0.2 em descent in each row.
        let center = add(label.at, add(scale(x, w * dx), scale(y, baseline)));
        if !valid(center) {
            return None;
        }
        let half = [w / 2.0, size / 2.0];
        let extent = add(scale(x.map(f64::abs), half[0]), scale(y.map(f64::abs), half[1]));
        let bounds = Bounds { low: sub(center, extent), high: add(center, extent) };
        Some(Self { center, x, y, half, bounds })
    }
    fn extent(&self, axis: Point) -> f64 {
        self.half[0] * dot(self.x, axis).abs() + self.half[1] * dot(self.y, axis).abs()
    }
    fn overlaps(&self, b: &Self) -> bool {
        self.bounds.intersects(b.bounds)
            && [self.x, self.y, b.x, b.y]
                .iter()
                .all(|&v| dot(sub(self.center, b.center), v).abs() + EPS < self.extent(v) + b.extent(v))
    }
    fn nearer(&self, p: Point, limit: f64) -> bool {
        (0..2).all(|i| p[i] + limit >= self.bounds.low[i] && p[i] - limit <= self.bounds.high[i])
    }
    fn distance(&self, p: Point) -> f64 {
        let v = sub(p, self.center);
        math::hypot((dot(v, self.x).abs() - self.half[0]).max(0.0), (dot(v, self.y).abs() - self.half[1]).max(0.0))
    }
    fn closest(&self, p: Point) -> Point {
        let v = sub(p, self.center);
        let along = |axis, half: f64| scale(axis, dot(v, axis).clamp(-half, half));
        add(self.center, add(along(self.x, self.half[0]), along(self.y, self.half[1])))
    }
    fn touches(&self, s: &Stroke) -> bool {
        if !self.bounds.intersects(s.bounds) {
            return false;
        }
        let seg = s.segment;
        let v = seg.vector();
        let normal = [-v[1], v[0]];
        let d = sub(self.center, scale(add(seg.0, seg.1), 0.5));
        // A segment intersects a box iff none of these three axes separates
        // them. Otherwise the closest pair includes an endpoint or a corner.
        if [self.x, self.y, normal].iter().all(|&u| dot(d, u).abs() <= self.extent(u) + dot(v, u).abs() * 0.5)
            || self.distance(seg.0).min(self.distance(seg.1)) < s.radius
        {
            return true;
        }
        let [w, h] = self.half;
        [-w, w]
            .iter()
            .any(|&a| [-h, h].iter().any(|&b| seg.distance(add(self.center, add(scale(self.x, a), scale(self.y, b)))) < s.radius))
    }
}

// The nearest point on a row may be far from the baseline anchor. Test the
// sight line to that point, leaving the station's own track arms out of it.
fn ambiguous(
    id: usize,
    (at, radius): (Point, f64),
    closest: Point,
    rows: &[Row],
    stations: &[(Point, f64)],
    runs: &[Run],
    strokes: &[Stroke],
) -> bool {
    let gap = Segment(at, closest);
    let distance = norm(gap.vector());
    if distance <= EPS {
        return false;
    }
    // Ownership is determined by centre distance. Each disc is also
    // checked separately for contact with the row at its own radius.
    for &(p, _) in stations {
        if rows.iter().any(|row| row.nearer(p, distance) && row.distance(p) + EPS < distance) && !near(at, p) {
            return true;
        }
    }
    if distance <= radius + EPS {
        return false;
    }
    let visible = Segment(add(at, scale(gap.vector(), radius / distance)), closest);
    let bounds = visible.bounds(0.0);
    strokes.iter().any(|s| {
        bounds.intersects(s.bounds)
            && !runs[s.run].ends.contains(&Some(id))
            && match visible.contact(s.segment, 0.0) {
                Contact::Point(p) => !near(p, visible.0) && !near(p, closest),
                Contact::Overlap => true,
                Contact::None => false,
            }
    })
}

/// Check a trial name against the fixed tracks and station symbols. The
/// caller compares names with each other and checks the painted page.
pub(crate) fn name_clearance(map: &Map, size: f64) -> impl Fn(usize, &Label) -> bool {
    let stations: Vec<_> = map.stations.iter().map(|s| s.at).collect();
    let markers = stations.iter().copied().enumerate().collect();
    let discs = station_discs(map, MARKER * map.pen_scale());
    let mut by_x: Vec<_> = discs.iter().copied().filter(|&(p, _)| valid(p)).collect();
    by_x.sort_unstable_by(|a, b| a.0[0].total_cmp(&b.0[0]));
    let marker = by_x.iter().map(|v| v.1).fold(0., f64::max);
    let runs = runs(map, &line_indices(None, map), &Lines::new(), markers, &mut Report::default());
    let pen = map.pen_scale();
    // The sight line and every ink row lie inside the x range from
    // the station to the outermost row edge. Prefix maxima also retain
    // long strokes starting well to the left of that range.
    let mut strokes = measure_courses(&runs, pen, &mut Report::default());
    strokes.sort_unstable_by(|a, b| a.bounds.low[0].total_cmp(&b.bounds.low[0]));
    let mut right = f64::NEG_INFINITY;
    let rightmost: Vec<_> = strokes
        .iter()
        .map(|s| {
            right = right.max(s.bounds.high[0]);
            right
        })
        .collect();
    let painted: Vec<_> = if map.style == crate::Style::Transit {
        crate::svg::strokes(map, size)
            .into_iter()
            .map(|(a, b, radius)| {
                let segment = Segment(a, b);
                Stroke { run: 0, part: 0, segment, radius, bounds: segment.bounds(radius) }
            })
            .collect()
    } else {
        Vec::new()
    };
    let schematic = map.style == crate::Style::Schematic;
    move |i, label| {
        let rows: Vec<_> = label.text.iter().enumerate().filter_map(|(j, s)| Row::new(label, j, s, label.size(size))).collect();
        let at = stations[i];
        let Some(closest) = rows.iter().map(|r| r.closest(at)).min_by(|a, b| norm(sub(*a, at)).total_cmp(&norm(sub(*b, at))))
        else {
            return false;
        };

        let bounds = rows.iter().skip(1).fold(rows[0].bounds, |b, row| Bounds {
            low: std::array::from_fn(|i| b.low[i].min(row.bounds.low[i])),
            high: std::array::from_fn(|i| b.high[i].max(row.bounds.high[i])),
        });
        let reach = norm(sub(closest, at)).max(marker);
        let lo = by_x.partition_point(|(p, _)| p[0] + reach < bounds.low[0]);
        let hi = by_x.partition_point(|(p, _)| p[0] - reach <= bounds.high[0]);
        let points = &by_x[lo..hi];
        let left = bounds.low[0].min(at[0]).min(closest[0]) - EPS;
        let right = bounds.high[0].max(at[0]).max(closest[0]) + EPS;
        let lo = rightmost.partition_point(|&x| x < left);
        let hi = strokes.partition_point(|s| s.bounds.low[0] <= right);
        let strokes = &strokes[lo..hi];
        !ambiguous(i, (at, if schematic { discs[i].1 } else { MARKER }), closest, &rows, points, &runs, strokes)
            && rows.iter().all(|r| {
                !points.iter().any(|&(p, radius)| r.nearer(p, radius) && r.distance(p) < radius)
                    && !strokes.iter().chain(&painted).any(|s| r.touches(s))
            })
    }
}

struct Name {
    offset: Point,
    axis: Point,
}

fn name_patterns(r: &Reference, runs: &BTreeMap<Pair, &Run>, names: &BTreeMap<usize, Name>, report: &mut Report) {
    let mut important = r.interchanges.clone();
    for Service { path, .. } in &r.paths {
        if let [first, .., last] = path.as_slice() {
            if first != last {
                important.extend([first, last]);
            }
        }
    }
    report.missing_important_names = important.iter().filter(|s| !names.contains_key(s)).count();
    report.missing_ordinary_names = report.stations.saturating_sub(report.labelled + report.missing_important_names);
    // Ignore bends farther along a hop when classifying the local direction.
    let mut arms = BTreeMap::<usize, Vec<Point>>::new();
    for (&[a, b], run) in runs {
        for s in [a, b] {
            arms.entry(s).or_default().push(run.outgoing(s));
        }
    }
    for (s, name) in names {
        if name.axis.iter().all(|v| v.abs() > EPS) && arms.get(s).is_some_and(|dirs| dirs.iter().all(|d| d[0].abs() <= EPS)) {
            report.slanted_on_vertical += 1;
        }
    }
    let ordinary = |s| {
        !r.interchanges.contains(&s)
            && match arms.get(&s).map(Vec::as_slice) {
                Some([_]) => true,
                Some(&[u, v]) => turn(scale(u, -1.0), v).abs() <= EPS,
                _ => false,
            }
    };
    // A transfer continues a straight stretch only on the service that
    // goes straight through. Another line may leave in the same direction.
    let mut through = BTreeSet::new();
    for (&(s, [a, b]), lines) in &r.turns {
        let (Some(left), Some(right)) = (runs.get(&pair(s, a)), runs.get(&pair(s, b))) else { continue };
        if turn(scale(left.outgoing(s), -1.), right.outgoing(s)).abs() <= EPS {
            for &line in lines {
                if left.first.contains(&line) && right.first.contains(&line) {
                    through.extend([(s, a, line), (s, b, line)]);
                }
            }
        }
    }
    let straight = |s, other, line| arms.get(&s).is_some_and(|v| v.len() == 1) || through.contains(&(s, other, line));
    for (&[a, b], run) in runs {
        let (Some(left), Some(right)) = (names.get(&a), names.get(&b)) else { continue };
        let serves = |l: &usize| {
            r.stops.get(&a).is_some_and(|lines| lines.contains(l)) && r.stops.get(&b).is_some_and(|lines| lines.contains(l))
        };
        let dir = sub(run.points[1], run.points[0]);
        if !run.first.iter().any(serves) || run.points.windows(2).any(|w| turn(dir, sub(w[1], w[0])).abs() > EPS) {
            continue;
        }
        // Both offsets use the same travel direction, even on reversed tracks.
        let unit = scale(dir, 1.0 / norm(dir));
        let (u, v) = (cross(unit, left.offset), cross(unit, right.offset));
        let flipped = u.min(v) < -EPS && u.max(v) > EPS;
        if ordinary(a) && ordinary(b) {
            report.label_flips += usize::from(flipped || cross(left.axis, right.axis).abs() > EPS);
        }
        if flipped && run.first.iter().any(|&l| serves(&l) && straight(a, b, l) && straight(b, a, l)) {
            report.side_switches += 1;
        }
    }
}

const SAMPLES: usize = 160;

fn sample_centers(origin: f64, step: f64) -> [f64; SAMPLES] {
    // Adding step repeatedly would change rounding at the gap threshold.
    std::array::from_fn(|i| origin + (i as f64 + 0.5) * step)
}

// Estimate the area of large gaps, leaving room for station names and
// ignoring the page margin. A fixed grid keeps the cost bounded even for
// an isolated outlier. Visit only samples close to each object.
fn empty_area(map: &Map, strokes: &[Stroke], rows: &[Vec<Row>]) -> f64 {
    const BITS: usize = u32::BITS as usize;
    const GAP: f64 = 2.;
    let stations = station_discs(map, MARKER).into_iter().filter(|&(p, _)| valid(p));
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    for bounds in strokes
        .iter()
        .map(|s| s.bounds)
        .chain(stations.clone().map(|(p, r)| Segment(p, p).bounds(r)))
        .chain(rows.iter().flatten().map(|r| r.bounds))
    {
        for i in 0..2 {
            lo[i] = lo[i].min(bounds.low[i]);
            hi[i] = hi[i].max(bounds.high[i]);
        }
    }
    let step = scale(sub(hi, lo), 1. / SAMPLES as f64);
    if !valid(step) || step.iter().any(|&d| d <= 0.) {
        return 0.;
    }
    let xs = sample_centers(lo[0], step[0]);
    let ys = sample_centers(lo[1], step[1]);
    // One bit per empty sample. Group 32 columns so an overlapping
    // object can skip a covered stretch of a row in one check.
    let mut empty = [[u32::MAX; SAMPLES]; SAMPLES / BITS];
    let mut mark = |bounds: Bounds, distance: &dyn Fn(Point) -> f64| {
        let samples = |i: usize| {
            let start = ((bounds.low[i] - GAP - lo[i]) / step[i]) as usize;
            let end = ((bounds.high[i] + GAP - lo[i]) / step[i]).ceil() as usize;
            start..end.min(SAMPLES)
        };
        let columns = samples(0);
        let rows = samples(1);
        let end = columns.end.div_ceil(BITS);
        for (block, words) in empty.iter_mut().enumerate().take(end).skip(columns.start / BITS) {
            let base = block * BITS;
            let left = columns.start.saturating_sub(base);
            let right = (base + BITS).saturating_sub(columns.end);
            let mask = (u32::MAX << left) & (u32::MAX >> right);
            for y in rows.clone() {
                let word = &mut words[y];
                let mut pending = *word & mask;
                while pending != 0 {
                    let bit = pending.trailing_zeros();
                    let p = [xs[base + bit as usize], ys[y]];
                    let still_empty = distance(p) > GAP;
                    if !still_empty {
                        *word &= !(1 << bit);
                    }
                    pending &= pending - 1;
                }
            }
        }
    };
    for s in strokes {
        mark(s.bounds, &|p| s.segment.distance(p) - s.radius);
    }
    for (at, r) in stations {
        mark(Segment(at, at).bounds(r), &|p| norm(sub(p, at)) - r);
    }
    for row in rows.iter().flatten() {
        mark(row.bounds, &|p| row.distance(p));
    }
    for &[a, b] in &map.links {
        if let (Some(u), Some(v)) = (map.stations.get(a), map.stations.get(b)) {
            let link = Segment(u.at, v.at);
            if valid(u.at) && valid(v.at) && !near(u.at, v.at) {
                mark(link.bounds(0.), &|p| link.distance(p));
            }
        }
    }
    let count: u32 = empty.iter().flatten().map(|word| word.count_ones()).sum();
    count as f64 / (SAMPLES * SAMPLES) as f64
}

// Reserve the ink survey for the few page passes that use it and for the
// final report. Route and name candidates do not rank by blank space.
pub(crate) fn measure_empty(map: &Map, size: f64) -> f64 {
    let markers = map.stations.iter().enumerate().filter_map(|(i, s)| valid(s.at).then_some((i, s.at))).collect();
    let courses = runs(map, &line_indices(None, map), &Lines::new(), markers, &mut Report::default());
    let strokes = measure_courses(&courses, map.pen_scale(), &mut Report::default());
    let rows: Vec<_> = map
        .labels
        .iter()
        .map(|l| l.text.iter().enumerate().filter_map(|(i, s)| Row::new(l, i, s, l.size(size))).collect())
        .collect();
    empty_area(map, &strokes, &rows)
}

// Wrapping can consume whitespace at a break, or split a name without
// spaces. Preserve every character inside each row, including word spaces.
fn spells(rows: &[String], name: &str) -> bool {
    let mut rest = name.trim();
    for row in rows {
        let text = row.trim();
        if text.is_empty() {
            return false;
        }
        let Some(tail) = rest.strip_prefix(text) else { return false };
        rest = tail.trim_start();
    }
    rest.is_empty() && !rows.is_empty()
}

fn labels(
    r: &Reference,
    placed: &BTreeMap<usize, Point>,
    map: &Map,
    discs: &mut Vec<(Point, f64)>,
    (runs, strokes): (&[Run], &[Stroke]),
    size: f64,
    report: &mut Report,
) -> BTreeMap<usize, Name> {
    let mut owners = BTreeMap::new();
    if map.style == crate::Style::Schematic {
        for (s, &(_, radius)) in map.stations.iter().zip(discs.iter()) {
            owners.entry(&s.id).or_insert(radius);
        }
    }
    let marker = discs.iter().map(|v| v.1).fold(0., f64::max);
    let mut names = BTreeMap::new();
    let mut rows: Vec<Vec<Row>> = Vec::new();
    let mut boxes = Vec::<Bounds>::with_capacity(map.labels.len());
    discs.retain(|&(p, _)| valid(p));
    discs.sort_unstable_by(|a, b| a.0[0].total_cmp(&b.0[0]));
    for l in &map.labels {
        let id = r.ids.get(l.station.as_str()).copied();
        if let Some(net) = r.network {
            let correct = id
                .and_then(|i| net.stations.get(i))
                .is_some_and(|s| {
                    if l.bilingual {
                        matches!(&l.text[..], [main, en] if main == s.name.trim() && s.names.get("en").is_some_and(|name| name.trim() == en))
                    } else {
                        spells(&l.text, &s.name) || s.names.values().any(|name| spells(&l.text, name))
                    }
                });
            report.wrong_labels += usize::from(!correct);
        }
        let text: Vec<_> = l.text.iter().enumerate().filter_map(|(i, s)| Row::new(l, i, s, l.size(size))).collect();
        let Some(first) = text.first() else { continue };
        // Reject distant objects once for the whole name. Keep the exact
        // rotated row tests for every possible contact, including gaps
        // in uneven two-line names.
        let bounds = text[1..].iter().fold(first.bounds, |b, r| Bounds {
            low: std::array::from_fn(|i| b.low[i].min(r.bounds.low[i])),
            high: std::array::from_fn(|i| b.high[i].max(r.bounds.high[i])),
        });
        let nearby = |reach: f64| {
            let start = discs.partition_point(|(p, _)| p[0] + reach < bounds.low[0]);
            let end = discs.partition_point(|(p, _)| p[0] - reach <= bounds.high[0]);
            &discs[start..end]
        };
        if let Some(id) = id.filter(|id| placed.contains_key(id)) {
            let mut at = placed[&id];
            let radius = owners.get(&l.station).copied().unwrap_or(MARKER);
            if report.station_markers.contains_key(&l.station) {
                let gap = |p| text.iter().map(|row| row.distance(p)).fold(f64::INFINITY, f64::min);
                for s in map.stations.iter().filter(|s| s.id == l.station) {
                    if gap(s.at) < gap(at) {
                        at = s.at;
                    }
                }
            }
            if let Some(row) = text.iter().min_by(|a, b| a.distance(at).total_cmp(&b.distance(at))) {
                names.entry(id).or_insert(Name { offset: sub(row.center, at), axis: row.x });
                let closest = row.closest(at);
                let markers = nearby(norm(sub(closest, at)));
                report.ambiguous_labels += usize::from(ambiguous(id, (at, radius), closest, &text, markers, runs, strokes));
            }
        }
        let tracks: Lines = strokes
            .iter()
            .filter(|s| bounds.intersects(s.bounds) && text.iter().any(|row| row.touches(s)))
            .map(|s| s.run)
            .collect();
        report.label_track_overlaps += tracks.len();
        report.label_marker_overlaps +=
            nearby(marker).iter().filter(|&&(p, r)| text.iter().any(|row| row.nearer(p, r) && row.distance(p) < r)).count();
        report.label_label_overlaps += boxes
            .iter()
            .enumerate()
            .filter(|&(i, &b)| bounds.intersects(b) && rows[i].iter().any(|a| text.iter().any(|b| a.overlaps(b))))
            .count();
        boxes.push(bounds);
        rows.push(text);
    }
    report.labelled = names.len();
    report.horizontal_ratio = names.values().filter(|name| name.axis[1].abs() < EPS).count() as f64 / names.len().max(1) as f64;
    names
}

#[cfg(test)]
#[path = "quality_tests.rs"]
mod tests;
