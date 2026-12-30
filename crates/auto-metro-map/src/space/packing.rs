use super::{bearing, bodies, check_motion, combine, delta, distance, lengths, stops, Basis, Mesh, Problem, Row};
use crate::{
    graph::Graph,
    model::{Network, Options, Point},
    route::Routed,
};

// Approximate extra span for text, line strokes and the page margin.
pub(super) const PAGE_ALLOWANCE: f64 = 1.45;

// Keep each circuit similar as the other contours move. A connected
// pair of circuits shares one scale at their common stops.
pub(super) fn preserve_rings(mesh: &Mesh, rings: &[bool], basis: &mut Basis) -> Option<()> {
    let mut neighbours = vec![Vec::new(); mesh.points.len()];
    for (border, path) in rings.iter().zip(&mesh.paths) {
        if *border {
            for &[a, b] in path.array_windows() {
                neighbours[a].push(b);
                neighbours[b].push(a);
            }
        }
    }
    let mut seen = vec![false; neighbours.len()];
    for i in 0..neighbours.len() {
        let Some(&next) = neighbours[i].first() else { continue };
        if seen[i] {
            continue;
        }
        let relative = |[a, b]: [usize; 2]| -> Option<Row> {
            let dir = bearing(mesh.points[a], mesh.points[b])?;
            let d = super::dot(delta(mesh.points[b], mesh.points[a]), dir);
            Some(distance([a, b], dir.map(|u| u / d)))
        };
        let reference = relative([i, next])?;
        let mut pending = vec![i];
        seen[i] = true;
        while let Some(a) = pending.pop() {
            for &b in &neighbours[a] {
                if a < b {
                    basis.constrain(combine([(relative([a, b])?, 1.), (reference.clone(), -1.)]));
                }
                if !seen[b] {
                    seen[b] = true;
                    pending.push(b);
                }
            }
        }
    }
    Some(())
}

fn preserve_reflections(mesh: &Mesh, graph: &Graph, basis: &mut Basis) {
    for axis in 0..2 {
        let Some(mirror) = super::paper::reflection(mesh, graph, axis) else { continue };
        let mut pairs = mirror.iter().copied().enumerate().filter(|&(a, b)| a <= b);
        let Some((first, reflected)) = pairs.next() else { continue };
        let sum = |a: usize, b: usize| vec![(2 * a + axis, 1.), (2 * b + axis, 1.)];
        let mut across = [0.; 2];
        across[1 - axis] = 1.;
        basis.constrain(distance([first, reflected], across));
        let reference = sum(first, reflected);
        for (a, b) in pairs {
            basis.constrain(distance([a, b], across));
            basis.constrain(combine([(sum(a, b), 1.), (reference.clone(), -1.)]));
        }
    }
}

struct Axis {
    stops: [f64; 4],
    intervals: [f64; 3],
    pair: [usize; 2],
    wants: f64,
}

impl Axis {
    fn new(points: &[Point], axis: usize, centre: [Point; 2], span: f64) -> Option<Self> {
        let at = |i: usize| points[i][axis];
        let (first, last) = (
            (0..points.len()).min_by(|&a, &b| at(a).total_cmp(&at(b)))?,
            (0..points.len()).max_by(|&a, &b| at(a).total_cmp(&at(b)))?,
        );
        let [lo, hi] = [at(first), at(last)];
        let width = hi - lo;
        if width < 1e-8 {
            return None;
        }
        let start = centre[0][axis].clamp(lo, hi);
        let end = centre[1][axis].max(start).clamp(lo, hi);
        let [start, end] = if end - start < 0.12 * width { [lo + 0.3 * width, hi - 0.3 * width] } else { [start, end] };
        let inner = end - start;
        let outer = width - inner;
        // Give the centre most of the new room. On the short axis
        // shorten the outskirts first, leaving the core more intact.
        let change = span - width;
        let central = if change >= 0. { 0.72 * change } else { (change * 0.25).min(change + outer * 0.7) };
        let core = (inner + central).clamp(0.25 * span, span);
        let scale = (span - core) / outer.max(1e-8);
        Some(Self {
            stops: [lo, start, end, hi],
            intervals: [(start - lo) * scale, core, (hi - end) * scale],
            pair: [first, last],
            wants: span,
        })
    }

    fn prefer(&self, p: f64) -> f64 {
        let [lo, _, _, hi] = self.stops;
        let mut x = (lo + hi - self.wants) * 0.5;
        for (&[a, b], &len) in self.stops.array_windows().zip(&self.intervals) {
            x += len * ((p - a) / (b - a).max(1e-8)).clamp(0., 1.);
        }
        x
    }
}

pub(super) struct Plan<'a> {
    pub(super) centre: &'a [usize],
    pub(super) centre_scale: f64,
    pub(super) spans: Point,
    pub(super) evenness: f64,
}

