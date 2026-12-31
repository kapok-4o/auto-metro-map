//! Fit water to a finished map. Only the water is allowed to move.

use crate::{
    graph::Graph,
    label::text_width,
    model::{Map, MapStation, Network, Options, Point},
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fmt::Write};

mod channel;
mod ribbon;
mod system;

/// Cartographic weight for a centre line without a surveyed width.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Width {
    Narrow,
    Wide,
}

/// Coordinates are [longitude, latitude] on input and grid cells on output.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Water {
    pub name: String,
    #[serde(default)]
    pub names: BTreeMap<String, String>,
    #[serde(flatten)]
    pub geometry: Geometry,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Geometry {
    River {
        points: Vec<Point>,
        /// Optional surveyed channel width. Omit for a main stem of unknown width.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        width_m: Option<f64>,
    },
    /// A graded, unsimplified OSM centre line.
    Channel {
        points: Vec<Point>,
        width: Width,
        /// Map output only. Names can repeat and an earlier reach can be omitted.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source_index: Option<usize>,
        /// Number of downstream segments omitted after an unsuccessful full fit.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        trim: Option<usize>,
    },
    Area {
        rings: Vec<Vec<Point>>,
    },
}

const LIMIT: usize = 6;
const MAX_POINTS: usize = 512;
// A bounded look-ahead keeps the search linear in the length of a reach.
const LOOK_AHEAD: usize = 48;

fn sub(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}

fn add(a: Point, b: Point) -> Point {
    [a[0] + b[0], a[1] + b[1]]
}

fn mul(p: Point, k: f64) -> Point {
    [p[0] * k, p[1] * k]
}

fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn cross(a: Point, b: Point) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

fn norm2(a: Point) -> f64 {
    dot(a, a)
}

fn distance(a: Point, b: Point) -> f64 {
    norm2(sub(a, b)).sqrt()
}

fn nearest(p: Point, a: Point, b: Point) -> Point {
    let v = sub(b, a);
    add(a, mul(v, (dot(sub(p, a), v) / norm2(v).max(1e-16)).clamp(0., 1.)))
}

fn length(path: &[Point]) -> f64 {
    path.windows(2).map(|e| distance(e[0], e[1])).sum()
}

// The half-open test counts a vertex once on a crossing and twice or zero
// times on a touch. The same convention is used for both drawings.
fn parity(track: &[Point], water: &[Point]) -> bool {
    let mut odd = false;
    for edge in track.windows(2) {
        let [a, b] = [edge[0], edge[1]];
        let v = sub(b, a);
        for w in water.windows(2) {
            let [c, d] = [w[0], w[1]];
            let u = sub(d, c);
            if (cross(v, sub(c, a)) > 0.) != (cross(v, sub(d, a)) > 0.)
                && (cross(u, sub(a, c)) > 0.) != (cross(u, sub(b, c)) > 0.)
            {
                odd = !odd;
            }
        }
    }
    odd
}

fn ray(p: Point, a: Point, b: Point) -> bool {
    (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + (p[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1])
}

fn inside(p: Point, path: &[Point]) -> bool {
    path.windows(2).fold(false, |v, w| v ^ ray(p, w[0], w[1]))
}

struct Frame<'a> {
    graph: &'a Graph,
    map: &'a Map,
    origin: Point,
    at: Vec<Point>,
    scale: f64,
    // A spanning forest lets us distinguish a station on the wrong bank
    // from a river end in the wrong track face.
    tree: Vec<(usize, usize, usize)>,
    chords: Vec<usize>,
    components: Vec<Vec<usize>>,
}

impl<'a> Frame<'a> {
    fn new(network: &Network, graph: &'a Graph, map: &'a Map) -> Option<Self> {
        let first = network.stations.get(graph.nodes.first()?.station?)?;
        if map.tracks.len() != graph.edges.len() {
            return None;
        }
        let mut at = vec![[f64::NAN; 2]; graph.nodes.len()];
        let mut adj = vec![vec![]; at.len()];
        let mut scales = Vec::new();
        let mut stations = map.stations.iter();
        for (i, node) in graph.nodes.iter().enumerate() {
            if node.station.is_some() {
                at[i] = stations.next()?.at;
            }
        }
        for (i, (e, t)) in graph.edges.iter().zip(&map.tracks).enumerate() {
            let [a, b] = e.ends;
            *at.get_mut(a)? = *t.points.first()?;
            *at.get_mut(b)? = *t.points.last()?;
            adj[a].push((b, i));
            adj[b].push((a, i));
            let metres = distance(graph.nodes[a].at, graph.nodes[b].at);
            if metres > 100. {
                scales.push(distance(at[a], at[b]) / metres);
            }
        }
        if at.iter().flatten().any(|v| !v.is_finite() || v.abs() > 1e7) {
            return None;
        }
        scales.sort_by(f64::total_cmp);
        let scale = scales.get(scales.len() / 2).copied().unwrap_or(0.001);
        let mut tree = Vec::new();
        let mut components = Vec::new();
        let mut seen = vec![false; at.len()];
        let mut used = vec![false; graph.edges.len()];
        for root in 0..at.len() {
            if seen[root] {
                continue;
            }
            seen[root] = true;
            let mut component = vec![root];
            let mut pos = 0;
            while pos < component.len() {
                let a = component[pos];
                pos += 1;
                for &(b, i) in &adj[a] {
                    if !seen[b] {
                        tree.push((a, b, i));
                        used[i] = true;
                        seen[b] = true;
                        component.push(b);
                    }
                }
            }
            components.push(component);
        }
        let chords = (0..used.len()).filter(|&i| !used[i]).collect();
        Some(Self { graph, map, origin: [first.lon, first.lat], at, scale, tree, chords, components })
    }

    fn project(&self, [lon, lat]: Point) -> Option<Point> {
        if !lon.is_finite() || !(-90.0..=90.0).contains(&lat) {
            return None;
        }
        let mut x = (lon % 360. - self.origin[0] % 360.) % 360.;
        if x.abs() > 180. {
            x -= x.signum() * 360.;
        }
        Some([x * 111_320. * crate::math::cos(self.origin[1].to_radians()), (self.origin[1] - lat) * 110_574.])
    }

