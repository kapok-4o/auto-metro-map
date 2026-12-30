//! Lay out station targets before routing. Work about the station centroid so
//! that a point's signs encode which side of the city it belongs on.

use crate::{
    graph::Graph,
    math,
    model::{Options, Point},
};
use std::collections::{BTreeMap, BTreeSet};

type Hop = [usize; 2];
const MIN_HOP: f64 = 0.8;
const CHORD_RADIUS: usize = 3;
const WALK_STRENGTH: f64 = 0.65;
const EPS: f64 = 1e-9;
const ZERO: Point = [0.0; 2];

fn add(a: Point, b: Point) -> Point {
    [a[0] + b[0], a[1] + b[1]]
}

fn sub(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}

fn mul(a: Point, k: f64) -> Point {
    [a[0] * k, a[1] * k]
}

fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn normal(a: Point) -> Point {
    [-a[1], a[0]]
}

fn norm(a: Point) -> f64 {
    dot(a, a).sqrt()
}

fn unit(a: Point) -> Point {
    mul(a, 1. / norm(a).max(EPS))
}

pub(crate) fn distance(a: Point, b: Point) -> f64 {
    math::hypot(a[0] - b[0], a[1] - b[1])
}

fn mean(p: &[Point]) -> Point {
    mul(p.iter().copied().fold(ZERO, add), 1. / p.len().max(1) as f64)
}

fn median(hops: &[Hop], p: &[Point]) -> f64 {
    let mut lengths: Vec<_> = hops.iter().map(|&[a, b]| distance(p[a], p[b])).filter(|d| *d > EPS).collect();
    lengths.sort_by(f64::total_cmp);
    lengths.get(lengths.len() / 2).copied().unwrap_or(1.0)
}

fn coordinates(graph: &Graph, hops: &[Hop]) -> Vec<Point> {
    // Bound malformed projections before taking differences or squaring.
    let mut p: Vec<_> =
        graph.nodes.iter().map(|n| n.at.map(|x| if x.is_finite() { x.clamp(-1e12, 1e12) } else { 0.0 })).collect();
    let centre = mean(&p);
    let cell = median(hops, &p);
    for q in &mut p {
        *q = mul(sub(*q, centre), 1. / cell);
    }
    p
}

fn spread_centre(raw: &[Point], hops: &[Hop], spread: f64) -> Vec<Point> {
    let mut radii: Vec<_> = raw.iter().copied().map(norm).collect();
    radii.sort_by(f64::total_cmp);
    let scale = radii.get(radii.len() / 2).copied().unwrap_or(1.0).max(1.0);
    // The derivative stays positive, even beyond the longest branch.
    let mut p: Vec<_> = raw.iter().map(|&a| mul(a, 1. / (1. + spread * norm(a) / scale))).collect();
    let cell = median(hops, &p);
    for q in &mut p {
        *q = mul(*q, 1. / cell);
    }
    p
}

#[derive(Default)]
struct Lines {
    rings: Vec<Vec<usize>>,
    trunks: Vec<Vec<usize>>,
    through: Vec<[usize; 3]>,
    termini: Vec<usize>,
}

// Two breadth-first sweeps find a tree's diameter. On a branched service
// with alternative routes, keep the shortest way between the two ends.
fn sweep(start: usize, adj: &[Vec<usize>]) -> (Vec<usize>, Vec<usize>) {
    let mut parent = vec![usize::MAX; adj.len()];
    let mut queue = vec![start];
    parent[start] = start;
    let mut i = 0;
    while i < queue.len() {
        let a = queue[i];
        i += 1;
        for &b in &adj[a] {
            if parent[b] == usize::MAX {
                parent[b] = a;
                queue.push(b);
            }
        }
    }
    (queue, parent)
}

fn services(graph: &Graph, raw: &[Point]) -> Lines {
    let mut lines = Lines::default();
    let mut by_line = BTreeMap::<usize, Vec<Hop>>::new();
    for e in &graph.edges {
        let [a, b] = e.ends;
        if a != b && a < raw.len() && b < raw.len() {
            for &line in &e.lines {
                by_line.entry(line).or_default().push([a, b]);
            }
        }
    }
    for edges in by_line.values() {
        let mut adj = vec![Vec::new(); raw.len()];
        for &[a, b] in edges {
            adj[a].push(b);
            adj[b].push(a);
        }
        for ns in &mut adj {
            ns.sort_unstable();
            ns.dedup();
        }
        let mut seen = vec![false; raw.len()];
        let mut longest = Vec::new();
        for start in 0..raw.len() {
            if adj[start].is_empty() || seen[start] {
                continue;
            }
            let (component, _) = sweep(start, &adj);
            for &i in &component {
                seen[i] = true;
                if adj[i].len() == 1 {
                    lines.termini.push(i);
                }
            }
            // A branch that rejoins its line also makes a cycle. Only a
            // complete circular service has two neighbours at every stop.
            if component.iter().all(|&i| adj[i].len() == 2) {
                let mut ring = vec![start];
                let (mut prev, mut i) = (start, adj[start][0]);
                while i != start {
                    ring.push(i);
                    (prev, i) = (i, adj[i][usize::from(adj[i][0] == prev)]);
                }
                let area: f64 = (0..ring.len()).map(|j| dot(normal(raw[ring[j]]), raw[ring[(j + 1) % ring.len()]])).sum();
                if area.abs() > EPS {
                    if area < 0.0 {
                        ring.reverse();
                    }
                    lines.rings.push(ring);
                }
                continue;
            }
            for &i in &component {
                if let &[a, b] = adj[i].as_slice() {
                    lines.through.push([a, i, b]);
                }
            }
            let a = component[component.len() - 1];
            let (queue, parent) = sweep(a, &adj);
            let mut b = queue[queue.len() - 1];
            let mut path = vec![b];
            while b != a {
                b = parent[b];
                path.push(b);
            }
            if path.len() > longest.len() {
                longest = path;
            }
        }
        if longest.len() > 2 {
            lines.trunks.push(longest);
        }
    }
    lines.through.sort_unstable();
    lines.through.dedup();
    lines
}

const D: f64 = std::f64::consts::FRAC_1_SQRT_2;
const AXES: [Point; 8] = [[1.0, 0.0], [D, D], [0.0, 1.0], [-D, D], [-1.0, 0.0], [-D, -D], [0.0, -1.0], [D, -D]];

