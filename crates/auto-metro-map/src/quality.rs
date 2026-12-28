//! Independent checks on the finished geometry. Distances are in grid cells.
//!
//! Use [`measure_network`] for comparisons. The original [`measure`] entry point
//! cannot recover station IDs or service paths from a graph alone.
//! Collisions count distinct object pairs, so inserting a vertex or wrapping
//! a name does not multiply a penalty. Crossings count distinct locations.
//!
//! A misleading name costs the same 1,000 points as any other hard fault.
//! Keep the soft budget at 100. Of the 22 points for bends, reserve 4 for
//! bends at transfers, where several routes compete for the reader's eye.
//! Of the 5 points for text orientation, keep 3 for horizontal text and
//! spend 2 on consistency. Even a row of horizontal names can switch sides.

use crate::{
    graph::Graph,
    model::{Anchor, Label, Map, Network, Options, Point},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

const EPS: f64 = 1e-8;
const MARKER: f64 = 0.2;
const LINE_WIDTH: f64 = 0.16;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Report {
    pub stations: usize,
    /// Physical station pairs. Repeated services and shared track count once.
    pub hops: usize,
    pub missing_stations: usize,
    /// Expected station pairs missing at least one service.
    pub missing_hops: usize,
    /// Unmatched or duplicate courses, including extra services on a course.
    pub extra_hops: usize,
    pub off_axis_segments: usize,
    pub station_hits: usize,
    pub track_overlaps: usize,
    pub false_crossings: usize,
    pub label_track_overlaps: usize,
    pub label_marker_overlaps: usize,
    pub label_label_overlaps: usize,
    /// Count a nonblank name once if a different station centre is closer
    /// to any row than the owner is to its closest row (ties within 1e-8
    /// cells are allowed), or if a marker of radius 0.2 or another track
    /// centreline intervenes between the owner marker and that nearest row.
    #[serde(default)]
    pub ambiguous_labels: usize,
    /// Interior angles below 90 degrees, including reversals.
    pub acute_angles: usize,
    pub wrong_station_order: usize,
    pub hard_violations: usize,
    /// Fraction of the drawn length on one of the eight allowed bearings.
    pub on_axis: f64,
    pub bends: usize,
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
    /// Distinct placed stations with at least one nonblank name.
    pub labelled: usize,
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
    /// Pairwise swaps on shared track and where services join or split.
    pub parallel_crossings: usize,
    /// Higher is better. A perfect drawing scores 100.
    pub score: f64,
}

// The soft budget is 100. Following a route matters most, then recognizing
// rings and spacing. A change of lane is less disruptive than a lost name.
// Each hard fault outweighs even the entire soft budget on a large network.
const HARD: f64 = 1000.0;
const BENDS: f64 = 18.0;
const TRANSFER_BENDS: f64 = 4.0;
const SHARP: f64 = 6.0;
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
    fn finish(&mut self) {
        self.hard_violations = self.missing_stations
            + self.missing_hops
            + self.extra_hops
            + self.off_axis_segments
            + self.station_hits
            + self.track_overlaps
            + self.false_crossings
            + self.label_track_overlaps
            + self.label_marker_overlaps
            + self.label_label_overlaps
            + self.ambiguous_labels
            + self.acute_angles
            + self.wrong_station_order;
        let per_hop = |count: usize| count as f64 / self.hops.max(1) as f64;
        // x/(1+x) keeps even large counts comparable without a flat cutoff.
        let cost = |x: f64| 1.0 - 1.0 / (1.0 + x.max(0.0));
        let coverage = self.labelled as f64 / self.stations.max(1) as f64;
        let missing = self.stations.saturating_sub(self.labelled) as f64 / self.stations.max(1) as f64;
        self.score = 100.0
            - HARD * self.hard_violations as f64
            - BENDS * cost(per_hop(self.bends))
            - TRANSFER_BENDS * cost(per_hop(self.bends_at_interchanges))
            - SHARP * cost(per_hop(self.bends_over_90))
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
    evaluate(None, graph, map, Options::default().text_size)
}

pub fn measure_network(network: &Network, graph: &Graph, map: &Map) -> Report {
    measure_with_text_size(network, graph, map, Options::default().text_size)
}

/// The map stores label baselines but does not store the chosen font size.
pub fn measure_with_text_size(network: &Network, graph: &Graph, map: &Map, text_size: f64) -> Report {
    evaluate(Some(network), graph, map, text_size)
}

type Pair = [usize; 2];
type Lines = BTreeSet<usize>;

fn pair(a: usize, b: usize) -> Pair {
    [a.min(b), a.max(b)]
}

#[derive(Default)]
struct Reference<'a> {
    ids: BTreeMap<&'a str, usize>,
    real: BTreeMap<usize, Point>,
    stops: BTreeMap<usize, Lines>,
    hops: BTreeMap<Pair, Lines>,
    // Middle station, then the two neighbours in either travel direction.
    turns: BTreeMap<(usize, Pair), Lines>,
    transfers: BTreeSet<Pair>,
    interchanges: BTreeSet<usize>,
    rings: BTreeSet<(usize, Vec<usize>)>,
    crossings: BTreeSet<(Pair, Pair)>,
}

