//! Choose paper proportions in projection, routing and track spacing.

use super::Mesh;
use crate::{
    continuation::Request,
    graph::Graph,
    label, math,
    model::{AspectFit, Network, Options, Point},
    quality::{Centre, PaperMetrics},
    route, shape, svg, Candidate,
};
use std::collections::{BTreeSet, BinaryHeap};

const EPS: f64 = 1e-8;

mod slack;
pub(super) mod tails;

#[derive(Clone, Copy)]
struct Strip {
    ends: [usize; 2],
    along: Point,
    across: Point,
    radius: f64,
}

impl Strip {
    fn new(mut ends: [usize; 2], points: &[Point], axis: usize, radius: f64) -> Self {
        if points[ends[0]][axis] > points[ends[1]][axis] {
            ends.swap(0, 1);
        }
        Self { ends, along: ends.map(|v| points[v][axis]), across: ends.map(|v| points[v][1 - axis]), radius }
    }

    fn band(self) -> Point {
        let [a, b] = self.across;
        [a.min(b) - self.radius, a.max(b) + self.radius]
    }

    fn slope(self) -> Option<f64> {
        let d = self.across[1] - self.across[0];
        (d.abs() > EPS).then(|| (self.along[1] - self.along[0]) / d)
    }

    // A translating segment intersects the slice at one point. At an
    // axial segment the slice sees the whole length, including both ends.
    fn at(self, cut: f64) -> Point {
        if self.slope().is_none() {
            return self.along;
        }
        let [a, b] = self.across;
        let t = ((cut - a) / (b - a)).clamp(0., 1.);
        [self.along[0] + t * (self.along[1] - self.along[0]); 2]
    }
}

type Limit = ([usize; 2], f64);

fn tie(edges: &mut Vec<Limit>, [a, b]: [usize; 2]) {
    if a != b {
        edges.extend([([a, b], 0.), ([b, a], 0.)]);
    }
}

fn clearance(a: Strip, b: Strip, band: Point, compact: bool, edges: &mut Vec<Limit>) {
    if a.ends.iter().any(|v| b.ends.contains(v)) {
        return;
    }
    let [lo, hi] = band;
    let mut gap = [f64::INFINITY; 2];
    for cut in [lo, hi].into_iter().chain(a.across).chain(b.across).filter(|v| (lo..=hi).contains(v)) {
        let ([u, v], [x, y]) = (a.at(cut), b.at(cut));
        gap[0] = gap[0].min(x - v);
        gap[1] = gap[1].min(u - y);
    }
    // Keep narrow parallel corridors at the same width.
    if let (Some(p), Some(q)) = (a.slope(), b.slope()) {
        let overlap = a.across[0].max(a.across[1]).min(b.across[0].max(b.across[1]))
            - a.across[0].min(a.across[1]).max(b.across[0].min(b.across[1]));
        let separation = (a.along[0] - b.along[0] - p * (a.across[0] - b.across[0])).abs();
        if (p - q).abs() < EPS && overlap > EPS && separation < 0.65 {
            tie(edges, [a.ends[0], b.ends[0]]);
            return;
        }
    }
    let spare = |gap: f64| if compact { (gap - a.radius - b.radius - 0.025).max(0.) } else { 0. };
    if gap[0] >= -EPS {
        edges.push(([a.ends[1], b.ends[0]], spare(gap[0])));
    } else if gap[1] >= -EPS {
        edges.push(([b.ends[1], a.ends[0]], spare(gap[1])));
    } else if a.slope().is_some() && b.slope().is_some() {
        // Preserve a crossing between two translating segments.
        let mid = (lo + hi) * 0.5;
        if (a.at(mid)[0] - b.at(mid)[0]).abs() <= (hi - lo) * 2. {
            tie(edges, [a.ends[0], b.ends[0]]);
        }
    } else {
        // An axial segment may span an existing crossing. Keep the
        // crossing between the two ends as the segment lengthens.
        let (axial, cross) = if a.slope().is_none() { (a, b) } else { (b, a) };
        if cross.slope().is_some() {
            let [x, _] = cross.at(axial.across[0]);
            if axial.along[0] < x && x < axial.along[1] {
                edges.extend([([axial.ends[0], cross.ends[0]], 0.), ([cross.ends[0], axial.ends[1]], 0.)]);
            }
        }
    }
}