fn nearest(v: Point) -> Point {
    let [x, y] = v.map(f64::abs);
    if y < (2. * D - 1.0) * x {
        [v[0].signum(), 0.0]
    } else if x < (2. * D - 1.0) * y {
        [0.0, v[1].signum()]
    } else {
        v.map(|t| t.signum() * D)
    }
}

// Place corners at stations. On a free ring, balance equal stop spacing
// and equal sides. For k hops and mean side m, the length x minimizing
// (x-k)^2/k + (x-m)^2/m is their harmonic mean. On an embedded ring
// keep unit hops to leave room for the adjoining tracks.
fn octagon(counts: [usize; 8], free: bool) -> Vec<Point> {
    let m = counts.iter().sum::<usize>() as f64 / 8.;
    let lengths = counts.map(|count| {
        let k = count as f64;
        if free {
            2. * k * m / (k + m)
        } else {
            k
        }
    });
    // Project onto the two closure equations with weights proportional
    // to the inverse curvature of the length cost.
    let mut gap = ZERO;
    let (mut xx, mut xy, mut yy) = (0.0, 0.0, 0.0);
    for (v, length) in AXES.into_iter().zip(lengths) {
        let s = mul(v, length);
        gap = add(gap, s);
        xx += v[0] * s[0];
        xy += v[0] * s[1];
        yy += v[1] * s[1];
    }
    let correction = mul([yy * gap[0] - xy * gap[1], xx * gap[1] - xy * gap[0]], 1. / (xx * yy - xy * xy));
    let mut p = Vec::new();
    let mut q = ZERO;
    for ((v, n), length) in AXES.into_iter().zip(counts).zip(lengths) {
        let step = mul(v, (1. - dot(correction, v)) * (length / n as f64));
        for _ in 0..n {
            p.push(q);
            q = add(q, step);
        }
    }
    p
}

// Revisit the continuous outline once ports and crossings are known.
// A flat ring with few junctions can give up its geographic aspect.
// On a busy ring without intervening crossings we can instead rotate
// the frame to keep interchanges off corners.
pub(crate) fn balance_frame(graph: &Graph, ring: &[usize], adj: &[Vec<usize>], ratio: f64) -> bool {
    if graph.local_refinements() {
        return false;
    }
    let junctions = ring.iter().filter(|&&v| adj[v].len() > 2).count();
    let sparse = junctions * 4 <= ring.len();
    let busy = junctions * 2 >= ring.len();
    sparse && ratio.max(1. / ratio) > 1.55 || busy && ring.iter().all(|&i| graph.nodes[i].station.is_some())
}

// Walk the straight runs and quarter circles by arc length.
fn rounded(n: usize, width: f64, height: f64) -> Vec<Point> {
    let r = width.min(height) * 0.3;
    let arc = std::f64::consts::FRAC_PI_2 * r;
    let perimeter = 2. * (width + height - 4. * r) + 4. * arc;
    let mut p = Vec::new();
    for i in 0..n {
        let mut t = perimeter * i as f64 / n as f64;
        let mut q = ZERO;
        for side in 0..4 {
            let v = AXES[2 * side];
            let run = if side % 2 == 0 { width } else { height } - 2. * r;
            q = add(q, mul(v, t.min(run)));
            t -= run;
            if t <= 0.0 {
                break;
            }
            let (sin, cos) = math::sin_cos(t.min(arc) / r);
            q = add(q, add(mul(v, r * sin), mul(normal(v), r * (1. - cos))));
            t -= arc;
            if t <= 0.0 {
                break;
            }
        }
        p.push(mul(q, n as f64 / perimeter));
    }
    p
}

// Fit the phase with all stations, since picking a single interchange can
// rotate the whole ring by several hops. Translation is free within the
// intervals that keep each station on its original side of the centre.
fn fit_ring(ids: &[usize], raw: &[Point]) -> Vec<Point> {
    let n = ids.len();
    let whole = n == raw.len();
    let source: Vec<_> = ids.iter().map(|&i| raw[i]).collect();
    let centre = mean(&source);
    // A long diagonal ring can have a nearly square bounding box.
    // Compare both frames whose sides still follow the eight directions.
    let extent = |axis: Point| {
        let values = source.iter().map(|&p| dot(p, axis));
        values.clone().fold(f64::NEG_INFINITY, f64::max) - values.fold(f64::INFINITY, f64::min)
    };
    let aspect = |u: Point| {
        let (w, h) = (extent(u), extent(normal(u)));
        w.max(h) / w.min(h).max(EPS)
    };
    let frame = if aspect(AXES[1]) > aspect(AXES[0]) { AXES[1] } else { AXES[0] };
    let mut best = Vec::new();
    let mut cost = f64::INFINITY;
    // Leave a little room inside the ring for the dense transfer core.
    let spacing = if n >= 8 { 1.08 } else { 1.0 };
    let mut fit = |mut shape: Vec<Point>| {
        let mid = mean(&shape);
        for p in &mut shape {
            *p = add(mul(sub(*p, mid), spacing), centre);
        }
        let lengths = (0..n).map(|i| distance(shape[i], shape[(i + 1) % n]));
        let uneven = lengths.map(|d| math::square(d - 1.0)).sum::<f64>();
        // Bound the search on long rings to the neighbourhood of the
        // nearest start. Each candidate still scores every station.
        let start = (0..n).min_by(|&i, &j| distance(shape[i], source[0]).total_cmp(&distance(shape[j], source[0]))).unwrap_or(0);
        shape.rotate_left((start + n - n.min(32) / 2) % n);
        for _ in 0..n.min(32) {
            let mut low = [f64::NEG_INFINITY; 2];
            let mut high = [f64::INFINITY; 2];
            let mut error = 0.0;
            for (&p, &q) in source.iter().zip(&shape) {
                for k in 0..2 {
                    if p[k] > EPS {
                        low[k] = low[k].max(0.02 - q[k]);
                    }
                    if p[k] < -EPS {
                        high[k] = high[k].min(-0.02 - q[k]);
                    }
                }
                error += dot(sub(q, p), sub(q, p));
            }
            // With no stations outside the ring the centroid moves with
            // it. Test the compass constraints at zero translation.
            let mut shift = ZERO;
            let mut penalty = 0.;
            for k in 0..2 {
                if whole {
                    penalty += math::square(low[k].max(-high[k]).max(0.));
                } else if low[k] <= high[k] {
                    shift[k] = 0.0_f64.clamp(low[k], high[k]);
                } else {
                    shift[k] = (low[k] + high[k]) * 0.5;
                    penalty += math::square(low[k] - high[k]);
                }
            }
            let score = error + dot(shift, shift) * n as f64 + 20. * uneven + 1e4 * penalty;
            if score < cost {
                cost = score;
                best = shape.iter().map(|&p| add(p, shift)).collect();
            }
            shape.rotate_left(1);
        }
    };
    if n < 8 {
        // There are too few stops for eight distinct corners.
        let mut q = ZERO;
        fit((0..n)
            .map(|i| {
                let p = q;
                let (s, c) = math::sin_cos(std::f64::consts::TAU * i as f64 / n as f64);
                q = add(q, [c, s]);
                p
            })
            .collect());
    } else if aspect(frame) > 1.55 {
        let shape = rounded(n, extent(frame).max(EPS), extent(normal(frame)).max(EPS));
        fit(shape.into_iter().map(|[x, y]| add(mul(frame, x), mul(normal(frame), y))).collect());
    } else {
        for mask in 0..256u32 {
            if mask.count_ones() as usize == n % 8 {
                let counts = std::array::from_fn(|j| n / 8 + ((mask >> j) & 1) as usize);
                fit(octagon(counts, whole));
            }
        }
    }
    best
}