    // Fit a local translation with inverse distance weights. A city-wide
    // scale keeps the tails moving outwards beyond the last stations.
    fn warp(&self, p: Point) -> Point {
        let mut sum = [0.; 2];
        let mut weight = 0.;
        for (node, &at) in self.graph.nodes.iter().zip(&self.at) {
            if node.station.is_none() {
                continue;
            }
            let d = sub(p, node.at);
            let w = 1. / crate::math::square(norm2(d) + 400_000.);
            sum = add(sum, mul(add(at, mul(d, self.scale)), w));
            weight += w;
        }
        mul(sum, 1. / weight)
    }

    fn differences(&self, source: &[Point], guide: &[Point]) -> Vec<bool> {
        self.graph
            .edges
            .iter()
            .zip(&self.map.tracks)
            .map(|(e, t)| {
                let original = e.ends.map(|n| self.graph.nodes[n].at);
                parity(&original, source) ^ parity(&t.points, guide)
            })
            .collect()
    }

    // Moving the river across a node toggles every incident edge. Once
    // one bank is fixed, tree edges determine all the other bank changes.
    fn changes(&self, delta: &[bool]) -> Vec<bool> {
        let mut flip = vec![false; self.at.len()];
        for &(a, b, i) in &self.tree {
            flip[b] = flip[a] ^ delta[i];
        }
        for nodes in &self.components {
            if nodes.iter().filter(|&&n| flip[n]).count() * 2 > nodes.len() {
                for &n in nodes {
                    flip[n] = !flip[n];
                }
            }
        }
        flip
    }

    // Edge parities alone cannot distinguish a component from its mirror.
    // Cast north for a west-east reach and west for a north-south reach.
    // Beyond either end an open curve does not define two banks.
    fn banks(&self, source: &[Point], guide: &[Point], closed: bool) -> Option<Vec<bool>> {
        if closed {
            return Some(self.graph.nodes.iter().zip(&self.at).map(|(n, &p)| inside(n.at, source) ^ inside(p, guide)).collect());
        }
        let span = sub(*source.last()?, source[0]);
        let axis = usize::from(span[1].abs() > span[0].abs());
        let side = |p: Point, line: &[Point]| {
            let last = line.last()?;
            if (p[axis] - line[0][axis]) * (p[axis] - last[axis]) >= 0. {
                return None;
            }
            let mut q = p;
            q[1 - axis] = -1e9;
            Some(parity(&[p, q], line))
        };
        let mut flip = self.changes(&self.differences(source, guide));
        for component in &self.components {
            let mut phase = None;
            for &i in component {
                let node = &self.graph.nodes[i];
                if node.station.is_none() {
                    continue;
                }
                if let (Some(a), Some(b)) = (side(node.at, source), side(self.at[i], guide)) {
                    let change = a ^ b ^ flip[i];
                    if phase.is_some_and(|v| v != change) {
                        return None;
                    }
                    phase = Some(change);
                }
            }
            if phase == Some(true) {
                for &i in component {
                    flip[i] = !flip[i];
                }
            }
        }
        Some(flip)
    }

    fn cycles(&self, delta: &[bool]) -> Vec<bool> {
        let flip = self.changes(delta);
        self.chords
            .iter()
            .map(|&i| {
                let [a, b] = self.graph.edges[i].ends;
                delta[i] ^ flip[a] ^ flip[b]
            })
            .collect()
    }

    // For an open reach, moving an end across a track changes which cycles
    // surround it. Match complementary sets at the two ends, closest first.
    fn ends(&self, guide: &mut [Point], delta: &[bool]) -> Option<()> {
        let last = guide.len() - 1;
        let wanted = self.cycles(delta);
        let mut choices = BTreeMap::<Vec<bool>, (f64, Point)>::new();
        let mut best = None;
        let mut cost = f64::INFINITY;
        for index in [0, last] {
            let p = guide[index];
            let mut candidates = vec![p];
            if wanted.contains(&true) || self.at.iter().any(|&q| distance(p, q) < 0.42) {
                for w in self.map.tracks.iter().flat_map(|t| t.points.windows(2)) {
                    let q = nearest(p, w[0], w[1]);
                    let v = sub(w[1], w[0]);
                    let u = mul(v, 1. / norm2(v).sqrt().max(1e-8));
                    let middle = add(q, mul(sub(mul(add(w[0], w[1]), 0.5), q), 0.35));
                    for sign in [-1., 1.] {
                        candidates.push(add(middle, mul([-u[1], u[0]], 0.46 * sign)));
                    }
                }
                candidates.sort_by(|&a, &b| norm2(sub(a, p)).total_cmp(&norm2(sub(b, p))));
            }
            for &q in candidates.iter().take(128) {
                let d = norm2(sub(p, q));
                if d >= cost {
                    break;
                }
                if self.at.iter().any(|&s| distance(q, s) < 0.41) {
                    continue;
                }
                let toggles: Vec<_> = self.map.tracks.iter().map(|t| parity(&t.points, &[p, q])).collect();
                let mut key = self.cycles(&toggles);
                if index == 0 {
                    choices.entry(key).or_insert((d, q));
                } else {
                    for (k, &v) in key.iter_mut().zip(&wanted) {
                        *k ^= v;
                    }
                    if let Some(&(extra, r)) = choices.get(&key) {
                        if d + extra < cost {
                            best = Some((r, q));
                            cost = d + extra;
                        }
                    }
                }
            }
        }
        let (a, b) = best?;
        guide[0] = a;
        guide[last] = b;
        Some(())
    }
}