// A service can enter and leave a ring. Find its bridges by a depth-first
// traversal; every edge that can be reached around the other way belongs
// to a cycle. Keep the whole cycle rigid, including intermediate stops.
pub(super) fn ring_edges(graph: &Graph, lines: usize) -> Vec<bool> {
    let mut services = vec![Vec::new(); lines];
    for (e, edge) in graph.edges.iter().enumerate() {
        for &line in &edge.lines {
            services[line].push(e);
        }
    }
    let mut ring = vec![false; graph.edges.len()];
    for service in services {
        let mut adj = vec![Vec::new(); graph.nodes.len()];
        for e in service {
            let [a, b] = graph.edges[e].ends;
            adj[a].push((b, e));
            adj[b].push((a, e));
        }
        let mut entered = vec![0; adj.len()];
        let mut low = vec![0; adj.len()];
        let mut time = 0;
        for root in 0..adj.len() {
            if entered[root] != 0 || adj[root].is_empty() {
                continue;
            }
            time += 1;
            entered[root] = time;
            low[root] = time;
            let mut stack = vec![(root, usize::MAX, 0)];
            while let Some((v, parent, i)) = stack.last_mut() {
                let (v, parent) = (*v, *parent);
                if let Some(&(w, e)) = adj[v].get(*i) {
                    *i += 1;
                    if e == parent {
                        continue;
                    }
                    if entered[w] == 0 {
                        time += 1;
                        entered[w] = time;
                        low[w] = time;
                        stack.push((w, e, 0));
                    } else {
                        low[v] = low[v].min(entered[w]);
                        ring[e] = true;
                    }
                } else {
                    stack.pop();
                    if let Some(&(p, _, _)) = stack.last() {
                        low[p] = low[p].min(low[v]);
                        ring[parent] |= low[v] <= entered[p];
                    }
                }
            }
        }
    }
    ring
}

// Propagate each preference as a lower bound. The loss on an arc is
// nonnegative, so the strongest queued bound is final when popped.
pub(super) fn envelope(edges: &[Vec<(usize, f64)>], mut result: Vec<f64>) -> Vec<f64> {
    // Nonnegative doubles have the same order as their binary encodings.
    let mut todo: BinaryHeap<_> = result.iter().enumerate().map(|(v, d)| (d.to_bits(), v)).collect();
    while let Some((bits, a)) = todo.pop() {
        let d = f64::from_bits(bits);
        if d < result[a] {
            continue;
        }
        for &(b, loss) in &edges[a] {
            let next = d - loss;
            if next > result[b] {
                result[b] = next;
                todo.push((next.to_bits(), b));
            }
        }
    }
    result
}

fn bounds(points: &[Point], axis: usize) -> Point {
    points.iter().fold([f64::INFINITY, f64::NEG_INFINITY], |[lo, hi], p| [lo.min(p[axis]), hi.max(p[axis])])
}

fn loads<'a>(mesh: &'a Mesh, net: &Network, graph: &Graph, options: &Options) -> Vec<(&'a Point, f64)> {
    let stops: Vec<_> = graph.nodes.iter().zip(&mesh.points).filter_map(|(n, p)| Some((&net.stations[n.station?], p))).collect();
    stops
        .iter()
        .map(|&(s, p)| {
            let neighbours = stops.iter().filter(|(_, q)| (0..2).all(|k| (q[k] - p[k]).abs() < 2.5)).count();
            let size = options.text_size * options.label_scale();
            let width = label::text_width(label::name(s, &options.language), size).clamp(0., 4.);
            let width = if width.is_finite() { width } else { 0. };
            (p, (1. + width) * (neighbours.min(12) as f64).sqrt())
        })
        .collect()
}

fn preferences(mesh: &Mesh, stops: &[(&Point, f64)], axis: usize) -> Vec<f64> {
    let [lo, hi] = bounds(&mesh.points, axis);
    let total = stops.iter().map(|(_, w)| w).sum::<f64>().max(1.);
    mesh.points
        .iter()
        .map(|p| {
            let density = stops.iter().map(|(q, w)| (0.5 + (p[axis] - q[axis]) / 3.).clamp(0., 1.) * w).sum::<f64>();
            (0.25 * (p[axis] - lo) / (hi - lo).max(EPS) + 0.75 * density / total).min(1.)
        })
        .collect()
}