fn warp(lines: &Lines, base: &[Point], raw: &[Point]) -> (Vec<Point>, Vec<bool>) {
    let mut target = base.to_vec();
    let mut pinned = vec![false; base.len()];
    if lines.rings.is_empty() {
        // Use short chords along the trunk. A single chord between the
        // termini would cut across the inside of a U-shaped line.
        for path in &lines.trunks {
            for (i, &a) in path.iter().enumerate().skip(1).take(path.len() - 2) {
                let r = i.min(path.len() - 1 - i).min(CHORD_RADIUS);
                let mid = mul(add(base[path[i - r]], base[path[i + r]]), 0.5);
                target[a] = add(target[a], mul(sub(mid, base[a]), 0.18));
            }
        }
        return (target, pinned);
    }

    // Exact interpolation at controls, inverse-square weighting between
    // them, and a second falloff outside the nearest ring's radius.
    let mut controls = Vec::new();
    for ring in &lines.rings {
        // Conflicting circular services cannot both fix the same transfer.
        if ring.iter().any(|&i| pinned[i]) {
            continue;
        }
        let reach = (ring.len() as f64 / std::f64::consts::TAU).max(1.0);
        for (&i, q) in ring.iter().zip(fit_ring(ring, raw)) {
            pinned[i] = true;
            target[i] = q;
            controls.push((base[i], sub(q, base[i]), reach));
        }
    }
    for (i, &p) in base.iter().enumerate() {
        if pinned[i] {
            continue;
        }
        let mut total = 0.0;
        let mut delta = ZERO;
        let mut nearest = f64::INFINITY;
        for &(q, shift, reach) in &controls {
            let d2 = dot(sub(p, q), sub(p, q));
            let weight = 1. / d2.max(EPS);
            nearest = nearest.min(d2 / (reach * reach));
            delta = add(delta, mul(shift, weight));
            total += weight;
        }
        if total > 0.0 {
            target[i] = add(p, mul(delta, 1. / (total * (1. + nearest))));
        }
    }
    (target, pinned)
}

fn side(a: Point, b: Point, c: Point) -> f64 {
    dot(normal(sub(b, a)), sub(c, a))
}

fn intersects([a, b]: Hop, [c, d]: Hop, p: &[Point]) -> bool {
    if a == c || a == d || b == c || b == d {
        return false;
    }
    let (a, b, c, d) = (p[a], p[b], p[c], p[d]);
    for k in 0..2 {
        if a[k].max(b[k]) < c[k].min(d[k]) || c[k].max(d[k]) < a[k].min(b[k]) {
            return false;
        }
    }
    side(a, b, c) * side(a, b, d) <= 0.0 && side(c, d, a) * side(c, d, b) <= 0.0
}

// Sorting by left extent skips disjoint pairs, particularly on the
// outskirts. Store edge identities so losing one crossing can never
// compensate for introducing another.
fn crossings(hops: &[Hop], p: &[Point]) -> BTreeSet<Hop> {
    let mut spans: Vec<_> = hops
        .iter()
        .enumerate()
        .map(|(i, &[a, b])| {
            let (x, y) = (p[a][0], p[b][0]);
            (x.min(y), x.max(y), i)
        })
        .collect();
    spans.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.2.cmp(&b.2)));
    let mut pairs = BTreeSet::new();
    for (k, &(_, right, i)) in spans.iter().enumerate() {
        for &(left, _, j) in &spans[k + 1..] {
            if left > right {
                break;
            }
            if intersects(hops[i], hops[j], p) {
                pairs.insert([i.min(j), i.max(j)]);
            }
        }
    }
    pairs
}

fn order(i: usize, ns: &mut [usize], p: &[Point]) {
    ns.sort_by(|&a, &b| {
        let angle = |j: usize| {
            let v = sub(p[j], p[i]);
            math::atan2(v[1], v[0])
        };
        angle(a).total_cmp(&angle(b)).then(a.cmp(&b))
    });
    if let Some((start, _)) = ns.iter().enumerate().min_by_key(|(_, j)| *j) {
        ns.rotate_left(start);
    }
}

// A signed triangle keeps a stop on one side of a track. Add constraints
// lazily for unrelated tracks, since nearly all pairs stay far apart.
#[derive(Default)]
struct Topology {
    fans: Vec<(usize, Vec<usize>)>,
    crossings: BTreeSet<Hop>,
    guards: BTreeSet<[usize; 3]>,
}

impl Topology {
    fn new(hops: &[Hop], raw: &[Point]) -> Self {
        let mut data = Self { crossings: crossings(hops, raw), ..Self::default() };
        let mut adj = vec![Vec::new(); raw.len()];
        for &[a, b] in hops {
            adj[a].push(b);
            adj[b].push(a);
        }
        for [j, i] in data.crossings.clone() {
            let [a, b] = hops[i];
            let [c, d] = hops[j];
            for tri in [[a, b, c], [a, b, d], [c, d, a], [c, d, b]] {
                data.guard(tri, raw);
            }
        }
        for (i, mut ns) in adj.into_iter().enumerate() {
            if ns.len() < 3 {
                continue;
            }
            order(i, &mut ns, raw);
            for j in 0..ns.len() {
                let (a, b) = (ns[j], ns[(j + 1) % ns.len()]);
                if side(raw[i], raw[a], raw[b]) > 0.0 {
                    data.guard([i, a, b], raw);
                }
            }
            data.fans.push((i, ns));
        }
        data
    }