// Give a shortcut a choice of which side to pass on. A circuit about a
// misplaced station reverses its bank. The shortcut search can cut across
// the circuit, but cannot cut the station off again.
fn detours(guide: &[Point], pins: &[Point], flips: &[bool]) -> Vec<Point> {
    let mut events = Vec::new();
    for (k, (&p, &flip)) in pins.iter().zip(flips).enumerate() {
        let Some((i, q)) = guide
            .windows(2)
            .enumerate()
            .map(|(i, w)| (i, nearest(p, w[0], w[1])))
            .min_by(|a, b| norm2(sub(a.1, p)).total_cmp(&norm2(sub(b.1, p))))
        else {
            continue;
        };
        if flip || distance(q, p) < 0.52 {
            events.push((i, q, k));
        }
    }
    events.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| norm2(sub(a.1, guide[a.0])).total_cmp(&norm2(sub(b.1, guide[b.0])))));
    let mut events = events.into_iter().peekable();
    let mut result = Vec::new();
    for (i, &a) in guide.iter().enumerate() {
        result.push(a);
        while let Some((_, q, k)) = events.next_if(|e| e.0 == i) {
            let p = pins[k];
            let v = sub(q, p);
            let heading = sub(guide[i + 1], a);
            let radius =
                pins.iter().enumerate().filter(|(j, _)| *j != k).map(|(_, &s)| 0.48 * distance(p, s)).fold(0.57, f64::min);
            let out = if norm2(v) > 1e-12 { v } else { [-heading[1], heading[0]] };
            let out = mul(out, radius / norm2(out).sqrt().max(1e-8));
            let mut side = [-out[1], out[0]];
            if dot(side, heading) > 0. {
                side = mul(side, -1.);
            }
            result.push(q);
            result.push(add(p, out));
            if flips[k] {
                result.extend([add(p, side), sub(p, out), sub(p, side), add(p, out)]);
            }
            result.push(q);
        }
    }
    result.dedup();
    result
}

fn elbows(a: Point, b: Point) -> [Point; 4] {
    let [x, y] = sub(b, a);
    let d = x.abs().min(y.abs());
    let diag = [d * x.signum(), d * y.signum()];
    [add(a, diag), sub(b, diag), [a[0], b[1]], [b[0], a[1]]]
}

#[derive(Clone, Copy)]
struct Step {
    cost: f64,
    from: usize,
    corner: Point,
}

fn turn(a: Point, b: Point) -> f64 {
    let cos = dot(a, b) / (norm2(a) * norm2(b)).sqrt().max(1e-12);
    if cos > 0.99 {
        0.
    } else if cos > 0.4 {
        0.52
    } else if cos > -0.1 {
        1.2
    } else {
        5.
    }
}

// Each arc of the acyclic search graph is a straight run or two runs
// joined by an elbow. A replacement is legal iff the lens between it and
// the reference path has even winding at every node.
fn simplify(path: &[Point], pins: &[Point], earlier: &[Reach]) -> Option<Vec<Point>> {
    if path.len() < 2 || path.len() > 1200 {
        return None;
    }
    let mut prefix = vec![vec![false; pins.len()]];
    for e in path.windows(2) {
        let mut bits = prefix.last()?.clone();
        for (v, &p) in bits.iter_mut().zip(pins) {
            *v ^= ray(p, e[0], e[1]);
        }
        prefix.push(bits);
    }
    let mut steps = vec![Step { cost: f64::INFINITY, from: 0, corner: path[0] }; path.len()];
    steps[0].cost = 0.;
    let mut nearby = Vec::new();
    let mut candidates = Vec::new();
    for (i, &a) in path.iter().enumerate() {
        if !steps[i].cost.is_finite() {
            continue;
        }
        let mut lo = a;
        let mut hi = a;
        let before = if steps[i].corner == a { path[steps[i].from] } else { steps[i].corner };
        for j in i + 1..path.len().min(i + 1 + LOOK_AHEAD) {
            let b = path[j];
            for k in 0..2 {
                lo[k] = lo[k].min(b[k]);
                hi[k] = hi[k].max(b[k]);
            }
            let base = steps[i].cost + distance(a, b);
            // All four elbows lie in the end points' bounding box. Expand
            // the local station list in blocks as the chord gets longer.
            if (j - i - 1).is_multiple_of(12) {
                let mut min = lo;
                let mut max = hi;
                for p in &path[j..path.len().min(j + 12)] {
                    for k in 0..2 {
                        min[k] = min[k].min(p[k]);
                        max[k] = max[k].max(p[k]);
                    }
                }
                candidates.clear();
                candidates.extend(pins.iter().enumerate().filter_map(|(k, &[x, y])| {
                    (x >= min[0] - 0.54 && y >= min[1] - 0.54 && x <= max[0] + 0.54 && y <= max[1] + 0.54).then_some(k)
                }));
            }
            if base >= steps[j].cost || a == b {
                continue;
            }
            nearby.clear();
            nearby.extend(candidates.iter().copied().filter(|&k| {
                let [x, y] = pins[k];
                x >= lo[0] - 0.54 && y >= lo[1] - 0.54 && x <= hi[0] + 0.54 && y <= hi[1] + 0.54
            }));
            for c in elbows(a, b) {
                let (l, r) = (distance(a, c), distance(c, b));
                let first = if l < 1e-8 { b } else { c };
                let mut cost = steps[i].cost + l + r;
                if i != 0 {
                    cost += turn(sub(a, before), sub(first, a));
                }
                if l.min(r) > 1e-8 {
                    cost += turn(sub(c, a), sub(b, c)) + (0.65 - l.min(r)).max(0.);
                }
                if cost >= steps[j].cost {
                    continue;
                }
                let mut clear: f64 = 0.54;
                for &k in &nearby {
                    let p = pins[k];
                    if prefix[i][k] ^ prefix[j][k] ^ ray(p, a, c) ^ ray(p, c, b) {
                        clear = 0.;
                        break;
                    }
                    clear = clear.min(distance(p, nearest(p, a, c))).min(distance(p, nearest(p, c, b)));
                    if clear < 0.21 {
                        break;
                    }
                }
                if clear < 0.21 {
                    continue;
                }
                cost += 155. * crate::math::square((0.49 - clear).max(0.));
                // Keep recognisable bends even when no station separates them.
                let mut deviation: f64 = 0.;
                for &p in &path[i + 1..j] {
                    let d = distance(p, nearest(p, a, c)).min(distance(p, nearest(p, c, b)));
                    deviation = deviation.max(d);
                }
                cost += 0.65 * crate::math::square(deviation);
                if cost >= steps[j].cost {
                    continue;
                }
                for reach in earlier {
                    for e in reach.drawn.windows(2) {
                        let axis = sub(e[1], e[0]);
                        for (x, y) in [(a, c), (c, b)] {
                            if cross(axis, sub(x, e[0])) * cross(axis, sub(y, e[0])) < -1e-8
                                && cross(sub(y, x), sub(e[0], x)) * cross(sub(y, x), sub(e[1], x)) < -1e-8
                            {
                                cost += 25.;
                            }
                        }
                    }
                }
                if cost < steps[j].cost {
                    steps[j] = Step { cost, from: i, corner: c };
                }
            }
        }
    }
    let mut j = path.len() - 1;
    if !steps[j].cost.is_finite() {
        return None;
    }
    let mut result = vec![path[j]];
    while j > 0 {
        let s = steps[j];
        for p in [s.corner, path[s.from]] {
            let last = *result.last()?;
            if distance(last, p) < 1e-8 {
                continue;
            }
            if result.len() > 1 && turn(sub(last, result[result.len() - 2]), sub(p, last)) == 0. {
                result.pop();
            }
            result.push(p);
        }
        j = s.from;
    }
    result.reverse();
    Some(result)
}