impl<'a> Reference<'a> {
    fn new(network: Option<&'a Network>, graph: &Graph, map: &'a Map) -> Self {
        let mut r = Self::default();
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
            for (line, path) in paths {
                let path = Self::with_passed_stations(&neighbours, line, &path);
                for w in path.windows(2) {
                    r.hops.entry(pair(w[0], w[1])).or_default().insert(line);
                }
                r.add_path(line, &path);
            }
        } else {
            let mut stations = map.stations.iter();
            for n in &graph.nodes {
                if let Some(i) = n.station {
                    r.stops.insert(i, n.lines.iter().copied().collect());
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

    fn add_path(&mut self, line: usize, path: &[usize]) {
        let ring = path.len() >= 4 && path.first() == path.last();
        let mut transfers: Vec<_> = path.iter().copied().filter(|s| self.interchanges.contains(s)).collect();
        if ring {
            if let Some(&first) = transfers.first() {
                transfers.push(first);
            }
            self.turns.entry((path[0], pair(path[path.len() - 2], path[1]))).or_default().insert(line);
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
                self.add_path(l, &path);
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
    a[0].hypot(a[1])
}
fn near(a: Point, b: Point) -> bool {
    norm(sub(a, b)) <= EPS
}
fn valid(p: Point) -> bool {
    p.iter().all(|v| v.is_finite())
}
fn turn(a: Point, b: Point) -> f64 {
    cross(a, b).atan2(dot(a, b)).to_degrees()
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

enum Contact {
    None,
    Overlap,
    Point(Point),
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
    let positions: BTreeMap<_, _> = b.iter().enumerate().map(|(i, l)| (l, i)).collect();
    let common: Vec<_> = a.iter().filter(|l| lines.contains(l)).filter_map(|l| positions.get(l).copied()).collect();
    common.iter().enumerate().map(|(i, x)| common[..i].iter().filter(|&y| y > x).count()).sum()
}

fn runs(map: &Map, network: Option<&Network>, placed: &BTreeMap<usize, Point>, report: &mut Report) -> Vec<Run> {
    let lines: BTreeMap<_, _> =
        network.into_iter().flat_map(|net| net.lines.iter().enumerate()).map(|(i, l)| (l.id.as_str(), i)).collect();
    let lookup = |p| placed.iter().find_map(|(&i, &at)| near(p, at).then_some(i));
    let mut runs = Vec::new();
    for t in &map.tracks {
        let mut points = t.points.clone();
        points.dedup_by(|a, b| near(*a, *b));
        if points.len() < 2 || !points.iter().copied().all(valid) || t.lines.is_empty() {
            report.extra_hops += 1;
            continue;
        }
        let ends = [lookup(points[0]), lookup(points[points.len() - 1])];
        let first: Vec<_> = t
            .lines
            .iter()
            .map(|&i| {
                if network.is_none() {
                    return i;
                }
                map.lines.get(i).and_then(|l| lines.get(l.id.as_str())).copied().unwrap_or(usize::MAX)
            })
            .collect();
        runs.push(Run { points, ends, last: first.clone(), first });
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
                    if t.first.iter().copied().collect::<Lines>() != set {
                        return None;
                    }
                    let n = t.points.len();
                    if near(at, t.points[0]) {
                        Some((i, false, onward(t.points[1])))
                    } else {
                        near(at, t.points[n - 1]).then(|| (i, true, onward(t.points[n - 2])))
                    }
                });
                let Some((i, reverse, _)) = matches.min_by(|a, b| a.2.total_cmp(&b.2)) else { break };
                let mut next = runs.swap_remove(i);
                if reverse {
                    next.reverse()
                }
                report.parallel_crossings += inversions(&run.last, &next.first, &set);
                run.points.extend(next.points.into_iter().skip(1));
                run.last = next.last;
                run.ends[1] = next.ends[1];
            }
            run.reverse();
        }
        joined.push(run);
    }
    joined
}

fn evaluate(network: Option<&Network>, graph: &Graph, map: &Map, text_size: f64) -> Report {
    let r = Reference::new(network, graph, map);
    let mut placed = BTreeMap::new();
    for s in &map.stations {
        if let Some(&id) = r.ids.get(s.id.as_str()) {
            if valid(s.at) {
                placed.entry(id).or_insert(s.at);
            }
        }
    }
    let mut report = Report {
        stations: r.stops.len(),
        hops: r.hops.len(),
        missing_stations: r.stops.len().saturating_sub(placed.len()),
        ..Report::default()
    };
    let runs = runs(map, network, &placed, &mut report);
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
    let segments = measure_courses(&runs, &mut report);
    junctions(&r, &placed, &by_hop, &mut report);
    collisions(&r, map, &runs, &segments, &mut report);
    let names = labels(&r, &placed, map, &runs, &segments, text_size, &mut report);
    report.label_flips = label_flips(&r, &by_hop, &names);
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

fn bend(angle: f64, report: &mut Report) {
    if angle.abs() > EPS {
        report.bends += 1;
    }
    if angle.abs() > 90.0 + EPS {
        report.acute_angles += 1;
        report.bends_over_90 += 1;
    }
}

fn measure_courses(runs: &[Run], report: &mut Report) -> Vec<Stroke> {
    let mut strokes = Vec::new();
    let (mut total, mut straight) = (0.0, 0.0);
    let mut lengths = Vec::new();
    for (i, run) in runs.iter().enumerate() {
        let radius = run.radius();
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
                bend(turn(prev, v), report);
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

fn cyclic_order(mut rays: Vec<(usize, Point)>) -> Vec<usize> {
    rays.sort_by(|(i, a), (j, b)| a[1].atan2(a[0]).total_cmp(&b[1].atan2(b[0])).then(i.cmp(j)));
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
        let angle = turn(scale(left.outgoing(s), -1.0), right.outgoing(s));
        bend(angle, report);
        if angle.abs() > EPS && r.interchanges.contains(&s) && r.stops.get(&s).is_some_and(|stops| !stops.is_disjoint(lines)) {
            report.bends_at_interchanges += 1;
        }
        if lines.len() > 1 {
            let mut incoming = left.order(s);
            incoming.reverse();
            report.parallel_crossings += inversions(&incoming, &right.order(s), lines);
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
    let mut rays = BTreeMap::<usize, Vec<(usize, Point, Point)>>::new();
    for (&[a, b], run) in runs {
        if let (Some(&x), Some(&y)) = (r.real.get(&a), r.real.get(&b)) {
            for (s, t, v) in [(a, b, sub(y, x)), (b, a, sub(x, y))] {
                if norm(v) > EPS {
                    rays.entry(s).or_default().push((t, v, run.outgoing(s)));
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
    let mut rings = 0;
    for (line, path) in &r.rings {
        if let Some(error) = ring_error(path, runs, |s| r.stops.get(&s).is_some_and(|ls| ls.contains(line))) {
            report.ring_error += error;
            rings += 1;
        }
    }
    report.ring_error /= rings.max(1) as f64;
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

fn ring_error(path: &[usize], runs: &BTreeMap<Pair, &Run>, stops: impl Fn(usize) -> bool) -> Option<f64> {
    let mut vectors = Vec::new();
    let mut stations = Vec::new();
    for w in path.windows(2) {
        let run = runs.get(&pair(w[0], w[1]))?;
        if stops(w[0]) {
            stations.push(vectors.len());
        }
        let edges = run.points.windows(2);
        if run.ends[0] == Some(w[0]) {
            vectors.extend(edges.map(|p| sub(p[1], p[0])));
        } else {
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
    Some(cost(1.0).min(cost(-1.0)) + 22.5 * variation)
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

fn collisions(r: &Reference, map: &Map, runs: &[Run], strokes: &[Stroke], report: &mut Report) {
    let mut overlaps = BTreeSet::new();
    let mut intersections = BTreeMap::<Pair, Vec<Point>>::new();
    let mut hits = BTreeSet::new();
    for (i, a) in strokes.iter().enumerate() {
        let left = &runs[a.run];
        for (j, s) in map.stations.iter().enumerate() {
            if !a.bounds.intersects(Segment(s.at, s.at).bounds(MARKER)) {
                continue;
            }
            // A platform covers only the stopping lanes. Express lanes in
            // the same bundle pass beside it. A separate run still counts.
            let served = r.ids.get(s.id.as_str()).is_some_and(|id| {
                left.ends.contains(&Some(*id)) && r.stops.get(id).is_some_and(|ls| left.first.iter().any(|l| ls.contains(l)))
            });
            if !served && a.segment.distance(s.at) <= MARKER + a.radius + EPS {
                hits.insert((a.run, j));
            }
        }
        for b in &strokes[..i] {
            if !a.bounds.intersects(b.bounds) {
                continue;
            }
            let key = pair(a.run, b.run);
            match a.segment.contact(b.segment, a.radius + b.radius) {
                Contact::None => {}
                Contact::Overlap => {
                    overlaps.insert(key);
                }
                Contact::Point(p) => {
                    if a.run == b.run && a.part.abs_diff(b.part) == 1 {
                        continue;
                    }
                    let right = &runs[b.run];
                    let endpoint = |run: &Run| near(p, run.points[0]) || near(p, run.points[run.points.len() - 1]);
                    if a.run != b.run
                        && endpoint(left)
                        && endpoint(right)
                        && left.ends.iter().flatten().any(|&s| right.ends.contains(&Some(s)))
                    {
                        continue;
                    }
                    let points = intersections.entry(key).or_default();
                    if !points.iter().any(|&q| near(p, q)) {
                        points.push(p);
                    }
                }
            }
        }
    }
    report.station_hits = hits.len();
    report.track_overlaps = overlaps.len();
    // A real crossing explains one meeting, not every subsequent recrossing.
    for ([i, j], points) in intersections {
        report.false_crossings += points.len() - usize::from(real_crossing(r, &runs[i], &runs[j]));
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

fn em(c: char) -> f64 {
    match c as u32 {
        0x1100..=0x11ff
        | 0x2e80..=0xa4cf
        | 0xac00..=0xd7ff
        | 0xf900..=0xfaff
        | 0xfe30..=0xfe6f
        | 0xff01..=0xff60
        | 0x20000..=0x323af => 1.0,
        0x300..=0x36f | 0xfe00..=0xfe0f => 0.0,
        _ => 0.5,
    }
}

impl Row {
    fn new(label: &Label, line: usize, text: &str, size: f64) -> Option<Self> {
        let w = text.chars().map(em).sum::<f64>() * size;
        if text.trim().is_empty() || w <= 0.0 || !w.is_finite() {
            return None;
        }
        let (sin, cos) = label.angle.to_radians().sin_cos();
        let (x, y) = ([cos, sin], [-sin, cos]);
        let dx = match label.anchor {
            Anchor::Start => 0.5,
            Anchor::Middle => 0.0,
            Anchor::End => -0.5,
        };
        // Baseline with 0.8 em ascent, 0.2 em descent and 1.15 em line spacing.
        let center = add(label.at, add(scale(x, w * dx), scale(y, (line as f64 * 1.15 - 0.3) * size)));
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
    fn distance(&self, p: Point) -> f64 {
        let v = sub(p, self.center);
        (dot(v, self.x).abs() - self.half[0]).max(0.0).hypot((dot(v, self.y).abs() - self.half[1]).max(0.0))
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
fn ambiguous(id: usize, at: Point, closest: Point, rows: &[Row], map: &Map, runs: &[Run], strokes: &[Stroke]) -> bool {
    let gap = Segment(at, closest);
    let distance = norm(gap.vector());
    if distance <= EPS {
        return false;
    }
    // This also catches every intervening marker. To reach the open gap
    // beyond the owner's radius, an equal-radius marker must have its
    // centre closer to the text than the owner (by the triangle inequality).
    for station in &map.stations {
        if near(at, station.at) {
            continue;
        }
        if rows.iter().any(|row| row.distance(station.at) + EPS < distance) {
            return true;
        }
    }
    if distance <= MARKER + EPS {
        return false;
    }
    let visible = Segment(add(at, scale(gap.vector(), MARKER / distance)), closest);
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

struct Name {
    offset: Point,
    axis: Point,
}

fn label_flips(r: &Reference, runs: &BTreeMap<Pair, &Run>, names: &BTreeMap<usize, Name>) -> usize {
    // A corner or fork ends the straight stretch. Termini can still form
    // a pair with their neighbour. Never bridge a missing name or transfer.
    let mut arms = BTreeMap::<usize, Vec<Point>>::new();
    for (&[a, b], run) in runs {
        for s in [a, b] {
            arms.entry(s).or_default().push(run.outgoing(s));
        }
    }
    let ordinary = |s| {
        if r.interchanges.contains(&s) {
            return None;
        }
        match arms.get(&s)?.as_slice() {
            [_] => (),
            &[u, v] if turn(scale(u, -1.0), v).abs() <= EPS => (),
            _ => return None,
        }
        names.get(&s)
    };
    let mut changes = 0;
    for (&[a, b], run) in runs {
        let (Some(left), Some(right)) = (ordinary(a), ordinary(b)) else { continue };
        let same_line = run.first.iter().any(|l| {
            r.stops.get(&a).is_some_and(|lines| lines.contains(l)) && r.stops.get(&b).is_some_and(|lines| lines.contains(l))
        });
        let dir = sub(run.points[1], run.points[0]);
        if !same_line || run.points.windows(2).any(|w| turn(dir, sub(w[1], w[0])).abs() > EPS) {
            continue;
        }
        // Both offsets use the same travel direction, even on reversed tracks.
        let unit = scale(dir, 1.0 / norm(dir));
        let (u, v) = (cross(unit, left.offset), cross(unit, right.offset));
        let flipped = u.min(v) < -EPS && u.max(v) > EPS;
        changes += usize::from(flipped || cross(left.axis, right.axis).abs() > EPS);
    }
    changes
}

fn labels(
    r: &Reference,
    placed: &BTreeMap<usize, Point>,
    map: &Map,
    runs: &[Run],
    strokes: &[Stroke],
    size: f64,
    report: &mut Report,
) -> BTreeMap<usize, Name> {
    let mut names = BTreeMap::new();
    let mut rows: Vec<Vec<Row>> = Vec::new();
    for l in &map.labels {
        let text: Vec<_> = l.text.iter().enumerate().filter_map(|(i, s)| Row::new(l, i, s, size)).collect();
        if text.is_empty() {
            continue;
        }
        if let Some(&id) = r.ids.get(l.station.as_str()).filter(|id| placed.contains_key(id)) {
            let at = placed[&id];
            if let Some(row) = text.iter().min_by(|a, b| a.distance(at).total_cmp(&b.distance(at))) {
                names.entry(id).or_insert(Name { offset: sub(row.center, at), axis: row.x });
                report.ambiguous_labels += usize::from(ambiguous(id, at, row.closest(at), &text, map, runs, strokes));
            }
        }
        let tracks: Lines = strokes.iter().filter(|s| text.iter().any(|row| row.touches(s))).map(|s| s.run).collect();
        report.label_track_overlaps += tracks.len();
        report.label_marker_overlaps +=
            map.stations.iter().filter(|s| text.iter().any(|row| row.distance(s.at) < MARKER)).count();
        report.label_label_overlaps +=
            rows.iter().filter(|other| other.iter().any(|a| text.iter().any(|b| a.overlaps(b)))).count();
        rows.push(text);
    }
    report.labelled = names.len();
    report.horizontal_ratio = names.values().filter(|name| name.axis[1].abs() < EPS).count() as f64 / names.len().max(1) as f64;
    names
}

#[cfg(test)]
#[path = "quality_tests.rs"]
mod tests;