pub(super) fn reflection(mesh: &Mesh, graph: &Graph, axis: usize) -> Option<Vec<usize>> {
    let points = &mesh.points;
    let [lo, hi] = bounds(points, axis);
    let mut mirror = Vec::with_capacity(points.len());
    let marker = |i: usize| graph.nodes.get(i).is_some_and(|n| n.station.is_some());
    for (v, p) in points.iter().enumerate() {
        let w = points.iter().enumerate().position(|(w, q)| {
            (lo + hi - p[axis] - q[axis]).abs() < EPS && (p[1 - axis] - q[1 - axis]).abs() < EPS && marker(v) == marker(w)
        })?;
        mirror.push(w);
    }
    if !mirror.iter().enumerate().all(|(v, &w)| mirror[w] == v) {
        return None;
    }
    let pair = |a, b| [usize::min(a, b), usize::max(a, b)];
    let tracks: BTreeSet<_> = mesh.paths.iter().flat_map(|p| p.array_windows().map(|&[a, b]| pair(a, b))).collect();
    tracks.iter().all(|&[a, b]| tracks.contains(&pair(mirror[a], mirror[b]))).then_some(mirror)
}

struct Profile {
    forward: Vec<Vec<(usize, f64)>>,
    backward: Vec<Vec<(usize, f64)>>,
    mirrors: Vec<(bool, Vec<usize>)>,
    want: Vec<f64>,
}

impl Profile {
    fn offsets(&self, amount: f64) -> Vec<f64> {
        let first = envelope(&self.backward, self.want.iter().map(|p| (1. - p) * amount).collect());
        let last = envelope(&self.forward, self.want.iter().map(|p| p * amount).collect());
        let mut values: Vec<_> = last.iter().zip(first).map(|(a, b)| (a - b) * 0.5).collect();
        for (reverse, mirror) in &self.mirrors {
            let original = values.clone();
            let sign = if *reverse { -1. } else { 1. };
            for (v, &w) in values.iter_mut().zip(mirror) {
                *v = (*v + sign * original[w]) * 0.5;
            }
        }
        values
    }
}

/// Each inequality lets the second boundary move back by its spare
/// clearance. With no spare, the two objects can only move apart.
fn profile(mesh: &Mesh, net: &Network, graph: &Graph, options: &Options, axis: usize, compact: Option<[Point; 2]>) -> Profile {
    let ring = ring_edges(graph, net.lines.len());
    let budget = compact.is_none().then(|| slack::budgets(mesh, graph, net.lines.len()));
    let mut edges = Vec::new();
    let mut strips = Vec::new();
    for (i, node) in graph.nodes.iter().enumerate() {
        if node.station.is_some() {
            strips.push(Strip::new([i; 2], &mesh.points, axis, 0.22));
        }
    }
    for (i, p) in mesh.paths.iter().enumerate() {
        let radius = graph.edges[i].lines.len().max(1) as f64 * 0.08;
        let pieces: Vec<_> = p.array_windows().map(|&ends| Strip::new(ends, &mesh.points, axis, radius)).collect();
        let length = pieces.iter().filter(|s| s.slope().is_none()).map(|s| s.along[1] - s.along[0]).sum::<f64>();
        for s in pieces {
            if s.slope().is_some() || ring[i] {
                tie(&mut edges, s.ends);
            } else if let Some([min, max]) = compact {
                let within = s.along[0] >= min[axis]
                    && s.along[1] <= max[axis]
                    && s.across[0] >= min[1 - axis]
                    && s.across[0] <= max[1 - axis];
                let old = s.along[1] - s.along[0];
                let at_station = s.ends.iter().any(|&v| graph.nodes.get(v).is_some_and(|n| n.station.is_some()));
                let minimum = if at_station { options.text_size * 2.2 + 0.14 } else { 0.23 };
                // Preserve most of the space next to the clustered
                // transfers. A clear outer interval can give up more.
                let minimum = minimum.max(old * if within { 0.86 } else { 0.37 });
                let [a, b] = s.ends;
                edges.extend([([a, b], (old - minimum).max(0.)), ([b, a], 0.)]);
            } else {
                let [a, b] = s.ends;
                let allowance = budget.as_ref().map_or(0., |d| d[i]) * (s.along[1] - s.along[0]) / length.max(EPS);
                edges.extend([([a, b], 0.), ([b, a], allowance)]);
            }
            strips.push(s);
        }
    }
    for &ends in &graph.links {
        tie(&mut edges, ends);
    }
    strips.sort_by(|a, b| a.band()[0].total_cmp(&b.band()[0]));
    for (i, &a) in strips.iter().enumerate() {
        for &b in &strips[i + 1..] {
            let [lo, hi] = [b.band()[0], a.band()[1].min(b.band()[1])];
            if hi < lo {
                break;
            }
            clearance(a, b, [lo, hi], compact.is_some(), &mut edges);
        }
    }
    let n = mesh.points.len();
    let mirrors: Vec<_> = [axis, 1 - axis].into_iter().filter_map(|k| Some((k == axis, reflection(mesh, graph, k)?))).collect();
    for (reverse, mirror) in &mirrors {
        for k in 0..edges.len() {
            let (ends, allowance) = edges[k];
            let [a, b] = ends.map(|v| mirror[v]);
            edges.push((if *reverse { [b, a] } else { [a, b] }, allowance));
        }
    }
    edges.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    edges.dedup();
    let mut forward = vec![Vec::new(); n];
    let mut backward = vec![Vec::new(); n];
    for ([a, b], allowance) in edges {
        forward[a].push((b, allowance));
        backward[b].push((a, allowance));
    }
    let want = if let Some([min, max]) = compact {
        let [lo, hi] = bounds(&mesh.points, axis);
        let start = min[axis].clamp(lo, hi);
        let end = max[axis].max(start).clamp(lo, hi);
        let centre = 0.85 * (end - start);
        mesh.points
            .iter()
            .map(|p| {
                let x = p[axis];
                let used = x - lo - 0.85 * (x - start).clamp(0., end - start);
                (1. - used / (hi - lo - centre).max(EPS)).clamp(0., 1.)
            })
            .collect()
    } else {
        preferences(mesh, &loads(mesh, net, graph, options), axis)
    };
    Profile { forward, backward, mirrors, want }
}