    fn guard(&mut self, [a, b, c]: [usize; 3], raw: &[Point]) {
        let s = side(raw[a], raw[b], raw[c]);
        if s.abs() > EPS {
            self.guards.insert(if s > 0. { [a, b, c] } else { [b, a, c] });
        }
    }

    fn check(&mut self, hops: &[Hop], raw: &[Point], p: &[Point]) -> bool {
        let mut ok = true;
        for (i, ns) in &self.fans {
            let mut current = ns.clone();
            order(*i, &mut current, p);
            ok &= current == *ns;
        }
        for [j, i] in crossings(hops, p) {
            if self.crossings.contains(&[j, i]) {
                continue;
            }
            ok = false;
            let [a, b] = hops[i];
            let [c, d] = hops[j];
            for [u, v, x, y] in [[a, b, c, d], [c, d, a, b]] {
                if side(raw[u], raw[v], raw[x]) * side(raw[u], raw[v], raw[y]) > 0. {
                    self.guard([u, v, x], raw);
                    self.guard([u, v, y], raw);
                }
            }
        }
        ok
    }

    fn project(&self, p: &mut [Point], pinned: &[bool]) {
        for &[a, b, c] in &self.guards {
            let v = sub(p[b], p[a]);
            let length = norm(v);
            let gap = 0.04 * length - side(p[a], p[b], p[c]);
            if gap <= 0.0 {
                continue;
            }
            // The three gradients share the correction. A fixed corner
            // contributes no freedom, leaving the other stops to move.
            let grad = [(a, normal(sub(p[c], p[b]))), (b, normal(sub(p[a], p[c]))), (c, normal(v))];
            project(p, pinned, grad, gap);
        }
    }
}

// Limit each linearised correction. For a nearly collapsed triangle the
// tangent approximation only holds over a short distance.
fn project(p: &mut [Point], pinned: &[bool], grad: [(usize, Point); 3], gap: f64) {
    let denom: f64 = grad.iter().filter(|(i, _)| !pinned[*i]).map(|(_, g)| dot(*g, *g)).sum();
    if denom > EPS {
        let cap = 0.2 / denom.sqrt();
        let change = (gap / denom).clamp(-cap, cap);
        for (i, g) in grad {
            if !pinned[i] {
                p[i] = add(p[i], mul(g, change));
            }
        }
    }
}

// Bound the change in heading, especially where a line crosses a
// fixed ring. Use the gradient of the signed turn at the middle stop.
struct Turn {
    nodes: [usize; 3],
    straight: f64,
    limit: f64,
}

fn turns(lines: &Lines, raw: &[Point], pinned: &[bool]) -> Vec<Turn> {
    lines
        .through
        .iter()
        .filter_map(|&[a, i, b]| {
            let straight = dot(unit(sub(raw[i], raw[a])), unit(sub(raw[b], raw[i])));
            if straight < 0.0 {
                return None;
            }
            let limit = if pinned[i] {
                (0.1 + 0.9 * straight).min(1.0)
            } else if straight > 0.85 {
                0.65
            } else {
                (straight - 0.32).max(0.06)
            };
            Some(Turn { nodes: [a, i, b], straight, limit })
        })
        .collect()
}

fn bends(p: &mut [Point], pinned: &[bool], turns: &[Turn]) {
    for &Turn { nodes: [a, i, b], limit, .. } in turns {
        let u = sub(p[i], p[a]);
        let v = sub(p[b], p[i]);
        if dot(u, v) >= limit * norm(u) * norm(v) {
            continue;
        }
        let angle = math::atan2(dot(normal(u), v), dot(u, v));
        let ga = mul(normal(u), 1. / dot(u, u).max(0.1));
        let gb = mul(normal(v), 1. / dot(v, v).max(0.1));
        let change = angle.signum() * math::acos(limit) - angle;
        project(p, pinned, [(a, ga), (i, mul(add(ga, gb), -1.0)), (b, gb)], change);
    }
}

// Move the centroid back to the origin without translating fixed rings or
// pushing near-axis stations across a compass boundary.
fn quadrants(p: &mut [Point], raw: &[Point], pinned: &[bool]) {
    let free = pinned.iter().filter(|&&x| !x).count().max(1) as f64;
    for _ in 0..5 {
        let shift = mul(p.iter().copied().fold(ZERO, add), 1. / free);
        for (i, q) in p.iter_mut().enumerate() {
            if !pinned[i] {
                *q = sub(*q, shift);
            }
            for (x, r) in q.iter_mut().zip(raw[i]) {
                if r.abs() > EPS {
                    let s = r.signum();
                    *x = s * (*x * s).max(0.01);
                }
            }
        }
        if norm(shift) < 1e-7 {
            break;
        }
    }
}

fn move_pair(p: &mut [Point], pinned: &[bool], [a, b]: Hop, delta: Point) {
    if !pinned[a] {
        p[a] = sub(p[a], mul(delta, if pinned[b] { 1.0 } else { 0.5 }));
    }
    if !pinned[b] {
        p[b] = add(p[b], mul(delta, if pinned[a] { 1.0 } else { 0.5 }));
    }
}

// Start with broad angular corrections. Narrowing the tolerance lets
// constrained edges yield while straight runs finish lining up.
fn refine(hops: &[Hop], p: &mut [Point], pinned: &[bool], turns: &[Turn], raw: &[Point], topo: &mut Topology) {
    for step in 0..100 {
        let t = (1. - step as f64 / 65.0).max(0.0);
        for &[a, b] in hops {
            let v = sub(p[b], p[a]);
            let length = norm(v);
            let along = unit(v);
            let axis = nearest(v);
            let off = dot(v, normal(axis));
            let e = length.clamp(0.99, 1.025) - length;
            // A distant express stop should not drag its local neighbours
            // across town to save a single long hop.
            let delta = mul(along, if e < 0.0 { e / (1. + math::fourth(e / 0.48)) } else { e });
            let pull = if t > 0. {
                off / (1. + math::fourth(off / (0.20 * t + 0.035)))
            } else if off.abs() < 0.06 {
                off
            } else {
                0.0
            };
            move_pair(p, pinned, [a, b], sub(mul(delta, (2.25 * t).min(1.0)), mul(normal(axis), pull)));
        }
        bends(p, pinned, turns);
        topo.project(p, pinned);
        quadrants(p, raw, pinned);
        if step % 25 == 0 {
            topo.check(hops, raw, p);
        }
    }
}