struct Reach {
    source: Vec<Point>,
    drawn: Vec<Point>,
}

fn foot(p: Point, line: &[Point]) -> Option<(Point, Point)> {
    line.windows(2)
        .map(|e| (nearest(p, e[0], e[1]), sub(e[1], e[0])))
        .min_by(|a, b| norm2(sub(a.0, p)).total_cmp(&norm2(sub(b.0, p))))
}

// A canal can leave and rejoin the same river. Restore the common ends
// after simplification and keep the intervening channels on separate sides.
fn separate(mut at: Point, p: Point, end: bool, earlier: &[Reach]) -> Point {
    for reach in earlier {
        let Some((q, v)) = foot(p, &reach.source) else { continue };
        if distance(p, q) > 950. {
            continue;
        }
        let Some((t, u)) = foot(at, &reach.drawn) else { continue };
        if end && distance(p, q) < 55. {
            return t;
        }
        let side = cross(v, sub(p, q)).signum();
        let normal = mul([-u[1], u[0]], side / norm2(u).sqrt().max(1e-9));
        if distance(at, t) < 2. && dot(normal, sub(at, t)) < 0.85 {
            at = add(t, mul(normal, 0.85));
        }
    }
    at
}

impl Frame<'_> {
    // A bypass that splits off and rejoins nearby can follow a parallel
    // course. Intersect neighbouring offset lines at each original bend.
    fn parallel(&self, source: &[Point], main: &Reach) -> Option<Vec<Point>> {
        let ends = [source[0], *source.last()?];
        for p in ends {
            if distance(p, foot(p, &main.source)?.0) > 55. {
                return None;
            }
        }
        let mut side = 0.;
        for &p in source {
            let (q, v) = foot(p, &main.source)?;
            if distance(p, q) > 1500. {
                return None;
            }
            side += cross(v, sub(p, q)).signum();
        }
        let [a, b] = ends.map(|p| self.warp(p));
        let (a, _) = foot(a, &main.drawn)?;
        let (b, _) = foot(b, &main.drawn)?;
        let segment = |p| main.drawn.windows(2).position(|w| distance(p, nearest(p, w[0], w[1])) < 1e-7);
        let (i, j) = (segment(a)?, segment(b)?);
        let mut spine = vec![a];
        if i < j {
            spine.extend(&main.drawn[i + 1..=j]);
        }
        if j < i {
            spine.extend(main.drawn[j + 1..=i].iter().rev().copied());
            side = -side;
        }
        spine.push(b);
        let mut offsets = vec![];
        for w in spine.windows(2) {
            let v = sub(w[1], w[0]);
            let d = norm2(v).sqrt();
            if d < 0.6 {
                return None;
            }
            offsets.push(mul([-v[1], v[0]], side.signum() / d));
        }
        // The nearest station on the island side limits each offset.
        // A long leg can open out again once it has passed the last stop.
        for width in [0.9_f64, 0.65, 0.45, 0.28, 0.16] {
            let mut gaps = vec![width; offsets.len()];
            let mut last_stop = 0_f64;
            for (k, w) in spine.windows(2).enumerate() {
                for &p in &self.at {
                    let q = nearest(p, w[0], w[1]);
                    let d = distance(p, q);
                    if dot(sub(p, q), offsets[k]) > 0. && d < width + 0.3 {
                        gaps[k] = gaps[k].min((d - 0.28).max(0.16));
                        if k + 1 == offsets.len() {
                            last_stop = last_stop.max(distance(q, w[0]));
                        }
                    }
                }
            }
            let mut path = vec![a, add(a, mul(offsets[0], gaps[0]))];
            for (k, w) in offsets.windows(2).enumerate() {
                let determinant = cross(w[0], w[1]);
                if determinant.abs() < 1e-8 {
                    return None;
                }
                let delta = sub(mul(w[1], gaps[k]), mul(w[0], gaps[k + 1]));
                path.push(add(spine[k + 1], mul([delta[1], -delta[0]], 1. / determinant)));
            }
            let normal = *offsets.last()?;
            let mut gap = *gaps.last()?;
            let prev = spine[spine.len() - 2];
            let len = distance(prev, b);
            if width > gap + 0.2 && len > last_stop + 5. {
                let dir = mul(sub(b, prev), 1. / len);
                let start = add(prev, mul(dir, last_stop + 2.));
                path.push(add(start, mul(normal, gap)));
                path.push(add(add(start, mul(dir, width - gap)), mul(normal, width)));
                gap = width;
            }
            path.extend([add(b, mul(normal, gap)), b]);
            if path.windows(3).any(|w| dot(sub(w[1], w[0]), sub(w[2], w[1])) < -1e-7)
                || path.windows(2).any(|w| self.at.iter().any(|&p| distance(p, nearest(p, w[0], w[1])) < 0.23))
            {
                continue;
            }
            if !self.differences(source, &path).contains(&true)
                && self.banks(source, &path, false).is_some_and(|v| !v.contains(&true))
            {
                return Some(path);
            }
        }
        None
    }

    fn project_line(&self, points: &[Point], closed: bool) -> Option<Vec<Point>> {
        if !(2..=MAX_POINTS).contains(&points.len()) {
            return None;
        }
        let mut source: Vec<_> = points.iter().map(|&p| self.project(p)).collect::<Option<_>>()?;
        source.dedup();
        if source.len() < 2 {
            return None;
        }
        if closed && source.first() != source.last() {
            source.push(source[0]);
        }
        Some(source)
    }

    fn fit(&self, source: &[Point], closed: bool, earlier: &[Reach]) -> Option<Vec<Point>> {
        for reach in earlier {
            if let Some(path) = self.parallel(source, reach) {
                return Some(path);
            }
        }
        let mut guide = Vec::new();
        for e in source.windows(2) {
            let n = (distance(e[0], e[1]) / 750.).ceil().clamp(1., 64.) as usize;
            for i in 0..n {
                let raw = add(e[0], mul(sub(e[1], e[0]), i as f64 / n as f64));
                let p = separate(self.warp(raw), raw, guide.is_empty(), earlier);
                if guide.last().is_none_or(|&q| distance(p, q) > 0.34) {
                    guide.push(p);
                }
            }
            if guide.len() > MAX_POINTS {
                return None;
            }
        }
        let end = *source.last()?;
        guide.push(separate(self.warp(end), end, true, earlier));
        if length(&guide) < 2.5 {
            return None;
        }
        if !closed {
            let delta = self.differences(source, &guide);
            self.ends(&mut guide, &delta)?;
        }
        let flips = self.banks(source, &guide, closed)?;
        let mut path = simplify(&detours(&guide, &self.at, &flips), &self.at, earlier)?;
        if closed {
            // The first interpolated sample and the projected end can
            // differ by a few bits. Check exactly the ring the renderer rounds.
            let start = *path.first()?;
            if distance(start, *path.last()?) > 1e-7 {
                return None;
            }
            *path.last_mut()? = start;
        }
        if path.len() < 2 || self.differences(source, &path).contains(&true) || self.banks(source, &path, closed)?.contains(&true)
        {
            return None;
        }
        if closed {
            let area = path.windows(2).map(|e| cross(e[0], e[1])).sum::<f64>().abs() / 2.;
            if area < 1. || area / length(&path) < 0.18 {
                return None;
            }
        }
        Some(path)
    }

    // A station-sized hole can be too small to survive resampling. Only
    // substitute a compact island if it fits entirely inside drawn water
    // and preserves the original ring's node and crossing tests.
    fn island(&self, source: &[Point], drawn: &[Vec<Point>]) -> Option<Vec<Point>> {
        let i = self.graph.nodes.iter().position(|n| n.station.is_some() && inside(n.at, source))?;
        let p = self.at[i];
        if !in_water(p, drawn) {
            return None;
        }
        let shore = drawn.iter().flat_map(|r| r.windows(2)).map(|w| distance(p, nearest(p, w[0], w[1])));
        let neighbours = self.at.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, &q)| distance(p, q) * 0.5);
        let r = shore.chain(neighbours).fold(0.5, f64::min) * 0.9;
        if r < 0.32 {
            return None;
        }
        let d = r * (std::f64::consts::SQRT_2 - 1.);
        let ring = [[r, d], [d, r], [-d, r], [-r, d], [-r, -d], [-d, -r], [d, -r], [r, -d], [r, d]].map(|v| add(p, v)).to_vec();
        if self.banks(source, &ring, true)?.contains(&true) || self.differences(source, &ring).contains(&true) {
            return None;
        }
        Some(ring)
    }

    fn area(&self, rings: &[Vec<Point>], budget: usize) -> Option<Vec<Vec<Point>>> {
        // A prefix cannot establish even-odd fill. Skip an oversized face
        // instead of guessing what its unexamined rings contain.
        if rings.len() > 12 {
            return None;
        }
        let mut source = Vec::new();
        for ring in rings.iter().filter(|r| r.len() >= 3) {
            let projected = self.project_line(ring, true)?;
            source.push(projected);
        }
        // Consider enclosing shores before their holes, independent of
        // winding and input order. Give station-bearing rings first use
        // of the remaining budget.
        let mut order: Vec<_> = source
            .iter()
            .map(|ring| {
                let important = self.graph.nodes.iter().any(|n| n.station.is_some() && inside(n.at, ring));
                let area = ring.windows(2).map(|w| cross(w[0], w[1])).sum::<f64>().abs();
                (important, area, ring)
            })
            .collect();
        order.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.total_cmp(&a.1)));
        let mut drawn = Vec::new();
        for (important, _, ring) in order {
            if drawn.len() == budget {
                break;
            }
            if let Some(path) = self.fit(ring, true, &[]).or_else(|| if important { self.island(ring, &drawn) } else { None }) {
                drawn.push(path);
            }
        }
        let mut stations = self.graph.nodes.iter().filter(|n| n.station.is_some()).zip(&self.map.stations);
        if drawn.is_empty() || stations.any(|(n, s)| in_water(n.at, &source) != in_water(s.at, &drawn)) {
            return None;
        }
        Some(drawn)
    }
}