fn resize(mesh: &Mesh, profile: &Profile, axis: usize, count: usize, growth: f64) -> Option<route::Routed> {
    let [low, high] = bounds(&mesh.points, axis);
    let goal = high - low + growth;
    let span = |offsets: &[f64]| {
        let [lo, hi] = mesh.points.iter().zip(offsets).fold([f64::INFINITY, f64::NEG_INFINITY], |[lo, hi], (p, d)| {
            let v = p[axis] + d;
            [lo.min(v), hi.max(v)]
        });
        hi - lo
    };
    let sign = growth.signum();
    let (mut lo, mut hi) = (0., 3. * growth.abs());
    let mut best = profile.offsets(hi);
    for _ in 0..9 {
        let mid = (lo + hi) * 0.5;
        let offsets = profile.offsets(mid);
        let width = span(&offsets);
        if (width - goal).abs() < (span(&best) - goal).abs() {
            best = offsets;
        }
        if sign * (width - goal) < 0. {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    if sign * (span(&best) - (high - low)) < EPS {
        return None;
    }
    let mut points = mesh.points.clone();
    for (p, d) in points.iter_mut().zip(best) {
        p[axis] += d;
    }
    Some(mesh.routed(count, &points))
}

struct Measured {
    candidate: Candidate,
    page: svg::PageDetails,
    size: Point,
    actual: f64,
    metrics: PaperMetrics,
    lost_walks: usize,
    lost_badges: usize,
}

impl Measured {
    fn geometry_fits(&self, base: &Self) -> bool {
        let q = &self.candidate.report;
        let b = &base.candidate.report;
        q.hard_violations == 0 && q.bends.saturating_mul(10) <= b.bends.saturating_mul(11) && q.ring_error <= b.ring_error + 1e-7
    }

    fn fits(&self, base: &Self, original: PaperMetrics, target: f64) -> bool {
        self.geometry_fits(base)
            && self.candidate.report.labelled >= base.candidate.report.labelled
            && self.candidate.map.continuations.len() >= base.candidate.map.continuations.len()
            && (target >= 1.
                || (self.metrics.long_hop_ratio <= 1.2 * original.long_hop_ratio + EPS
                    && self.metrics.centre_area + EPS >= 0.8 * original.centre_area))
    }

    fn usable_geometry(&self, base: &Self) -> bool {
        self.geometry_fits(base) && self.candidate.report.labelled + 4 >= base.candidate.report.labelled
    }

    fn error(&self, target: f64) -> f64 {
        (math::ln(self.actual) - math::ln(target)).abs()
    }

    fn geometry_error(&self, target: f64) -> f64 {
        (math::ln(self.size[0] / self.size[1]) - math::ln(target)).abs()
    }

    fn rank(&self, target: f64) -> (bool, usize, f64) {
        let error = self.error(target);
        let outside = (self.actual / target - 1.).abs() > 0.03;
        // At the right proportions, a smaller page gives the same text
        // more room on a fixed sheet. Keep the transfer core prominent.
        let ink = math::ln(self.size[0].max(self.size[1]));
        let core = math::ln(self.metrics.centre_area.max(0.0001));
        let cost = if outside {
            error + (0.003 * self.lost_badges as f64 + 0.008 * self.lost_walks as f64).min(0.02)
        } else {
            0.28 * ink - 0.13 * core + error
        };
        (outside, if outside { 0 } else { self.lost_walks + self.lost_badges }, cost)
    }
}

fn route_for_paper(
    graph: &Graph,
    centre: &Centre<'_>,
    tails: &tails::Tails,
    options: &Options,
    factor: f64,
) -> Option<route::Routed> {
    let mut warped = graph.clone();
    let scale = factor.sqrt();
    let portrait = options.target_aspect_ratio.is_some_and(|target| target <= 1.) && factor < 1.;
    // The inner map gets more of the long axis. Keep the compression
    // continuous at the edge of the interchange district.
    let focus = if portrait { 0.75 } else { 0. };
    let scales = [scale, 1. / scale].map(|s| {
        [
            math::powf(s, if s < 1. { 1. - 0.8 * focus } else { 1. + 0.7 * focus }),
            math::powf(s, if s < 1. { 1. + 0.95 * focus } else { 1. - 0.75 * focus }),
        ]
    });
    let split = 1.6 * centre.radius;
    for node in &mut warped.nodes {
        let from = [0, 1].map(|k| node.at[k] - centre.at[k]);
        node.at = [0, 1].map(|k| {
            let d = from[k];
            let [inner, outer] = scales[k];
            d.signum() * (d.abs().min(split) * inner + (d.abs() - split).max(0.) * outer)
        });
        if portrait {
            // Give the lateral ends a direction along the longer sides.
            let x = from[0];
            node.at[1] -= 0.7 * x.signum() * (x.abs() - 1.4 * centre.radius).max(0.) * (1. - factor);
        }
    }
    let mut targets = shape::plan(&warped, options);
    tails.compact(graph, centre, &mut targets, options);
    route::for_paper(graph, &targets, options).ok()
}

pub(super) fn many_walks(graph: &Graph) -> bool {
    graph.links.len() as f64 >= graph.nodes.len() as f64 * 0.045
}

struct Sheet<'a> {
    net: &'a Network,
    graph: &'a Graph,
    options: &'a Options,
    requests: &'a [Request],
    centre: Centre<'a>,
    target: f64,
    original: PaperMetrics,
    important_walks: Vec<[usize; 2]>,
    natural_badges: Vec<[usize; 2]>,
    legend: crate::model::MapLegend,
}

struct Choices {
    layouts: Vec<Measured>,
    best: usize,
    guide: usize,
    original: PaperMetrics,
}

impl Choices {
    fn add(&mut self, candidate: Measured, target: f64) {
        if candidate.usable_geometry(&self.layouts[0])
            && candidate.geometry_error(target) < self.layouts[self.guide].geometry_error(target)
        {
            self.guide = self.layouts.len();
        }
        if candidate.fits(&self.layouts[0], self.original, target)
            && candidate.rank(target) < self.layouts[self.best].rank(target)
        {
            self.best = self.layouts.len();
        }
        self.layouts.push(candidate);
    }

    fn meets(&self, target: f64) -> bool {
        !self.layouts[self.best].rank(target).0
    }

    fn base(&self) -> &Measured {
        &self.layouts[0]
    }
}

impl Sheet<'_> {
    fn measure(&self, mut candidate: Candidate) -> Measured {
        candidate.map.protected_walks.clone_from(&self.important_walks);
        if !self.legend.routing {
            candidate.map.legend.clone_from(&self.legend);
        }
        let page = svg::page_details(&candidate.map, self.options.text_size, Some(self.target));
        let size = page.nominal_size;
        let painted = svg::search_page_size(page.size, self.target);
        let actual = painted[0] / painted[1];
        let metrics = self.centre.measure(&candidate.map, painted);
        let lost_walks = self.important_walks.iter().filter(|p| !page.walks.contains(p)).count();
        let lost_badges = self.natural_badges.iter().filter(|p| !page.badges.contains(p)).count();
        Measured { candidate, page, size, actual, metrics, lost_walks, lost_badges }
    }

    fn quarter_turn(&self, choices: &mut Choices) {
        let base = choices.base();
        let turned = (math::ln(self.target) + math::ln(base.actual)).abs();
        if turned + 0.25 >= base.error(self.target) {
            return;
        }
        let Some(mut routed) = route::from_map(self.graph, &base.candidate.map) else { return };
        let rotate = |[x, y]: Point| [-y, x];
        routed.at.iter_mut().chain(routed.paths.iter_mut().flatten()).for_each(|p| *p = rotate(*p));
        let mut requests = self.requests.to_vec();
        for r in &mut requests {
            r.dir = rotate(r.dir);
        }
        let candidate = Candidate::measure(self.net, self.graph, &routed, self.options, &requests);
        let guide = choices.guide;
        choices.add(self.measure(candidate), self.target);
        choices.guide = guide;
    }

    fn arrange(&self, routed: &route::Routed) -> Measured {
        self.measure(Candidate::measure(self.net, self.graph, routed, self.options, self.requests))
    }

    fn reroute(&self, choices: &mut Choices) {
        let target = self.target;
        let [w, h] = choices.base().size;
        let ratio = target / (w / h);
        let narrowing = target <= 1. && ratio < 0.85;
        let tails = tails::Tails::new(self.graph);
        // A squeezed lattice needs room for short walking transfers.
        let minimum = if many_walks(self.graph) { 0.39 } else { 0.27 };
        let mut factor = (ratio * if narrowing { 0.78 + 0.14 * ratio } else { 1. }).clamp(minimum, 3.75);
        if narrowing && ratio < 0.72 && self.graph.links.len() > 20 {
            // A connected centre can afford a stronger initial projection.
            factor = minimum;
        }
        let passes =
            if (0.85..=1.2).contains(&ratio) || self.graph.links.len() > 20 || self.graph.nodes.len() < 180 { 1 } else { 2 };
        let mut previous = 1.;
        for _ in 0..passes {
            factor = (factor * 100.).round() / 100.;
            if (factor - previous).abs() < EPS || choices.meets(target) {
                break;
            }
            previous = factor;
            let Some(routed) = route_for_paper(self.graph, &self.centre, &tails, self.options, factor) else {
                factor = if factor < 1. { 1.12 * factor } else { 0.88 * factor };
                continue;
            };
            if routed.paths.iter().any(|p| p.len() > 4) {
                factor = factor.sqrt();
                continue;
            }
            let candidate = self.measure(crate::choose_spacing(self.net, self.graph, &routed, self.options, self.requests));
            let useful = candidate.usable_geometry(choices.base()) && candidate.error(target) < 0.55;
            let next = if useful || target >= 1. {
                factor * math::powf(target / candidate.actual, 1.12)
            } else {
                (factor + ratio) * 0.5 * if factor < 1. { 1.1 } else { 0.9 }
            };
            factor = next.clamp(minimum, 3.75);
            let ring_changed = candidate.candidate.report.ring_error > 1.1 * choices.base().candidate.report.ring_error + 0.25;
            choices.add(candidate, target);
            if ring_changed || useful && self.graph.nodes.len() > 240 {
                break;
            }
        }
    }

    fn compact(&self, choices: &mut Choices, seed: usize) {
        let target = self.target;
        let usable = &choices.layouts[seed];
        let [w, h] = usable.size;
        let axis = usize::from(w / h < target);
        // Shorten the long dimension before adding room to the other one.
        let excess = (if axis == 0 { h * target - w } else { w / target - h }) / svg::DEFAULT_SCALE;
        let Some(mesh) = self.mesh(usable) else { return };
        let bounds = self.centre.bounds(&usable.candidate.map);
        let profile = profile(&mesh, self.net, self.graph, self.options, axis, Some(bounds));
        for fraction in [1., 0.75] {
            let Some(route) = resize(&mesh, &profile, axis, self.graph.nodes.len(), excess * fraction) else { break };
            let trial = self.arrange(&route);
            if trial.usable_geometry(choices.base()) && trial.geometry_error(target) < usable.geometry_error(target) {
                choices.add(trial, target);
                break;
            }
        }
    }

    fn pack(&self, choices: &mut Choices, limit: usize) {
        let seed = &choices.layouts[choices.guide];
        let base = choices.base();
        let target = self.target;
        let Some(routed) = route::from_map(self.graph, &seed.candidate.map) else { return };
        let [w, h] = base.size;
        let area = |choice: &Measured| choice.size[0] * choice.size[1];
        let current_area = area(seed);
        let ratio = target / (w / h);
        let mut next_area = area(base) * math::powf(current_area / area(base), 0.22);
        if ratio > 1.65 {
            next_area *= 1.10;
        }
        let needed = self.original.centre_area.max(seed.metrics.centre_area) * next_area * if target < 1. { 1.24 } else { 1.12 };
        let mut centre_scale = (needed / (seed.metrics.centre_area * current_area).max(EPS)).sqrt().clamp(0.4, 2.5);
        let evenness = if target < 1. { (2.08 - self.original.long_hop_ratio).clamp(0., 0.6) * 8. } else { 0. };
        let ids = self.centre.indices(&seed.candidate.map);
        let mut aim = target.clamp(0.1, 10.);
        let mut packed = Vec::new();
        let passes = if self.graph.nodes.len() > 400 || (0.85..=1.2).contains(&ratio) { 1 } else { 2 };
        for _ in 0..passes.min(limit) {
            let spans = [(next_area * aim).sqrt(), (next_area / aim).sqrt()]
                .map(|d| (d / svg::DEFAULT_SCALE - super::packing::PAGE_ALLOWANCE).max(2.));
            let plan = super::packing::Plan { centre: &ids, centre_scale, spans, evenness };
            let Some(r) = super::packing::pack(self.net, self.graph, &routed, self.options, plan) else { break };
            let mut candidate = self.arrange(&r);
            if candidate.candidate.report.hard_violations == 0
                && candidate.candidate.report.labelled < base.candidate.report.labelled
            {
                for scale in [1.09, 1.23, 1.44, 1.68] {
                    let Some(larger) = super::dilate(&r, scale) else { break };
                    let trial = self.arrange(&larger);
                    if trial.fits(base, self.original, target) {
                        candidate = trial;
                        break;
                    }
                }
            }
            let error = (candidate.actual / target - 1.).abs();
            let fits = candidate.fits(base, self.original, target);
            if fits && error > 0.03 && error < 0.055 {
                if let Some(trial) = self.nudge(&candidate).filter(|m| !m.rank(target).0 && m.fits(base, self.original, target)) {
                    packed.extend([candidate, trial]);
                    break;
                }
            }
            aim = (aim * math::powf((target / candidate.actual).clamp(0.69, 1.48), 1.22)).clamp(0.1, 10.);
            if candidate.candidate.report.labelled < base.candidate.report.labelled {
                next_area *= 1.25;
            } else if target < 1. && candidate.metrics.centre_area < 0.87 * self.original.centre_area {
                centre_scale *= 1.32;
                if error > 0.15 {
                    next_area *= 1.16;
                }
            }
            packed.push(candidate);
            if fits && error <= 0.03 {
                break;
            }
        }
        for candidate in packed {
            choices.add(candidate, target);
        }
    }

    fn turn_tails(&self, choices: &mut Choices) {
        let seed = &choices.layouts[choices.best];
        if seed.actual <= self.target || seed.actual >= 1.25 * self.target {
            return;
        }
        let [w, h] = seed.size;
        let needed = (w / self.target - h) / svg::DEFAULT_SCALE;
        let Some(routed) = route::from_map(self.graph, &seed.candidate.map) else { return };
        for route in tails::Tails::new(self.graph).turn(self.graph, &routed, needed) {
            choices.add(self.arrange(&route), self.target);
            if choices.meets(self.target) {
                break;
            }
        }
    }

    fn mesh(&self, measured: &Measured) -> Option<Mesh> {
        route::from_map(self.graph, &measured.candidate.map).and_then(|r| Mesh::new(self.graph, &r))
    }

    fn nudge(&self, result: &Measured) -> Option<Measured> {
        let [w, h] = result.size;
        let axis = usize::from(w / h > self.target);
        let growth = (if axis == 0 { h * self.target - w } else { w / self.target - h }) / svg::DEFAULT_SCALE;
        if result.error(self.target) <= EPS || !(0. ..=result.size[axis] / svg::DEFAULT_SCALE * 0.16).contains(&growth) {
            return None;
        }
        let mesh = self.mesh(result)?;
        let profile = profile(&mesh, self.net, self.graph, self.options, axis, None);
        let route = resize(&mesh, &profile, axis, self.graph.nodes.len(), growth)?;
        Some(self.arrange(&route))
    }
}