// Start with mobile stations and weak axis preferences. Gradually let
// directions settle, then remove momentum before enforcing clearances.
fn relax(hops: &[Hop], links: &[Hop], raw: &[Point], lines: &Lines, goal: &[Point], pinned: &[bool]) -> Option<Vec<Point>> {
    let mut topo = Topology::new(hops, raw);
    let turns = turns(lines, raw, pinned);
    let mut p = goal.to_vec();
    let directions: Vec<_> = hops.iter().map(|&[a, b]| unit(sub(goal[b], goal[a]))).collect();
    let mut force = vec![ZERO; raw.len()];
    let mut degree = vec![0.0; raw.len()];
    for &[a, b] in hops {
        degree[a] += 1.0;
        degree[b] += 1.0;
    }
    for &[a, b] in links {
        degree[a] += WALK_STRENGTH;
        degree[b] += WALK_STRENGTH;
    }
    let mut old = p.clone();
    for step in 0..100 {
        for i in 0..p.len() {
            let prev = p[i];
            if step < 90 {
                p[i] = add(p[i], mul(sub(p[i], old[i]), 0.74));
            }
            old[i] = prev;
        }
        force.fill(ZERO);
        let t = (step as f64 / 80.0).min(1.0);
        let snap = 0.06 + 0.94 * t;
        for (&[a, b], &preferred) in hops.iter().zip(&directions) {
            let v = sub(p[b], p[a]);
            let length = norm(v);
            let u = if length > EPS { unit(v) } else { [1.0, 0.0] };
            let axis = nearest(add(u, mul(preferred, 0.15)));
            let aim = unit(add(add(mul(u, 1. - snap), mul(axis, snap)), mul(preferred, 0.12 * (1. - t))));
            // Cap tension from long express hops crossing many local stops.
            let tension = if length > 1.4 { 0.45 / length.sqrt() } else { length - 1.0 };
            let f = sub(v, mul(aim, length - tension));
            let f = mul(f, 1. / (norm(f) * 1.6).max(1.0));
            force[a] = add(force[a], f);
            force[b] = sub(force[b], f);
        }
        // Walking transfers have no preferred bearing. Pull them closer
        // before snapping, without pushing apart already close platforms.
        for &[a, b] in links {
            let v = sub(p[b], p[a]);
            let length = norm(v);
            if length > 0.6 {
                let f = mul(v, WALK_STRENGTH * (length - 0.6).min(1.) / length);
                force[a] = add(force[a], f);
                force[b] = sub(force[b], f);
            }
        }
        // At interchanges use the two neighbours on the same service. A
        // centroid over all incident tracks would turn a through line.
        for &Turn { nodes: [a, i, b], straight, .. } in &turns {
            let u = unit(sub(p[a], p[i]));
            let v = unit(sub(p[b], p[i]));

            if straight > 0.5 {
                let f = mul(add(u, v), if dot(u, v) > 0.0 { 0.5 } else { 0.34 * straight * (1. - t) });
                force[i] = add(force[i], f);
                force[a] = sub(force[a], mul(f, 0.5));
                force[b] = sub(force[b], mul(f, 0.5));
            }
        }
        for i in 0..p.len() {
            if !pinned[i] && degree[i] > 0. {
                let delta = add(force[i], mul(sub(goal[i], p[i]), 0.012 * (1. - t) + 0.0003));
                p[i] = add(p[i], mul(delta, 0.45 / degree[i]));
            }
        }
        for &[a, b] in hops {
            let v = sub(p[b], p[a]);
            let len = norm(v);
            if len < 0.91 {
                move_pair(&mut p, pinned, [a, b], mul(unit(v), 0.91 - len));
            }
        }
        if step % 10 == 0 {
            topo.check(hops, raw, &p);
        }
        bends(&mut p, pinned, &turns);
        topo.project(&mut p, pinned);
        quadrants(&mut p, raw, pinned);
    }

    refine(hops, &mut p, pinned, &turns, raw, &mut topo);
    // Alternate the lower length bound with the side constraints. Verify
    // actual edge pairs and rotations after projection, including cases
    // where degenerate input provided no reliable triangle orientation.
    let limit = if pinned.contains(&true) { 200 } else { 100 };
    for step in 0..limit {
        let mut shortest = 1.0_f64;
        for &[a, b] in hops {
            let v = sub(p[b], p[a]);
            let length = norm(v);
            shortest = shortest.min(length);
            if length < 0.82 {
                let u = if length > EPS { unit(v) } else { [1.0, 0.0] };
                move_pair(&mut p, pinned, [a, b], mul(u, 0.82 - length));
            }
        }
        bends(&mut p, pinned, &turns);
        topo.project(&mut p, pinned);
        quadrants(&mut p, raw, pinned);
        if step % 5 == 0 && shortest >= 0.805 && topo.check(hops, raw, &p) {
            break;
        }
    }
    let transfers: Vec<_> = turns.into_iter().filter(|turn| pinned[turn.nodes[1]]).collect();
    // A side correction can leave a small kink immediately either side
    // of a fixed transfer. Remove it only when the embedding stays valid.
    if !transfers.is_empty() {
        let mut candidate = p.clone();
        for _ in 0..8 {
            bends(&mut candidate, pinned, &transfers);
            quadrants(&mut candidate, raw, pinned);
        }
        if topo.check(hops, raw, &candidate) {
            p = candidate;
        }
    }
    let centre = mean(&p);
    let same_side = p.iter().zip(raw).all(|(q, r)| (0..2).all(|k| r[k].abs() <= EPS || (q[k] - centre[k]) * r[k] > 0.0));
    (same_side && topo.check(hops, raw, &p)).then_some(p)
}

// A shared geographic point may pull two markers back onto one another.
// For a second routing start, move each toward the sector it serves.
// This changes only the optimizer's targets, never the input bearings.
pub(crate) fn separate_markers(graph: &Graph, targets: &mut [Point]) {
    let mut directions = vec![ZERO; graph.nodes.len()];
    for edge in &graph.edges {
        let [a, b] = edge.ends;
        let ray = unit(sub(targets[b], targets[a]));
        directions[a] = add(directions[a], ray);
        directions[b] = sub(directions[b], ray);
    }
    for &i in graph.station_groups.iter().flatten() {
        targets[i] = add(targets[i], mul(unit(directions[i]), 0.5));
    }
}