fn in_water(p: Point, rings: &[Vec<Point>]) -> bool {
    rings.iter().fold(false, |odd, ring| odd ^ inside(p, ring))
}

/// Return background geometry without changing any part of the layout.
pub fn place(network: &Network, graph: &Graph, map: &Map, options: &Options) -> Vec<Water> {
    if network.water.is_empty() {
        return Vec::new();
    }
    let Some(frame) = Frame::new(network, graph, map) else { return Vec::new() };
    let mut result = Vec::new();
    let mut budget = LIMIT;
    let mut earlier = Vec::new();
    let pen = channel_pen(0.16 * map.pen_scale(), options.style);
    let mut channels = system::route(&frame, &network.water, pen);
    for (index, item) in network.water.iter().take(32).enumerate() {
        if budget == 0 && !matches!(item.geometry, Geometry::Channel { .. }) {
            continue;
        }
        let geometry = match &item.geometry {
            Geometry::Channel { .. } => {
                let Some(channel) = channels.remove(&index) else { continue };
                channel
            }
            Geometry::River { points, width_m } => {
                if width_m.is_some_and(|w| !w.is_finite() || w < 8.) {
                    continue;
                }
                let Some(source) = frame.project_line(points, false) else { continue };
                let Some(drawn) = frame.fit(&source, false, &earlier) else { continue };
                earlier.push(Reach { source, drawn: drawn.clone() });
                let points = drawn;
                budget -= 1;
                Geometry::River { points, width_m: *width_m }
            }
            Geometry::Area { rings } => {
                let Some(rings) = frame.area(rings, budget) else { continue };
                budget -= rings.len();
                Geometry::Area { rings }
            }
        };
        let name = item.names.get(&options.language).filter(|n| !n.trim().is_empty()).unwrap_or(&item.name);
        result.push(Water { name: name.clone(), names: item.names.clone(), geometry });
    }
    result
}