pub(crate) fn fit(
    net: &Network,
    graph: &Graph,
    options: &Options,
    requests: &[Request],
    natural: Candidate,
    target: f64,
) -> (Candidate, svg::PageDetails) {
    let centre = Centre::from_graph(net, graph);
    let page = svg::page_details(&natural.map, options.text_size, None);
    let original = centre.measure(&natural.map, svg::page_size(page.size, None));
    let mut important_walks = page.walks;
    important_walks.extend(natural.map.protected_walks.iter().copied());
    important_walks.sort_unstable();
    important_walks.dedup();
    let sheet = Sheet {
        net,
        graph,
        options,
        requests,
        centre,
        target,
        original,
        important_walks,
        natural_badges: page.badges,
        legend: natural.map.legend.clone(),
    };
    let mut choices = Choices { layouts: vec![sheet.measure(natural)], best: 0, guide: 0, original };
    if !choices.meets(target) && choices.base().error(target) > 1.1 {
        sheet.quarter_turn(&mut choices);
    }
    // Keep exact geometric symmetries from the natural drawing.
    let symmetric = !choices.meets(target)
        && sheet.mesh(choices.base()).is_some_and(|mesh| {
            (0..2).filter_map(|axis| reflection(&mesh, graph, axis)).any(|mirror| mirror.iter().enumerate().any(|(a, &b)| a != b))
        });
    if !choices.meets(target) && !symmetric {
        sheet.reroute(&mut choices);
    }
    if !choices.meets(target) && choices.layouts[choices.guide].geometry_error(target) > 0.03 {
        let guide = choices.guide;
        sheet.compact(&mut choices, guide);
    }
    if !choices.meets(target) {
        let old = choices.best;
        sheet.pack(&mut choices, 2);
        if target < 1. && !choices.meets(target) && choices.best != old {
            let best = choices.best;
            sheet.compact(&mut choices, best);
        }
    }
    if target < 1. && !symmetric && !choices.meets(target) {
        let guide = choices.guide;
        sheet.turn_tails(&mut choices);
        if choices.guide != guide && !choices.meets(target) {
            sheet.pack(&mut choices, 1);
        }
    }
    if !choices.meets(target) && choices.base().error(target) <= 1.1 {
        sheet.quarter_turn(&mut choices);
    }
    if !choices.meets(target) {
        if let Some(candidate) = sheet.nudge(&choices.layouts[choices.best]) {
            choices.add(candidate, target);
        }
    }
    let Measured { mut candidate, page, mut metrics, .. } = choices.layouts.swap_remove(choices.best);
    let [w, h] = svg::page_size(page.size, Some(target));
    let [sw, sh] = svg::search_page_size(page.size, target);
    metrics.centre_area *= (sw * sh) / (w * h);
    let actual = w / h;
    candidate.map.aspect = Some(AspectFit::new(target, actual));
    candidate.map.paper_omissions = page.omissions(&candidate.map);
    candidate.report.paper = Some(metrics);
    candidate.report.label_fill = page.label_fill(Some(target));
    (candidate, page)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        graph::{Edge, Node},
        model::{Line, Station},
        route::Routed,
    };

    #[test]
    fn a_symmetric_course_keeps_its_shape_and_opens_the_centre() {
        let points = [-8., -5., -1., 0., 1., 5., 8.].map(|x| [x, 0.]).to_vec();
        let edges: Vec<_> = (1..points.len()).map(|i| Edge { ends: [i - 1, i], lines: vec![0] }).collect();
        let nodes = points.iter().enumerate().map(|(i, &at)| Node { at, station: Some(i), lines: vec![0] }).collect();
        let paths = edges.iter().map(|e| e.ends.map(|v| points[v]).to_vec()).collect();
        let graph = Graph { nodes, edges, ..Graph::default() };
        let routed = Routed { at: points, paths };
        let net = Network {
            stations: ["A", "B", "Central Park", "Museum", "East Square", "F", "G"]
                .into_iter()
                .map(|name| Station { name: name.into(), ..Station::default() })
                .collect(),
            lines: vec![Line::default()],
            ..Network::default()
        };
        let mesh = Mesh::new(&graph, &routed).unwrap();
        let d = profile(&mesh, &net, &graph, &Options::default(), 0, None).offsets(2.);
        assert!(d.iter().zip(d.iter().rev()).all(|(a, b)| (a + b).abs() < EPS));
        assert!(d[4] - d[3] > d[6] - d[5]);
        let vertical = profile(&mesh, &net, &graph, &Options::default(), 1, None);
        assert!(resize(&mesh, &vertical, 1, graph.nodes.len(), 2.).is_none());
    }
}