// If every station is less than a smoothing radius from a service end,
// there is no interior to spread independently of the approaches. Count
// hops from all termini at once, including those on shared track.
fn all_approaches(n: usize, hops: &[Hop], lines: &Lines) -> bool {
    let mut near = vec![false; n];
    for &i in &lines.termini {
        near[i] = true;
    }
    for _ in 1..CHORD_RADIUS {
        let previous = near.clone();
        for &[a, b] in hops {
            near[a] |= previous[b];
            near[b] |= previous[a];
        }
    }
    if near.contains(&false) {
        return false;
    }
    // Two through services on disjoint pairs of arms define a centre
    // even next to a terminus. A merge onto shared track does not.
    let mut through = vec![Vec::<Hop>::new(); n];
    for &[a, i, b] in &lines.through {
        if through[i].iter().any(|pair| !pair.contains(&a) && !pair.contains(&b)) {
            return false;
        }
        through[i].push([a, b]);
    }
    true
}

fn spread_targets(graph: &Graph, hops: &[Hop], raw: &[Point], spread: f64) -> Option<Vec<Point>> {
    let n = raw.len();
    let lines = services(graph, raw);
    let links: Vec<_> = graph.links.iter().copied().filter(|&[a, b]| a < n && b < n && a != b).collect();
    // A corridor made entirely of interchanges has a bearing constraint
    // at every stop even if every service ends within the smoothing radius.
    let has_ordinary = graph.nodes.iter().any(|v| v.lines.len() <= 1);
    if lines.rings.is_empty() && links.is_empty() && has_ordinary && all_approaches(n, hops, &lines) {
        // Preserve relative bearings. Uniform scaling below still opens short hops.
        return None;
    }
    let base = spread_centre(raw, hops, spread);
    let (goal, pinned) = warp(&lines, &base, raw);
    // A dense interior can force tracks across one another when the
    // perimeter is fixed. Retry with more room before falling back to
    // the geographic embedding. The same topology checks apply twice.
    let attempt = |goal: &[Point]| relax(hops, &links, raw, &lines, goal, &pinned);
    attempt(&goal).or_else(|| {
        if !pinned.contains(&true) {
            return None;
        }
        let expanded: Vec<_> = goal.iter().map(|&p| mul(p, 1.5)).collect();
        attempt(&expanded)
    })
}