// Keep full reaches for bank and crossing checks. Only the painted river
// and its name are clipped. A straight run needs at most one interval:
// a gap along the same straight line already takes the shortest course.
fn visible_reaches(line: &[Point], stations: &[MapStation], [min, max]: [Point; 2]) -> Vec<Vec<Point>> {
    const MARGIN: f64 = 2.75;
    const MAX_GAP: f64 = 6.;
    let mut result = Vec::new();
    let mut current = Vec::new();
    let mut previous = 0;
    let mut gap = 0.;
    for (i, &[a, b]) in line.array_windows().enumerate() {
        let len = distance(a, b);
        if !len.is_finite() {
            return Vec::new();
        }
        if len < 1e-9 {
            continue;
        }
        let u = mul(sub(b, a), 1. / len);
        let (mut lo, mut hi) = (len, 0_f64);
        // Intersect with each station disk analytically. Both endpoints
        // can be far away even when the run passes right beside a stop.
        for station in stations {
            let v = sub(station.at, a);
            let across = cross(u, v);
            if across.abs() >= MARGIN || !across.is_finite() {
                continue;
            }
            let t = dot(u, v);
            let half = (MARGIN * MARGIN - across * across).sqrt();
            if t + half > 0. && t - half < len {
                lo = lo.min((t - half).max(0.));
                hi = hi.max((t + half).min(len));
            }
        }
        if lo >= hi {
            gap += len;
            continue;
        }
        let start = if lo == 0. { a } else { add(a, mul(u, lo)) };
        let end = if hi == len { b } else { add(a, mul(u, hi)) };
        if let Some(&last) = current.last() {
            let inside = |p: Point| (0..2).all(|k| (min[k]..=max[k]).contains(&p[k]));
            let intermediate = &line[previous + 1..=i];
            // Keep original bends between two approaches inside the page.
            // A distant excursion can remain split at the station margin.
            let on_page = inside(last) && inside(start) && intermediate.iter().copied().all(inside);
            if !on_page && gap + lo > MAX_GAP && gap + lo > distance(last, start) + 0.5 {
                result.push(std::mem::take(&mut current));
            } else {
                current.pop();
                current.extend_from_slice(intermediate);
            }
        }
        if current.is_empty() {
            current.push(start);
        }
        current.push(end);
        previous = i;
        gap = len - hi;
    }
    if !current.is_empty() {
        result.push(current);
    }
    result
}

fn draw_path(d: &mut String, line: &[Point], scale: f64, closed: bool) {
    if line.len() < 2 || line.iter().flatten().any(|v| !v.is_finite() || v.abs() > 1e7) {
        return;
    }
    // Start a ring halfway down an edge so its closing corner is rounded too.
    let mut ring = Vec::new();
    let line = if closed && line.len() > 3 && line.first() == line.last() {
        let mid = mul(add(line[0], line[1]), 0.5);
        ring.push(mid);
        ring.extend_from_slice(&line[1..]);
        ring.push(mid);
        &ring
    } else {
        line
    };
    let [x, y] = mul(line[0], scale);
    let _ = write!(d, "M{x:.3} {y:.3}");
    for w in line.windows(3) {
        let b = w[1];
        let cut = |p| add(b, mul(sub(p, b), (0.32 / distance(p, b).max(1e-9)).min(0.42)));
        let [u, v] = mul(cut(w[0]), scale);
        let [x, y] = mul(b, scale);
        let [a, b] = mul(cut(w[2]), scale);
        let _ = write!(d, "L{u:.3} {v:.3}Q{x:.3} {y:.3} {a:.3} {b:.3}");
    }
    let [x, y] = mul(line[line.len() - 1], scale);
    let _ = write!(d, "L{x:.3} {y:.3}");
    if closed {
        d.push('Z');
    }
}

fn channel_pen(pitch: f64, style: crate::Style) -> f64 {
    if style == crate::Style::Schematic {
        pitch / 1.25
    } else {
        pitch
    }
}

pub(crate) fn palette(dark: bool) -> (&'static str, &'static str) {
    if dark {
        ("#1d3442", "#8fbccd")
    } else {
        ("#d9e9ee", "#4f7f92")
    }
}

// Test the final, marker-adjusted name against the rounded river, in map cells.
pub(crate) fn river_bands(map: &Map, unit: f64) -> Vec<(Vec<Point>, f64)> {
    map.water
        .iter()
        .filter_map(|feature| {
            let (points, band) = match &feature.geometry {
                Geometry::Channel { points, width, .. } => (points, unit * width.factor()),
                Geometry::River { points, .. } => (points, unit * Width::Wide.factor()),
                Geometry::Area { .. } => return None,
            };
            let path =
                if points.len() < 2 { return None } else { ribbon::sample(points, band).unwrap_or_else(|| points.clone()) };
            Some((path, band * 0.5))
        })
        .collect()
}

// Survey reaches retain their source names and indices for bank checks.
// Only abbreviate at the end of a shared river name. A common word like
// "River" or a partial place name does not identify the same waterway.
fn river_title<'a>(name: &'a str, water: &[Water]) -> &'a str {
    let name = name.trim();
    for (i, ch) in name.char_indices().skip(1) {
        if !matches!(ch, '江' | '河' | '溪' | '川') {
            continue;
        }
        let head = &name[..i + ch.len_utf8()];
        if water.iter().any(|other| {
            other.name.trim() != name && other.name.trim().starts_with(head) && !matches!(other.geometry, Geometry::Area { .. })
        }) {
            return head;
        }
    }
    if name.contains("分叉") || name.contains("支叉") {
        ""
    } else {
        name
    }
}