fn keep_even(mesh: &Mesh, graph: &Graph, problem: &mut Problem, weight: f64) -> Option<()> {
    let mut lengths = Vec::new();
    let mut hops = Vec::new();
    for (path, edge) in mesh.paths.iter().zip(&graph.edges) {
        if edge.ends.iter().any(|&n| graph.nodes[n].station.is_none()) {
            continue;
        }
        let mut rows = Vec::new();
        let mut length = 0.;
        for &[a, b] in path.array_windows() {
            let d = bearing(mesh.points[a], mesh.points[b])?;
            length += super::dot(delta(mesh.points[b], mesh.points[a]), d);
            rows.push((distance([a, b], d), 1.));
        }
        lengths.push(length);
        hops.push(combine(rows));
    }
    lengths.sort_by(f64::total_cmp);
    if let Some(pitch) = crate::quality::median(&lengths) {
        for hop in hops {
            problem.prefer(&hop, pitch, weight);
        }
    }
    Some(())
}

pub(super) fn pack(
    net: &Network,
    graph: &Graph,
    routed: &Routed,
    options: &Options,
    Plan { centre, centre_scale, spans, evenness }: Plan<'_>,
) -> Option<Routed> {
    let mesh = Mesh::new(graph, routed)?;
    let mut basis = mesh.basis(graph)?;
    preserve_rings(&mesh, &super::paper::ring_edges(graph, net.lines.len()), &mut basis)?;
    preserve_reflections(&mesh, graph, &mut basis);
    let stops = stops(net, graph, options, &[]);
    let bodies = bodies(&mesh, graph, &stops);
    let mut problem = Problem { coords: basis.expand(), goals: Vec::new(), bounds: Vec::new(), walks: Vec::new() };
    problem.walks(graph, routed, &stops, &[])?;
    lengths(&mesh, graph, &stops, options.text_size, false, &mut problem)?;
    if evenness > 0. {
        keep_even(&mesh, graph, &mut problem, evenness)?;
    }
    let extrema = [0, 1].map(|k| {
        let by = |&a: &usize, &b: &usize| mesh.points[a][k].total_cmp(&mesh.points[b][k]);
        [centre.iter().copied().min_by(by), centre.iter().copied().max_by(by)]
    });
    let bounds = [0, 1].map(|i| {
        [0, 1].map(|k| extrema[k][i].map_or(if i == 0 { f64::INFINITY } else { f64::NEG_INFINITY }, |v| mesh.points[v][k]))
    });
    let mut rims = Vec::new();
    for (axis, span) in spans.into_iter().enumerate() {
        let guide = Axis::new(&mesh.points, axis, bounds, span)?;
        for (i, p) in mesh.points.iter().enumerate() {
            problem.prefer(&vec![(2 * i + axis, 1.)], guide.prefer(p[axis]), 0.15);
        }
        let direction = if axis == 0 { [1., 0.] } else { [0., 1.] };
        let width = distance(guide.pair, direction);
        problem.prefer(&width, span, 15.);
        rims.push(width);
        let [first, last] = guide.pair;
        for (i, p) in mesh.points.iter().enumerate() {
            let pad = -0.04;
            if i != first && p[axis] < guide.stops[1] {
                problem.require(&distance([first, i], direction), pad);
            }
            if i != last && p[axis] > guide.stops[2] {
                problem.require(&distance([i, last], direction), pad);
            }
        }
        if let [Some(a), Some(b)] = extrema[axis] {
            let current = mesh.points[b][axis] - mesh.points[a][axis];
            let target = (current * centre_scale).min(0.92 * span);
            problem.prefer(&distance([a, b], direction), target, 18.);
        }
    }
    let unity = spans[0].max(spans[1]);
    let aspect = combine(rims.into_iter().zip([spans[1] / unity, -spans[0] / unity]));
    problem.prefer(&aspect, PAGE_ALLOWANCE * (spans[0] - spans[1]) / unity, 65.);
    let start: Vec<_> = mesh.points.iter().flatten().copied().collect();
    // Keep the last proposal for the full geometry and labeling checks.
    let mut candidate = None;
    for _ in 0..4 {
        let Some(mut points) = problem.solve(&start) else { break };
        // Remove the free translation before sweeping for collisions.
        let shift = delta(*mesh.points.first()?, *points.first()?);
        for p in &mut points {
            for i in 0..2 {
                p[i] += shift[i];
            }
        }
        match check_motion(&mesh, &bodies, &points, &mut problem) {
            Some(true) => return Some(mesh.routed(graph.nodes.len(), &points)),
            Some(false) => candidate = Some(mesh.routed(graph.nodes.len(), &points)),
            None => break,
        }
    }
    candidate
}