/// A target for each graph node, in grid cells. A spread of zero keeps the
/// geographic proportions. Invalid edges do not influence other stations.
pub fn plan(graph: &Graph, options: &Options) -> Vec<Point> {
    let n = graph.nodes.len();
    let hops: Vec<_> = graph.edges.iter().map(|e| e.ends).filter(|&[a, b]| a < n && b < n && a != b).collect();
    let raw = coordinates(graph, &hops);
    let spread = if options.spread.is_finite() { options.spread.clamp(0.0, 1.0) } else { 0.0 };
    let mut p = if spread > 0.0 && !hops.is_empty() { spread_targets(graph, &hops, &raw, spread).unwrap_or(raw) } else { raw };
    let left_top = [0, 1].map(|k| p.iter().map(|q| q[k]).fold(f64::INFINITY, f64::min));
    // Uniform scaling cannot change any heading or crossing. Preserve
    // the minimum spacing when a crowded junction resists relaxation.
    let mut cell = median(&hops, &p);
    if spread > 0. {
        let shortest = hops.iter().map(|&[a, b]| distance(p[a], p[b])).fold(f64::INFINITY, f64::min);
        if shortest > EPS {
            cell = cell.min(shortest / (MIN_HOP + EPS));
        }
    }
    for q in &mut p {
        *q = mul(sub(*q, left_top), 1. / cell);
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        graph::{self, Edge, Node},
        model::Network,
    };
    use std::{fs, time::Instant};

    fn ring_metrics(ids: &[usize], p: &[Point]) -> String {
        let n = ids.len();
        let mut turns = Vec::new();
        let mut min = f64::INFINITY;
        let mut max = 0.0_f64;
        for i in 0..n {
            let a = p[ids[i]];
            let b = p[ids[(i + 1) % n]];
            let c = p[ids[(i + 2) % n]];
            let u = sub(b, a);
            let v = sub(c, b);
            min = min.min(norm(u));
            max = max.max(norm(u));
            turns.push(math::atan2(dot(normal(u), v), dot(u, v)).to_degrees());
        }
        // A straight station on a side is not a corner. Use the eight
        // largest turns in the direction of travel in both drawings.
        turns.sort_by(|a, b| b.total_cmp(a));
        let error =
            if n >= 8 { format!("{:.3}", turns[..8].iter().map(|x| (x - 45.0).abs()).sum::<f64>() / 8.0) } else { "n/a".into() };
        format!("{error} deg, {:.3}x", max / min)
    }

    fn report(hops: &[Hop], raw: &[Point], p: &[Point], lines: &Lines) -> (String, f64, f64) {
        let mut max = 0f64;
        // Shape targets are straight segments, including separate pieces
        // on either side of a crossing. Measure those pieces directly.
        let mut lengths: Vec<_> = hops.iter().map(|&[a, b]| distance(p[a], p[b])).collect();
        lengths.sort_unstable_by(f64::total_cmp);
        let spacing = lengths[lengths.len() * 9 / 10] / lengths[lengths.len() / 10].max(EPS);
        let mut straight = 0.;
        let mut weighted = 0.0;
        let mut total = 0.0;
        let mut min = f64::INFINITY;
        for &[a, b] in hops {
            let v = sub(p[b], p[a]);
            let angle = math::atan2(v[1], v[0]).to_degrees();
            let d = norm(v);
            min = min.min(d);
            max = max.max(d);
            total += d;
            if dot(v, normal(nearest(v))).abs() < EPS {
                straight += d;
            }
            weighted += d * (angle - 45. * (angle / 45.0).round()).abs();
        }
        // Exhaustive pairs check the sweep even when two lost and two
        // invented crossings would otherwise cancel in the totals.
        let mut pairs = BTreeSet::new();
        for (i, &e) in hops.iter().enumerate() {
            for (j, &f) in hops[..i].iter().enumerate() {
                if intersects(e, f, p) {
                    pairs.insert([j, i]);
                }
            }
        }
        assert_eq!(pairs, crossings(hops, p));
        let orig = Topology::new(hops, raw);
        let new = pairs.difference(&orig.crossings).count();
        let order = Topology::new(hops, p).fans.iter().zip(&orig.fans).filter(|(a, b)| a != b).count();
        let centre = mean(p);
        let wrong =
            p.iter().zip(raw).filter(|(q, r)| (0..2).any(|k| r[k].abs() > EPS && (q[k] - centre[k]) * r[k] <= 0.0)).count();
        let rings = lines.rings.iter().map(|r| ring_metrics(r, p)).collect::<Vec<_>>().join(" / ");
        let mut sharp = 0;
        let mut extra = 0.0_f64;
        for &[a, i, b] in &lines.through {
            let turn = |q: &[Point]| {
                let (u, v) = (sub(q[i], q[a]), sub(q[b], q[i]));
                math::atan2(dot(normal(u), v), dot(u, v)).abs().to_degrees()
            };
            if turn(raw) < 90.0 && turn(p) > 90. + EPS {
                sharp += 1;
            }
            if lines.rings.iter().any(|ring| ring.contains(&i)) {
                extra = extra.max(turn(p) - turn(raw));
            }
        }
        assert_eq!((new, order, wrong, sharp), (0, 0, 0, 0));
        assert_eq!(pairs, orig.crossings);
        assert!(extra < 0.01, "through line bent by {extra} degrees");
        let angle = weighted / total;
        let row=format!("min {min:.4} med {:.3} max {max:.2} 90/10 {:.3} angle {angle:.3} axis {:.1}% cross {} (+{new}) order {order} quadrant {wrong} sharp {sharp} through +{extra:.2} {rings}",median(hops,p),spacing,straight / total * 100.0,pairs.len());
        (row, spacing, angle)
    }

    fn measure(name: &str, g: &Graph) {
        let hops: Vec<_> = g.edges.iter().map(|e| e.ends).collect();
        let raw = coordinates(g, &hops);
        let lines = services(g, &raw);
        let options = Options::default();
        let p = plan(g, &options);
        let mut times = Vec::new();
        for _ in 0..if cfg!(debug_assertions) { 1 } else { 5 } {
            let now = Instant::now();
            let repeat = plan(g, &options);
            times.push(now.elapsed());
            assert_eq!(p, repeat);
        }
        times.sort_unstable();
        let elapsed = times[times.len() / 2];
        let (before, spacing, angle) = report(&hops, &raw, &raw, &lines);
        let (after, new_spacing, new_angle) = report(&hops, &raw, &p, &lines);
        println!("{name} n={} {elapsed:.3?}\n  before {before}\n  after  {after}", p.len());
        assert!(new_spacing < spacing && new_angle < angle, "{name}");
        assert!((0.95..1.1).contains(&median(&hops, &p)), "{name}");
        assert!(hops.iter().all(|&[a, b]| distance(p[a], p[b]) >= MIN_HOP), "{name}");
        assert_eq!(p.len(), g.nodes.len());
        assert!(p.iter().flatten().all(|v| v.is_finite()));
    }

    // Run with cargo test --release shape_metrics -- --nocapture. The
    // before drawing uses one geographic median hop as its unit. Ring
    // columns are mean corner error and longest / shortest ring hop.
    #[test]
    fn shape_metrics() {
        for name in ["berlin", "chengdu", "guangzhou", "london", "paris", "tiny", "tokyo", "vienna"] {
            let path = format!("../../examples/{name}.json");
            let source = match fs::read_to_string(path) {
                Ok(s) => s,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => panic!("{e}"),
            };
            let network: Network = serde_json::from_str(&source).unwrap();
            let g = graph::build(&network).unwrap();
            // Only a complete circular line has degree two throughout.
            // Closed branches of a longer service have a junction.
            let closed = network
                .lines
                .iter()
                .filter(|line| line.paths.len() == 1 && line.paths[0].len() > 3 && line.paths[0].first() == line.paths[0].last())
                .count();
            assert_eq!(services(&g, &coordinates(&g, &[])).rings.len(), closed, "{name}");
            measure(name, &g);
        }
        let mut g = Graph::default();
        for i in 0..400 {
            let (x, y) = (i % 20, i / 20);
            let at = [x as f64 + 0.15 * math::cos(i as f64), y as f64 + 0.1 * math::sin(i as f64)];
            g.nodes.push(Node { at, station: Some(i), ..Default::default() });
            if x > 0 {
                g.edges.push(Edge { ends: [i - 1, i], lines: vec![y] });
            }
            if y > 0 {
                g.edges.push(Edge { ends: [i - 20, i], lines: vec![20 + x] });
            }
        }
        measure("mesh", &g);
    }

    #[test]
    fn malformed_graph_returns_finite_positions() {
        let graph = Graph {
            nodes: vec![
                crate::graph::Node { at: [f64::NAN, 0.0], ..Default::default() },
                crate::graph::Node { at: [1.0, f64::INFINITY], ..Default::default() },
            ],
            edges: vec![crate::graph::Edge { ends: [0, 9], lines: vec![0] }, crate::graph::Edge { ends: [0, 1], lines: vec![0] }],
            ..Graph::default()
        };
        let points = plan(&graph, &Options::default());
        assert_eq!(points.len(), 2);
        assert!(points.iter().all(|point| point[0].is_finite() && point[1].is_finite()));
    }

    #[test]
    fn short_approaches_keep_the_bearing_between_transfers() {
        // The two junctions are close together and nearly level. Pulling
        // either towards the longer arm can tilt the shared track.
        let nodes = [[-3., 2.], [0., 0.], [0.5, 0.05], [2., -1.], [-1., -1.], [1., 2.]]
            .into_iter()
            .enumerate()
            .map(|(i, at)| Node { at, station: Some(i), ..Default::default() })
            .collect();
        let edges = vec![
            Edge { ends: [0, 1], lines: vec![0] },
            Edge { ends: [1, 2], lines: vec![0, 1] },
            Edge { ends: [2, 3], lines: vec![0] },
            Edge { ends: [4, 1], lines: vec![1] },
            Edge { ends: [2, 5], lines: vec![1] },
        ];
        let graph = Graph { nodes, edges, ..Graph::default() };
        let p = plan(&graph, &Options::default());
        assert!(distance(p[1], p[2]) >= MIN_HOP);
        let before = unit(sub(graph.nodes[2].at, graph.nodes[1].at));
        let after = unit(sub(p[2], p[1]));
        assert!(distance(before, after) < EPS, "{before:?} -> {after:?}");
    }

    #[test]
    fn crossing_trunks_still_open_the_centre() {
        let nodes = [[-2., 0.], [0., 0.], [1., 0.], [0., -1.], [0., 1.]]
            .into_iter()
            .enumerate()
            .map(|(i, at)| Node { at, station: Some(i), ..Default::default() })
            .collect();
        let edges = vec![
            Edge { ends: [0, 1], lines: vec![0] },
            Edge { ends: [1, 2], lines: vec![0] },
            Edge { ends: [3, 1], lines: vec![1] },
            Edge { ends: [1, 4], lines: vec![1] },
        ];
        let graph = Graph { nodes, edges, ..Graph::default() };
        let p = plan(&graph, &Options::default());
        assert!(distance(p[0], p[1]) < 2. * distance(p[1], p[2]));
    }

    #[test]
    fn moving_a_whole_ring_cannot_change_its_quadrants() {
        // Leaving a gap in the survey moves its centroid off the geometric
        // centre. A translation would move the axes with the stations.
        for n in 9..16 {
            let mut graph = circuit(n + 2, 1.);
            graph.nodes.truncate(n);
            let raw = coordinates(&graph, &[]);
            let ids = (0..n).collect::<Vec<_>>();
            let fitted = fit_ring(&ids, &raw);
            assert!(distance(mean(&fitted), mean(&raw)) < EPS, "n={n}");
        }
    }

    #[test]
    fn isolated_ring_balances_sides_with_different_stop_counts() {
        // A twelve-stop ring has both one-hop and two-hop sides.
        let graph = circuit(12, 1.);
        let p = plan(&graph, &Options::default());
        let mut sides = [0.; 8];
        for [a, b] in graph.edges.iter().map(|e| e.ends) {
            let v = sub(p[b], p[a]);
            let axis = AXES.iter().position(|&axis| distance(unit(v), axis) < EPS).unwrap();
            sides[axis] += norm(v);
        }
        let shortest = sides.into_iter().fold(f64::INFINITY, f64::min);
        let longest = sides.into_iter().fold(0., f64::max);
        assert!(longest < 2. * shortest - EPS, "{sides:?}");
    }

    #[test]
    fn ring_stations_are_evenly_spaced() {
        let graph = circuit(8, 1.0);
        let points = plan(&graph, &Options::default());
        let lengths = (0..8).map(|index| distance(points[index], points[(index + 1) % 8])).collect::<Vec<_>>();
        let minimum = lengths.iter().copied().reduce(f64::min).unwrap_or(1.0);
        let maximum = lengths.iter().copied().reduce(f64::max).unwrap_or(1.0);
        assert!(maximum / minimum < 1.01, "ring station ratio is {}", maximum / minimum);
    }

    fn circuit(n: usize, stretch: f64) -> Graph {
        let nodes = (0..n)
            .map(|i| {
                let (s, c) = math::sin_cos(std::f64::consts::TAU * i as f64 / n as f64);
                Node { at: [c * stretch, s], station: Some(i), ..Default::default() }
            })
            .collect();
        let edges = (0..n).map(|i| Edge { ends: [i, (i + 1) % n], lines: vec![usize::MAX] }).collect();
        Graph { nodes, edges, ..Graph::default() }
    }

    #[test]
    fn corners_are_stations_even_with_an_odd_hop_count() {
        let g = circuit(31, 1.0);
        let p = plan(&g, &Options::default());
        let mut corners = 0;
        for i in 0..p.len() {
            let u = unit(sub(p[(i + 1) % p.len()], p[i]));
            let v = unit(sub(p[(i + 2) % p.len()], p[(i + 1) % p.len()]));
            if dot(u, v) < 1. - EPS {
                assert!((dot(u, v) - D).abs() < EPS);
                corners += 1;
            }
        }
        assert_eq!(corners, 8);
    }

    #[test]
    fn flat_service_has_straight_runs_and_curved_ends() {
        let g = circuit(40, 3.0);
        let p = plan(&g, &Options::default());
        let width = [0, 1].map(|k| p.iter().map(|q| q[k]).fold(0.0, f64::max));
        assert!(width[0] > 2.5 * width[1]);
        let mut curved = 0;
        for i in 0..p.len() {
            let u = sub(p[(i + 1) % p.len()], p[i]);
            let v = sub(p[(i + 2) % p.len()], p[(i + 1) % p.len()]);
            assert!((0.9..1.1).contains(&norm(u)));
            if dot(normal(u), v).abs() > EPS {
                curved += 1;
            }
        }
        assert!(curved > 8 && curved < g.nodes.len());
    }

    #[test]
    fn a_branch_that_rejoins_is_not_a_ring() {
        let mut g = circuit(8, 1.0);
        g.edges.push(Edge { ends: [0, 4], lines: vec![usize::MAX] });
        let lines = services(&g, &coordinates(&g, &[]));
        assert!(lines.rings.is_empty());
        assert_eq!(lines.trunks.len(), 1);
    }

    #[test]
    fn zero_spread_is_a_similarity() {
        let g = circuit(11, 2.0);
        let p = plan(&g, &Options { spread: 0.0, ..Options::default() });
        let ratios: Vec<_> = g
            .edges
            .iter()
            .map(|e| {
                let [a, b] = e.ends;
                distance(p[a], p[b]) / distance(g.nodes[a].at, g.nodes[b].at)
            })
            .collect();
        assert!(ratios.iter().all(|d| (d - ratios[0]).abs() < EPS));
    }

    #[test]
    fn diagonal_rings_keep_their_long_axis() {
        let mut g = circuit(40, 3.0);
        for station in &mut g.nodes {
            let [x, y] = station.at;
            station.at = [x - y, x + y];
        }
        let p = plan(&g, &Options::default());
        let long = distance(p[0], p[20]);
        let short = distance(p[10], p[30]);
        assert!(long > 2.5 * short);
    }

    #[test]
    fn degenerate_input_stays_finite_and_repeatable() {
        let options = Options::default();
        assert!(plan(&Graph::default(), &options).is_empty());
        let mut g = circuit(12, 1.0);
        for node in &mut g.nodes {
            node.at = ZERO;
        }
        g.edges.push(Edge { ends: [0, 0], lines: vec![usize::MAX] });
        g.edges.push(Edge { ends: [1, usize::MAX], lines: Vec::new() });
        for at in [ZERO, [f64::MAX, f64::MIN], [f64::NAN, f64::INFINITY]] {
            g.nodes[0].at = at;
            let p = plan(&g, &options);
            assert_eq!(p, plan(&g, &options));
            assert!(p.iter().flatten().all(|q| q.is_finite()));
        }
    }
}