pub(crate) fn render(
    map: &Map,
    [scale, width, size, left, top, right, bottom]: [f64; 7],
    dark: bool,
    escape: fn(&str) -> String,
    clear: impl Fn(Point, Point) -> bool,
    used: &mut Vec<(Point, Point)>,
) -> String {
    if map.water.is_empty() {
        return String::new();
    }
    let schematic = map.style == crate::Style::Schematic;
    let u = width / 1.25;
    let cap = if schematic { "round" } else { "butt" };
    let band = if schematic { 3.2 * u } else { width * 2.6 };
    let (color, ink) = if schematic {
        palette(dark)
    } else if map.style == crate::Style::Transit {
        if dark {
            ("#213f54", "#a5d4e8")
        } else {
            ("#cdeaf7", "#386e86")
        }
    } else if dark {
        ("#203d51", "#8fbdd3")
    } else {
        ("#dceff8", "#4a7b93")
    };
    // Clip the painted strokes and filled rings together. The full paths
    // remain available for bank and crossing checks in grid coordinates.
    let mut out = format!(
        r#"<g id="water" clip-path="url(#water-clip)" stroke-linecap="{cap}" stroke-linejoin="round"><clipPath id="water-clip"><rect x="{left:.3}" y="{top:.3}" width="{:.3}" height="{:.3}"/></clipPath>"#,
        right - left,
        bottom - top
    );
    let mut labels = String::new();
    let mut named = Vec::new();
    let size = if schematic { 1.2 * map.labels.first().map_or(size, |l| l.size(size)) } else { size * 0.78 };
    for feature in &map.water {
        let title = river_title(&feature.name, &map.water);
        let mut d = String::new();
        match &feature.geometry {
            Geometry::Area { rings } => {
                for r in rings {
                    draw_path(&mut d, r, scale, true);
                }
                let _ = write!(out, r#"<path fill="{color}" fill-rule="evenodd" d="{d}"/>"#);
            }
            Geometry::Channel { points, width: grade, source_index, .. } => {
                let band = channel_pen(width, map.style) * grade.factor();
                let mut line = points.clone();
                if line.len() < 2 {
                    continue;
                }
                for i in [0, line.len() - 1] {
                    let p = line[i];
                    let v = ribbon::unit(sub(p, line[if i == 0 { 1 } else { i - 1 }]));
                    if !(0..2).any(|j| {
                        v[j].abs() > 1e-8
                            && map.tracks.iter().flat_map(|t| &t.points).all(|q| (p[j] - q[j]) * v[j].signum() >= 2. - 1e-7)
                    }) {
                        continue;
                    }
                    let a = mul(p, scale);
                    let t = (0..2)
                        .filter(|&j| v[j].abs() > 1e-8)
                        .map(|j| {
                            let edge = if v[j] > 0. { [right, bottom] } else { [left, top] };
                            (edge[j] - a[j]) / v[j]
                        })
                        .fold(f64::INFINITY, f64::min);
                    let b = add(a, mul(v, t));
                    if t > 0. && clear(a, b) {
                        line[i] = mul(b, 1. / scale)
                    }
                }
                let Some(mut runs) = ribbon::paint(&mut d, &line, scale, band) else { continue };
                let (color, ink) = if dark { (color, ink) } else { palette(false) };
                let index = source_index.unwrap_or_default();
                let _ = write!(
                    out,
                    r#"<path data-source="{index}" fill="none" stroke="{color}" stroke-width="{band:.5}" stroke-linecap="round" d="{d}"/>"#
                );
                if matches!(grade, Width::Narrow) || title.trim().is_empty() || named.contains(&title) {
                    continue;
                }
                let size = if schematic { size } else { size.min(band * 0.56) };
                let spacing = 0.34 * size;
                let span = text_width(title, size) + spacing * title.chars().count() as f64;
                runs.sort_by(|[a, b], [c, d]| distance(*c, *d).total_cmp(&distance(*a, *b)));
                'runs: for [mut a, mut b] in runs {
                    if a[0] > b[0] + 1e-7 || ((a[0] - b[0]).abs() < 1e-7 && a[1] < b[1]) {
                        std::mem::swap(&mut a, &mut b)
                    }
                    let room = distance(a, b) - span - 2. * size;
                    if room < 0. {
                        continue;
                    }
                    let u = ribbon::unit(sub(b, a));
                    let half = [u[0].abs() * span + u[1].abs() * size * 1.5, u[1].abs() * span + u[0].abs() * size * 1.5]
                        .map(|x| x * 0.5);
                    for j in 0..=64 {
                        let center = add(
                            mul(add(a, b), 0.5),
                            mul(u, room * f64::from((j + 1) / 2) / 64. * if j % 2 == 0 { 1. } else { -1. }),
                        );
                        let (lo, hi) = (sub(center, half), add(center, half));
                        if lo[0] < left
                            || lo[1] < top
                            || hi[0] > right
                            || hi[1] > bottom
                            || !clear(lo, hi)
                            || used.iter().any(|(p, q)| (0..2).all(|k| lo[k] < q[k] && hi[k] > p[k]))
                        {
                            continue;
                        }
                        let angle = crate::math::atan2(u[1], u[0]).to_degrees();
                        let [x, y] = center;
                        let _ = write!(
                            labels,
                            r#"<text data-source="{index}" transform="translate({x:.5} {y:.5}) rotate({angle:.3})" text-anchor="middle" dy=".34em" fill="{ink}" font-size="{size:.4}" textLength="{span:.4}" lengthAdjust="spacingAndGlyphs" letter-spacing="{spacing:.4}">{}</text>"#,
                            escape(title)
                        );
                        used.push((lo, hi));
                        named.push(title);
                        break 'runs;
                    }
                }
            }
            Geometry::River { points, .. } => {
                let clip = [[left / scale, top / scale], [right / scale, bottom / scale]];
                let visible = visible_reaches(points, &map.stations, clip);
                for reach in &visible {
                    if schematic {
                        crate::svg::river(&mut d, reach, scale, band);
                    } else {
                        draw_path(&mut d, reach, scale, false);
                    }
                }
                if d.is_empty() {
                    continue;
                }
                let _ = write!(out, r#"<path fill="none" stroke="{color}" stroke-width="{:.3}" d="{d}"/>"#, band);
                if title.trim().is_empty() || named.contains(&title) {
                    continue;
                }
                let spacing = if schematic { 0.3 * size } else { 0. };
                let span = text_width(title, size) + spacing * title.chars().count() as f64 + 0.6 * size;
                let mut runs: Vec<_> = visible.iter().flat_map(|reach| reach.windows(2)).collect();
                runs.sort_by(|a, b| distance(b[0], b[1]).total_cmp(&distance(a[0], a[1])));
                'runs: for run in runs {
                    let [mut a, mut b] = [mul(run[0], scale), mul(run[1], scale)];
                    if a[0] > b[0] || (a[0] == b[0] && a[1] < b[1]) {
                        std::mem::swap(&mut a, &mut b);
                    }
                    let len = distance(a, b);
                    if len < span + size {
                        continue;
                    }
                    let u = mul(sub(b, a), 1. / len);
                    let half = [
                        (u[0].abs() * span + u[1].abs() * size * 1.4) * 0.5,
                        (u[1].abs() * span + u[0].abs() * size * 1.4) * 0.5,
                    ];
                    // A long channel can cross several services between two
                    // samples. Fill those gaps only if the preferred sites
                    // were all occupied, without changing classic output.
                    let sites = [0., -0.125, 0.125, -0.25, 0.25, -0.375, 0.375, -0.5, 0.5];
                    let steps = if map.style != crate::Style::Classic { 32 } else { 0 };
                    let gaps = (1..steps).filter(|i| i % 8 != 0).flat_map(|i| {
                        let offset = f64::from(i) / 64.;
                        [-offset, offset]
                    });
                    for t in sites.into_iter().chain(gaps) {
                        let center = add(mul(add(a, b), 0.5), mul(u, t * (len - span - size)));
                        let (lo, hi) = (sub(center, half), add(center, half));
                        if lo[0] < left + size || lo[1] < top + size || hi[0] > right - size || hi[1] > bottom - size {
                            continue;
                        }
                        if !clear(lo, hi) || used.iter().any(|(p, q)| (0..2).all(|i| lo[i] < q[i] && hi[i] > p[i])) {
                            continue;
                        }
                        used.push((lo, hi));
                        named.push(title);
                        let [x, y] = center;
                        let angle = crate::math::atan2(u[1], u[0]).to_degrees();
                        let mut attrs = String::new();
                        if schematic {
                            let _ = write!(attrs, r#" font-weight="400" letter-spacing="{spacing:.3}""#);
                            if title.chars().any(|c| c.is_ascii_alphabetic()) && !title.chars().any(crate::text::cjk) {
                                attrs.push_str(r#" font-style="italic""#);
                            }
                        }
                        let _ = write!(
                            labels,
                            r#"<text transform="translate({x:.3} {y:.3}) rotate({angle:.1})" text-anchor="middle" dy=".34em" fill="{ink}" font-size="{size:.3}"{attrs}>{}</text>"#,
                            escape(title)
                        );
                        break 'runs;
                    }
                }
            }
        }
    }
    out.push_str(&labels);
    out.push_str("</g>");
    out
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod boundary_tests {
    use super::*;
    use crate::model::{Line, Station};

    #[test]
    fn an_island_must_survive_filtering_and_the_ring_budget() {
        let mut net = Network {
            stations: (0..5).map(|i| Station { id: i.to_string(), lon: i as f64 * 0.005, ..Station::default() }).collect(),
            ..Network::default()
        };
        net.lines.push(Line {
            id: "1".into(),
            paths: vec![net.stations.iter().map(|s| s.id.clone()).collect()],
            ..Line::default()
        });
        let graph = crate::graph::build(&net).unwrap();
        let map = crate::lay_out(&net, &Options::default()).unwrap();
        let frame = Frame::new(&net, &graph, &map).unwrap();
        let shore = vec![[-0.01, -0.01], [0.03, -0.01], [0.03, 0.01], [-0.01, 0.01]];
        for r in [0.004, 0.001, 0.0001] {
            let hole = vec![[0.01 - r, -r], [0.01 + r, -r], [0.01 + r, r], [0.01 - r, r]];
            let rings = [hole, shore.clone()];
            let drawn = frame.area(&rings, 2).unwrap();
            assert_eq!(drawn.len(), 2);
            for ring in &drawn {
                assert_eq!(ring.first(), ring.last());
                for &[a, b] in ring.array_windows() {
                    let [x, y] = sub(a, b).map(f64::abs);
                    assert!(x.min(y) < 1e-7 || (x - y).abs() < 1e-7);
                }
            }
            for station in &map.stations {
                assert_eq!(in_water(station.at, &drawn), station.id != "2");
            }
            assert!(frame.area(&rings, 1).is_none());
            let mut oversized = vec![shore.clone(); 12];
            oversized.push(rings[0].clone());
            assert!(frame.area(&oversized, LIMIT).is_none());
        }
    }

    #[test]
    fn portrait_rivers_stay_connected_inside_the_page() {
        for file in [include_str!("../../../examples/london.json"), include_str!("../../../examples/vienna.json")] {
            let network: Network = serde_json::from_str(file).unwrap();
            for target in [0.62, 0.72] {
                let map = crate::lay_out(&network, &Options { target_aspect_ratio: Some(target), ..Options::default() }).unwrap();
                let svg = crate::svg::render(&map, &Default::default());
                let layer = svg.split_once("id=\"water\"").unwrap().1.split_once("</g>").unwrap().0;
                let courses: Vec<_> = layer
                    .split("<path fill=\"none\"")
                    .skip(1)
                    .map(|path| path.split_once(" d=\"").unwrap().1.split('"').next().unwrap())
                    .collect();
                assert_eq!(courses.len(), map.water.iter().filter(|w| matches!(w.geometry, Geometry::River { .. })).count());
                assert!(courses.iter().all(|course| course.matches('M').count() == 1), "{} {target}", network.name);
            }
        }
    }

    #[test]
    fn crop_far_ends_and_break_a_detour_between_sparse_stations() {
        let stations = [[0., 0.], [10., 0.]].map(|at| MapStation { at, ..MapStation::default() });
        let line = [[-100., 0.], [100., 0.]];
        let clip = [[-3., -2.], [13., 4.]];
        assert_eq!(visible_reaches(&line, &stations, clip), [vec![[-2.75, 0.], [12.75, 0.]]]);
        let detour = [[-20., 1.], [0., 1.], [0., 18.], [10., 18.], [10., 1.], [25., 1.]];
        let reaches = visible_reaches(&detour, &stations, clip);
        assert_eq!(reaches.len(), 2);
        for (reach, station) in reaches.iter().zip(stations) {
            assert_eq!(reach.len(), 3);
            assert!(reach.iter().all(|&p| distance(p, station.at) <= 2.75 + 1e-8));
        }
        assert!(visible_reaches(&line, &[], clip).is_empty());
    }
}
