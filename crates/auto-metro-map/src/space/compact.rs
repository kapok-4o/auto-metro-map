//! Remove room left by the routing grid and the paper layout.

use super::{bearing, combine, delta, dilate, distance, dot, paper, paper::tails::Tails, Mesh, Problem, AXES};
use crate::{
    continuation::Request,
    graph::Graph,
    label, math,
    model::{AspectFit, Map, Network, Options, Point},
    quality::{self, Centre},
    route::{self, Routed},
    svg, Candidate,
};
use std::collections::BTreeMap;

pub(crate) mod axes;
pub(crate) mod enlarge;
mod pitch;
pub(crate) mod slide;
pub(crate) mod walking;

pub(crate) use pitch::fit_names;

const MARKER_RADIUS: f64 = 0.26;
const EPS: f64 = 1e-8;

// Each side of a projected object rides on the vertex that supports it.
// A slanted track moves as a whole. The two tips of a track on the axis
// can move independently, provided the track stays long enough.
#[derive(Clone, Copy)]
struct Footprint {
    ends: [usize; 2],
    bounds: [[f64; 2]; 4],
    support: [[usize; 2]; 4],
}

impl Footprint {
    fn segment(points: &[Point], ends: [usize; 2], radius: f64) -> Self {
        let support =
            AXES.map(|axis| if dot(points[ends[0]], axis) <= dot(points[ends[1]], axis) { ends } else { [ends[1], ends[0]] });
        let bounds = std::array::from_fn(|k| {
            let [a, b] = support[k].map(|i| dot(points[i], AXES[k]));
            [a - radius, b + radius]
        });
        Self { ends, bounds, support }
    }

    fn name(v: usize, rect: label::Rect) -> Self {
        let bounds = AXES.map(|axis| {
            let p = dot(rect.center, axis);
            let r = rect.extent(axis) + label::PAD;
            [p - r, p + r]
        });
        Self { ends: [v; 2], bounds, support: [[v; 2]; 4] }
    }
}

type Limits = Vec<Vec<(usize, f64)>>;

fn keep_apart(a: &Footprint, b: &Footprint, direction: Point, limits: &mut Limits) {
    if a.ends.iter().any(|v| b.ends.contains(v)) {
        return;
    }
    let mut best = None;
    for (k, axis) in AXES.into_iter().enumerate() {
        let speed = dot(direction, axis);
        for (left, right, move_by) in [(a, b, speed), (b, a, -speed)] {
            let gap = right.bounds[k][0] - left.bounds[k][1];
            if gap < -EPS {
                continue;
            }
            if move_by.abs() < EPS {
                return;
            }
            let x = left.support[k][1];
            let y = right.support[k][0];
            let (from, to) = if move_by > 0. { (x, y) } else { (y, x) };
            let slack = (gap - 0.005).max(0.) / move_by.abs();
            if best.is_none_or(|(_, _, old)| slack > old) {
                best = Some((from, to, slack));
            }
        }
    }
    if let Some((a, b, slack)) = best {
        limits[a].push((b, slack));
    } else {
        // The projected clearances can already be tighter than the
        // reserved pads, for instance beside a shared platform.
        for v in a.ends {
            for w in b.ends {
                limits[v].push((w, 0.));
                limits[w].push((v, 0.));
            }
        }
    }
}

fn typical_pitch(mesh: &Mesh, graph: &Graph) -> f64 {
    let distance = |a, b| {
        let [x, y] = delta(mesh.points[b], mesh.points[a]);
        math::hypot(x, y)
    };
    let mut pitches: Vec<_> = mesh
        .paths
        .iter()
        .zip(&graph.edges)
        .filter(|(_, edge)| edge.ends.iter().all(|&i| graph.nodes[i].station.is_some()))
        .map(|(path, _)| path.array_windows().map(|&[a, b]| distance(a, b)).sum())
        .collect();
    pitches.sort_unstable_by(f64::total_cmp);
    quality::median(&pitches).unwrap_or(0.)
}

fn offsets(
    mesh: &Mesh,
    graph: &Graph,
    ring: &[bool],
    names: &[(usize, label::Rect)],
    axis: usize,
    gaps: Option<&[f64]>,
) -> Vec<f64> {
    let direction = AXES[axis];
    let cross = axis ^ 1;
    let coord = |p| dot(p, direction);
    let mut limits = vec![vec![]; mesh.points.len()];
    let mut objects = Vec::new();
    for (i, node) in graph.nodes.iter().enumerate() {
        if node.station.is_some() {
            objects.push(Footprint::segment(&mesh.points, [i; 2], MARKER_RADIUS));
        }
    }
    let pitch = if gaps.is_none() { typical_pitch(mesh, graph) } else { 0. };
    let mut active = vec![gaps.is_none(); mesh.points.len()];
    for (i, (edge, path)) in graph.edges.iter().zip(&mesh.paths).enumerate() {
        let radius = 0.08 * edge.lines.len().max(1) as f64 + 0.01;
        for &[mut a, mut b] in path.array_windows() {
            if coord(mesh.points[a]) > coord(mesh.points[b]) {
                std::mem::swap(&mut a, &mut b);
            }
            let [p, q] = [mesh.points[a], mesh.points[b]];
            let old = coord(q) - coord(p);
            let axial = dot(delta(q, p), AXES[cross]).abs() < EPS;
            let spare = if !axial || ring[i] {
                0.
            } else if let Some(fractions) = gaps {
                // Reserve half a cell so a cut cannot create a short bend.
                (old * fractions[i]).min((old - 0.5 - EPS).max(0.))
            } else {
                let stop = |v: usize| graph.nodes.get(v).is_some_and(|n| n.station.is_some());
                let minimum = if stop(a) && stop(b) {
                    (MARKER_RADIUS * 2. + (radius - 0.09).max(0.)).max(pitch * 0.9)
                } else {
                    0.25_f64.max((pitch * 0.4).min(old))
                };
                (old - minimum.max(old * 0.52)).max(0.)
            };
            if spare > EPS {
                active[a] = true;
                active[b] = true;
            }
            limits[a].push((b, spare));
            limits[b].push((a, 0.));
            objects.push(Footprint::segment(&mesh.points, [a, b], radius));
        }
    }
    for &[a, b] in &graph.links {
        limits[a].push((b, 0.));
        limits[b].push((a, 0.));
        objects.push(Footprint::segment(&mesh.points, [a, b], 0.025));
    }
    objects.extend(names.iter().map(|&(i, rect)| Footprint::name(i, rect)));
    objects.sort_by(|a, b| a.bounds[cross][0].total_cmp(&b.bounds[cross][0]));
    for (i, a) in objects.iter().enumerate() {
        for b in objects[i + 1..].iter().take_while(|b| b.bounds[cross][0] <= a.bounds[cross][1]) {
            keep_apart(a, b, direction, &mut limits);
        }
    }

    // Seed only the tips of the gaps. A zero allowance propagates a
    // translation to the entire attached block, including other lines.
    let [low, high] = mesh
        .points
        .iter()
        .enumerate()
        .filter(|(i, _)| active[*i])
        .map(|(_, &p)| coord(p))
        .fold([f64::INFINITY, f64::NEG_INFINITY], |[l, h], p| [l.min(p), h.max(p)]);
    let fraction = if gaps.is_some() { 1. } else { 0.55 };
    let seed = |end: f64| {
        mesh.points.iter().enumerate().map(|(i, &p)| if !active[i] { 0. } else { (end - coord(p)).abs() * fraction }).collect()
    };
    let first = paper::envelope(&limits, seed(high));
    let mut reverse = vec![vec![]; mesh.points.len()];
    for (a, row) in limits.iter().enumerate() {
        for &(b, spare) in row {
            reverse[b].push((a, spare));
        }
    }
    let last = paper::envelope(&reverse, seed(low));
    first.into_iter().zip(last).map(|(a, b)| (a - b) * 0.5).collect()
}

fn slide(mesh: &mut Mesh, names: &mut [(usize, label::Rect)], axis: usize, offsets: &[f64], fraction: f64) -> bool {
    let [low, high] = offsets.iter().fold([f64::INFINITY, f64::NEG_INFINITY], |[l, h], &p| [l.min(p), h.max(p)]);
    if fraction * (high - low) < 0.12 {
        return false;
    }
    let move_point = |point: &mut Point, i| {
        for (coordinate, direction) in point.iter_mut().zip(AXES[axis]) {
            *coordinate += offsets[i] * fraction * direction;
        }
    };
    for (i, point) in mesh.points.iter_mut().enumerate() {
        move_point(point, i);
    }
    for (i, rect) in names {
        move_point(&mut rect.center, *i);
    }
    true
}

fn extent(mesh: &Mesh, names: &[(usize, label::Rect)], axis: usize, offset: &[f64], fraction: f64) -> f64 {
    let at = |i| offset.get(i).copied().unwrap_or(0.) * fraction;
    let span = mesh.points.iter().enumerate().map(|(i, p)| [p[axis] + at(i); 2]);
    let boxes = names.iter().map(|&(i, rect)| {
        let centre = rect.center[axis] + at(i);
        let radius = rect.extent(AXES[axis]);
        [centre - radius, centre + radius]
    });
    let [low, high] = span.chain(boxes).fold([f64::INFINITY, f64::NEG_INFINITY], |[lo, hi], [a, b]| [lo.min(a), hi.max(b)]);
    high - low
}

fn two_sides(mesh: &mut Mesh, graph: &Graph, ring: &[bool], names: &mut [(usize, label::Rect)], ratio: f64) -> bool {
    let widths = [0, 1].map(|axis| extent(mesh, names, axis, &[], 0.));
    if widths.iter().any(|&w| w < EPS) {
        return false;
    }
    let movement = [0, 1].map(|axis| offsets(mesh, graph, ring, names, axis, None));
    let available = [0, 1].map(|axis| (extent(mesh, names, axis, &movement[axis], 1.) / widths[axis]).clamp(EPS, 1.));
    // Spend the clearance found on both axes together. The first move
    // is limited by what the second axis can give up, even on a page
    // that already has the requested proportions.
    let target = ratio.clamp(available[0].max(EPS), 1. / available[1].max(EPS));
    let x = available[0].max(available[1] * target);
    let reduce_to = [x, x / target];
    let first = usize::from(reduce_to[1] > reduce_to[0]);
    let second = 1 - first;
    let mut changed = false;
    for axis in [first, second] {
        let moves =
            if axis == first || !changed { movement[axis].clone() } else { offsets(mesh, graph, ring, names, axis, None) };
        let base = widths[axis];
        let wanted = reduce_to[axis] * base;
        let mut fraction = 1.;
        if extent(mesh, names, axis, &moves, 1.) < wanted {
            let (mut lo, mut hi) = (0., 1.);
            for _ in 0..7 {
                let mid = (lo + hi) * 0.5;
                if extent(mesh, names, axis, &moves, mid) > wanted {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            fraction = lo;
        }
        changed |= slide(mesh, names, axis, &moves, fraction);
    }
    changed
}

#[derive(Clone, Copy)]
struct Hop {
    stop: usize,
    near: usize,
    edge: usize,
}

fn straight_edges(mesh: &Mesh, graph: &Graph, ring: &[bool]) -> Vec<Vec<Hop>> {
    let mut edges = vec![vec![]; graph.nodes.len()];
    for (i, edge) in graph.edges.iter().enumerate() {
        if !ring[i] && mesh.paths[i].len() == 2 {
            let [a, b] = edge.ends;
            edges[a].push(Hop { stop: b, near: b, edge: i });
            edges[b].push(Hop { stop: a, near: a, edge: i });
        }
    }
    edges
}

// A crossing splits the track, but does not count as a stop. Follow only
// unambiguous straight continuations of the same service through it.
fn straight_hops(mesh: &Mesh, graph: &Graph, ring: &[bool]) -> Vec<Vec<Hop>> {
    let edges = straight_edges(mesh, graph, ring);
    let mut hops = vec![vec![]; graph.nodes.len()];
    for (start, node) in graph.nodes.iter().enumerate() {
        if node.station.is_none() {
            continue;
        }
        for &Hop { stop: first, edge, .. } in &edges[start] {
            let (mut prev, mut v, mut last) = (start, first, edge);
            while graph.nodes[v].station.is_none() {
                let mut exits =
                    edges[v].iter().filter(|h| h.stop != prev && graph.edges[h.edge].lines == graph.edges[edge].lines);
                let Some(&Hop { stop: w, edge: e, .. }) = exits.next() else { break };
                let u = delta(mesh.points[v], mesh.points[prev]);
                let d = delta(mesh.points[w], mesh.points[v]);
                if exits.next().is_some() || dot(u, d) <= 0. || (u[0] * d[1] - u[1] * d[0]).abs() > EPS {
                    break;
                }
                (prev, v, last) = (v, w, e);
            }
            if v > start && graph.nodes[v].station.is_some() {
                hops[start].push(Hop { stop: v, near: first, edge });
                hops[v].push(Hop { stop: start, near: prev, edge: last });
            }
        }
    }
    hops
}

// Reserve a marker plus one crossing stroke at 45 degrees. The geometry
// check below also tests wider bundles and nearby unrelated tracks.
const CROSSING_GAP: f64 = (MARKER_RADIUS + 0.09) / super::DIAG;

// During a cut, keep the old local correction small enough for the
// existing labels. The independent pass can validate a full move.
#[derive(Clone, Copy)]
enum Adjustment {
    Cut,
    Balance,
}

fn even_stops(mesh: &mut Mesh, graph: &Graph, neighbours: &[Vec<Hop>], adjustment: Adjustment) -> bool {
    let mut degree = vec![0; graph.nodes.len()];
    for edge in &graph.edges {
        let [a, b] = edge.ends;
        degree[a] += 1;
        degree[b] += 1;
    }
    let mut stays = vec![true; graph.nodes.len()];
    for (i, others) in neighbours.iter().enumerate() {
        if let &[a, b] = others.as_slice() {
            let u = delta(mesh.points[a.stop], mesh.points[i]);
            let v = delta(mesh.points[b.stop], mesh.points[i]);
            stays[i] = degree[i] != 2
                || graph.nodes[i].station.is_none()
                || graph.nodes[i].lines.len() != 1
                || (u[0] * v[1] - u[1] * v[0]).abs() > EPS
                || dot(u, v) >= 0.;
        }
    }
    for &i in graph.links.iter().flatten() {
        stays[i] = true;
    }
    let mut changed = false;
    for (start, others) in neighbours.iter().enumerate().filter(|(i, _)| stays[*i]) {
        for &Hop { stop: next, .. } in others {
            if stays[next] {
                continue;
            }
            let mut run = vec![start, next];
            let (mut prev, mut end) = (start, next);
            while !stays[end] {
                let two = &neighbours[end];
                (prev, end) = (end, if two[0].stop == prev { two[1].stop } else { two[0].stop });
                run.push(end);
            }
            if end <= start || (matches!(adjustment, Adjustment::Cut) && run.len() < 4) {
                continue;
            }
            let [dx, dy] = delta(mesh.points[end], mesh.points[start]);
            let shifts = run[1..run.len() - 1]
                .iter()
                .enumerate()
                .map(|(index, &v)| {
                    let t = (index + 1) as f64 / (run.len() - 1) as f64;
                    let q = [mesh.points[start][0] + t * dx, mesh.points[start][1] + t * dy];
                    (v, delta(q, mesh.points[v]))
                })
                .collect::<Vec<_>>();
            let pitch = math::hypot(dx, dy) / (run.len() - 1) as f64;
            // Use one fraction for the whole run to preserve station order.
            let mut fraction = 1_f64;
            for &(v, [x, y]) in &shifts {
                let distance = math::hypot(x, y);
                if matches!(adjustment, Adjustment::Cut) && distance > 0.2 * pitch + EPS {
                    fraction = 0.;
                    break;
                }
                for hop in &neighbours[v] {
                    if hop.near != hop.stop {
                        let gap = delta(mesh.points[hop.near], mesh.points[v]);
                        if dot(gap, [x, y]) > 0. {
                            let spare = math::hypot(gap[0], gap[1]) - CROSSING_GAP;
                            fraction = fraction.min(spare.max(0.) / distance);
                        }
                    }
                }
            }
            for (v, [x, y]) in shifts {
                if fraction * math::hypot(x, y) > EPS {
                    mesh.points[v][0] += x * fraction;
                    mesh.points[v][1] += y * fraction;
                    changed = true;
                }
            }
        }
    }
    changed
}

// A transfer can pin a long hop between two short ones. Solve for small
// displacements together. Anchor transfers by service count and use
// the same weight for adjacent straight intervals as in lengths().
fn share_at_junctions(mesh: &Mesh, graph: &Graph, ring: &[bool], hops: &[Vec<Hop>]) -> Option<Vec<Point>> {
    let mut pairs = Vec::new();
    let mut uneven = false;
    for (v, row) in hops.iter().enumerate() {
        for (i, a) in row.iter().enumerate() {
            for b in &row[i + 1..] {
                if !graph.edges[a.edge].lines.iter().any(|l| graph.edges[b.edge].lines.contains(l)) {
                    continue;
                }
                let [p, q, r] = [a.stop, v, b.stop].map(|j| mesh.points[j]);
                let dir = bearing(p, q)?;
                if bearing(q, r)? != dir {
                    continue;
                }
                let difference = dot(delta(r, q), dir) - dot(delta(q, p), dir);
                uneven |= difference.abs() > EPS;
                pairs.push(([a.stop, v, b.stop], dir, difference));
            }
        }
    }
    if !uneven {
        return None;
    }
    let mut basis = mesh.basis(graph)?;
    // Where interpolation used up the clearance, translate the crossing
    // and its adjacent marker together instead of closing the gap again.
    for (v, row) in hops.iter().enumerate() {
        for h in row.iter().filter(|h| h.near != h.stop) {
            let [p, q] = [mesh.points[v], mesh.points[h.near]];
            if crate::shape::distance(p, q) <= CROSSING_GAP + EPS {
                basis.constrain(distance([v, h.near], bearing(p, q)?));
            }
        }
    }
    // In displacement coordinates equal components translate a walk
    // without rotating or stretching it. Keep ring vertices fixed.
    for &ends in &graph.links {
        for axis in &AXES[..2] {
            basis.constrain(distance(ends, *axis));
        }
    }
    for (path, &closed) in mesh.paths.iter().zip(ring) {
        if closed {
            for &v in path {
                for k in 0..2 {
                    basis.constrain(vec![(2 * v + k, 1.)]);
                }
            }
        }
    }
    let mut problem = Problem { coords: basis.expand(), goals: vec![], bounds: vec![], walks: vec![] };
    for (i, row) in problem.coords.iter().enumerate() {
        let weight = graph.nodes.get(i / 2).map_or(1., |node| node.lines.len().max(1) as f64);
        problem.goals.push((row.clone(), 0., weight));
    }
    for ([a, b, c], dir, difference) in pairs {
        let row = combine([(distance([a, b], dir), 1.), (distance([b, c], dir), -1.)]);
        problem.prefer(&row, difference, 2.);
    }
    let shifts = problem.solve(&vec![0.; problem.coords.len()])?;
    let points: Vec<_> = mesh.points.iter().zip(shifts).map(|(p, s)| [p[0] + s[0], p[1] + s[1]]).collect();
    for path in &mesh.paths {
        for &[a, b] in path.array_windows() {
            if bearing(points[a], points[b])? != bearing(mesh.points[a], mesh.points[b])? {
                return None;
            }
        }
    }
    Some(points)
}

fn label_stops(map: &Map) -> Vec<usize> {
    let station_of: BTreeMap<_, _> = map.stations.iter().enumerate().rev().map(|(i, station)| (station.id.as_str(), i)).collect();
    map.labels.iter().map(|name| station_of[name.station.as_str()]).collect()
}

// A crossing can split one long interval into several ordinary-looking
// edges. Compare whole intervals, then apportion the excess by length.
fn gap_fractions(mesh: &Mesh, graph: &Graph, lines: usize) -> Vec<f64> {
    let mut shrink: Vec<f64> = graph.edges.iter().map(|e| f64::from(!e.lines.is_empty())).collect();
    super::intervals::each_line(mesh, graph, lines, |edges, _, hops| {
        let mut at = vec![Vec::new(); graph.nodes.len()];
        for (i, hop) in hops.iter().enumerate() {
            for v in hop.ends {
                at[v].push(i);
            }
        }
        // Shared track can only give up what every service can spare.
        let mut served = vec![false; graph.edges.len()];
        for (i, hop) in hops.iter().enumerate() {
            let neighbour =
                hop.ends.iter().flat_map(|&v| &at[v]).filter(|&&j| j != i).map(|&j| hops[j].length).fold(0., f64::max);
            let fraction = if neighbour > EPS && hop.length + EPS >= 2. * neighbour { 1. - neighbour / hop.length } else { 0. };
            for &e in &hop.edges {
                served[e] = true;
                shrink[e] = shrink[e].min(fraction);
            }
        }
        for &e in edges {
            if !served[e] {
                shrink[e] = 0.;
            }
        }
    });
    shrink
}

fn close_gaps(mesh: &mut Mesh, graph: &Graph, ring: &[bool], names: &mut [(usize, label::Rect)], gaps: &[f64]) -> bool {
    let mut changed = false;
    for axis in 0..AXES.len() {
        // Do not move disconnected components just because the ends of a
        // gap in another component tried to move. A cycle can pin both ends.
        let can_shorten = |mesh: &Mesh, moves: Option<&[f64]>| {
            mesh.paths.iter().enumerate().any(|(i, path)| {
                !ring[i]
                    && gaps[i] > EPS
                    && path.array_windows().any(|&[a, b]| {
                        let d = delta(mesh.points[b], mesh.points[a]);
                        dot(d, AXES[axis ^ 1]).abs() < EPS && moves.is_none_or(|offset| (offset[a] - offset[b]).abs() > EPS)
                    })
            })
        };
        if !can_shorten(mesh, None) {
            continue;
        }
        let moves = offsets(mesh, graph, ring, names, axis, Some(gaps));
        if can_shorten(mesh, Some(&moves)) {
            changed |= slide(mesh, names, axis, &moves, 1.);
        }
    }
    changed
}

fn cut(graph: &Graph, route: &Routed, map: &Map, size: f64, gaps: Option<&[f64]>) -> Option<Map> {
    let mut mesh = Mesh::new(graph, route)?;
    let label_ids = label_stops(map);
    let mut names: Vec<_> = label_ids.iter().zip(&map.labels).map(|(&i, name)| (i, label::name_box(name, size))).collect();
    let ring = paper::ring_edges(graph, map.lines.len());
    let changed = if let Some(gaps) = gaps {
        close_gaps(&mut mesh, graph, &ring, &mut names, gaps)
    } else if let Some(fit) = map.aspect {
        two_sides(&mut mesh, graph, &ring, &mut names, fit.target / fit.actual)
    } else {
        let mut changed = false;
        for axis in 0..AXES.len() {
            let moves = offsets(&mesh, graph, &ring, &names, axis, None);
            changed |= slide(&mut mesh, &mut names, axis, &moves, 1.);
        }
        changed
    };
    if !changed {
        return None;
    }
    if gaps.is_none() {
        let edges = straight_edges(&mesh, graph, &ring);
        even_stops(&mut mesh, graph, &edges, Adjustment::Cut);
    }
    Some(shifted_map(map, route, &mesh, &label_ids))
}

// Work in displacements, so pinning a ring vertex to zero keeps its
// original coordinates exactly. A nearby station can borrow length from
// the approaches while every segment keeps its bearing.
pub(crate) fn room_for_names(graph: &Graph, map: &Map, crowded: &[usize], strength: f64) -> Option<Map> {
    redistribute(graph, map, Some((crowded, strength)))
}

// On imported routes turns are given, but their position along a hop is
// free. Try moving short arms away from their stations without changing
// the step vectors of walking links or any of the service cycles.
pub(crate) fn ease_bends(graph: &Graph, map: &Map) -> Option<Map> {
    redistribute(graph, map, None)
}

fn redistribute(graph: &Graph, map: &Map, opening: Option<(&[usize], f64)>) -> Option<Map> {
    let route = crate::route::from_map(graph, map)?;
    let mut mesh = Mesh::new(graph, &route)?;
    let mut basis = mesh.basis(graph)?;
    let ring = super::paper::ring_edges(graph, map.lines.len());
    for (path, locked) in mesh.paths.iter().zip(ring) {
        if locked {
            for &i in path {
                for k in 0..2 {
                    basis.constrain(vec![(2 * i + k, 1.)]);
                }
            }
        }
    }
    if opening.is_none() {
        for &ends in &graph.links {
            for &axis in &AXES[..2] {
                basis.constrain(distance(ends, axis));
            }
        }
    }
    let mut problem = Problem { coords: basis.expand(), goals: vec![], bounds: vec![], walks: vec![] };
    let at = &mesh.points;
    for (i, &p) in at.iter().enumerate() {
        let Some((crowded, strength)) = opening else {
            for k in 0..2 {
                problem.prefer(&vec![(2 * i + k, 1.)], 0., 1.);
            }
            continue;
        };
        let (d, v) = crowded
            .iter()
            .map(|&j| {
                let v = delta(p, at[j]);
                (dot(v, v).sqrt(), v)
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))?;
        let weight = if d < 2.6 { 6. } else { 0.035 };
        let gain = strength * (2.5 / d).min(1.);
        for (k, x) in v.into_iter().enumerate() {
            problem.prefer(&vec![(2 * i + k, 1.)], x * gain, weight);
        }
    }
    for path in &mesh.paths {
        for &ends in path.array_windows() {
            let [a, b] = ends.map(|i| at[i]);
            let dir = bearing(a, b)?;
            let length = dot(delta(b, a), dir);
            let row = distance(ends, dir);
            if opening.is_none() && path.len() > 2 && length < 0.5 {
                // This goal can yield to a neighbouring marker or a fixed
                // cycle. It must never trigger global dilation.
                problem.prefer(&row, 0.62 - length, 16.);
            }
            let reserve = if opening.is_none() && path.len() > 2 { 0.51 } else { 0.8 };
            problem.require(&row, -(0.45 * length).min((length - reserve).max(0.00001)));
        }
    }
    // Keep previously disjoint strokes and platforms on their own
    // side of the separating line. Do not squeeze adjacent parcels of ink.
    let pen = map.pen_scale();
    let mut bodies: Vec<_> = (0..map.stations.len()).map(|i| Footprint::segment(at, [i, i], label::MARKER * pen)).collect();
    for (path, track) in mesh.paths.iter().zip(&map.tracks) {
        let radius = track.lines.len() as f64 * label::HALF_LINE * pen;
        bodies.extend(path.array_windows().map(|&ends| Footprint::segment(at, ends, radius)));
    }
    bodies.sort_by(|a, b| a.bounds[0][0].total_cmp(&b.bounds[0][0]));
    for (i, a) in bodies.iter().enumerate() {
        for b in &bodies[i + 1..] {
            if b.bounds[0][0] > a.bounds[0][1] + 3. {
                break;
            }
            if a.ends.iter().any(|v| b.ends.contains(v))
                || b.bounds[1][0] > a.bounds[1][1] + 3.
                || a.bounds[1][0] > b.bounds[1][1] + 3.
            {
                continue;
            }
            let (gap, ends, axis) = enlarge::separation(a, b, at, 1.);
            if gap > 0. {
                problem.require(&distance(ends, axis), -(gap * 0.4).min((gap - 0.55).max(1e-5)));
            }
        }
    }
    let offsets = problem.solve(&vec![0.; at.len() * 2])?;
    for (p, v) in mesh.points.iter_mut().zip(offsets) {
        for k in 0..2 {
            if v[k].abs() > 1e-10 {
                p[k] += v[k];
            }
        }
    }
    Some(shifted_map(map, &route, &mesh, &label_stops(map)))
}

fn shifted_map(map: &Map, route: &Routed, mesh: &Mesh, label_ids: &[usize]) -> Map {
    let mut next = map.clone();
    for (i, placed) in next.stations.iter_mut().enumerate() {
        placed.at = mesh.points[i];
    }
    for (track, path) in next.tracks.iter_mut().zip(&mesh.paths) {
        track.points = path.iter().map(|&i| mesh.points[i]).collect();
    }
    for (label, &i) in next.labels.iter_mut().zip(label_ids) {
        let [dx, dy] = delta(mesh.points[i], route.at[i]);
        label.at[0] += dx;
        label.at[1] += dy;
    }
    next
}

fn minimum_stop_gap(map: &Map) -> f64 {
    minimum_gap(map.stations.iter().map(|s| s.at).collect())
}

fn minimum_gap(mut points: Vec<Point>) -> f64 {
    points.sort_unstable_by(|a, b| a[0].total_cmp(&b[0]));
    let mut smallest = f64::INFINITY;
    for (i, &[x, y]) in points.iter().enumerate() {
        for &[u, v] in &points[i + 1..] {
            if u - x >= smallest {
                break;
            }
            if (v - y).abs() < smallest {
                smallest = smallest.min(math::hypot(u - x, v - y));
            }
        }
    }
    smallest
}

pub(crate) fn outside_walks(map: &Map) -> usize {
    map.links
        .iter()
        .filter(|&&[a, b]| {
            let [x, y] = delta(map.stations[a].at, map.stations[b].at);
            !(1. - 1e-7..=2. + 1e-7).contains(&math::hypot(x, y))
        })
        .count()
}

fn walks_fit(before: &Map, after: &Map) -> bool {
    outside_walks(after) <= outside_walks(before)
        && before.links.iter().all(|&pair| quality::walk_clear(after, pair) || !quality::walk_clear(before, pair))
}

// A single distant terminus can be invisible to the spacing quantiles.
// Slide stops back along their own track, stopping at the first bend,
// crossing, transfer or junction. No other track needs to move.
fn trim_ends(graph: &Graph, route: &Routed) -> Option<Routed> {
    let pair = |[a, b]: [usize; 2]| [a.min(b), a.max(b)];
    let mut straight = BTreeMap::new();
    let mut lengths = Vec::new();
    let mut neighbour = BTreeMap::new();
    for (i, (edge, path)) in graph.edges.iter().zip(&route.paths).enumerate() {
        if edge.ends.iter().any(|&v| graph.nodes[v].station.is_none()) {
            continue;
        }
        let length = path.array_windows().map(|&[a, b]| crate::shape::distance(a, b)).sum::<f64>();
        lengths.push(length);
        for v in edge.ends {
            for &line in &edge.lines {
                let d = neighbour.entry((v, line)).or_insert(length);
                *d = d.min(length);
            }
        }
        if path.len() == 2 {
            straight.insert(pair(edge.ends), (i, length));
        }
    }
    lengths.sort_unstable_by(f64::total_cmp);
    let pitch = quality::median(&lengths)?;
    let mut result = None;
    for branch in Tails::branches(graph, 1) {
        let mut run = Vec::new();
        let mut direction = None;
        let mut changed = false;
        for &[a, b] in branch.array_windows().rev() {
            let Some(&(i, length)) = straight.get(&pair([a, b])) else { break };
            let dir = bearing(route.at[a], route.at[b])?;
            if direction.is_some_and(|d| d != dir) {
                break;
            }
            direction = Some(dir);
            let line = graph.edges[i].lines[0];
            let target = pitch.min(neighbour[&(a, line)]).max(2. * MARKER_RADIUS);
            let step = if length + EPS >= 2. * target {
                changed = true;
                target
            } else {
                length
            };
            run.push((a, b, i, step));
        }
        if !changed {
            continue;
        }
        let next = result.get_or_insert_with(|| route.clone());
        let dir = direction?;
        for &(a, b, i, step) in run.iter().rev() {
            next.at[b] = std::array::from_fn(|k| next.at[a][k] + dir[k] * step);
            next.paths[i] = graph.edges[i].ends.map(|v| next.at[v]).to_vec();
        }
    }
    result
}

// Give each physical stop interval one target, even when crossings
// split it into several edges or the service turns at a bend.
fn share_intervals(network: &Network, graph: &Graph, geometry: &Routed, options: &Options, compact: bool) -> Option<Routed> {
    let mesh = Mesh::new(graph, geometry)?;
    let stops = super::stops(network, graph, options, &[]);
    let bodies = super::bodies(&mesh, graph, &stops);
    let mut basis = mesh.basis(graph)?;
    super::packing::preserve_rings(&mesh, &paper::ring_edges(graph, network.lines.len()), &mut basis)?;
    let mut problem = Problem { coords: basis.expand(), goals: vec![], bounds: vec![], walks: vec![] };
    problem.walks(graph, geometry, &stops, &[])?;
    let initial: Vec<_> = mesh.points.iter().flatten().copied().collect();
    let mut seen = vec![false; graph.edges.len()];
    let mut intervals = Vec::<super::Row>::new();
    let mut incident = vec![Vec::<(usize, usize)>::new(); graph.nodes.len()];
    for (first, edge) in graph.edges.iter().enumerate() {
        let Some(mut v) = edge.ends.into_iter().find(|&v| graph.nodes[v].station.is_some()) else { continue };
        if seen[first] {
            continue;
        }
        let start = v;
        let mut i = first;
        let mut parts = Vec::new();
        loop {
            if std::mem::replace(&mut seen[i], true) {
                return None;
            }
            for &[a, b] in mesh.paths[i].array_windows() {
                let dir = bearing(mesh.points[a], mesh.points[b])?;
                let part = distance([a, b], dir);
                let old = super::value(&part, &initial);
                // Keep the same allowance for rounding the SVG as the bend repair.
                problem.require(&part, old.min(0.501));
                parts.push((part, 1.));
            }
            let [a, b] = graph.edges[i].ends;
            v = if v == a { b } else { a };
            if graph.nodes[v].station.is_some() {
                break;
            }
            i = graph.straight_on(v, i, *edge.lines.first()?)?;
        }
        // A span fixed by a parallel service may contain a different
        // number of stops. Let adjacent intervals on this service share
        // the discrepancy, without coupling unrelated arms at a junction.
        let hop = combine(parts);
        for (station, track) in [(start, first), (v, i)] {
            for &(other, j) in &incident[station] {
                if j < intervals.len() && graph.edges[track].lines.iter().any(|l| graph.edges[other].lines.contains(l)) {
                    let difference = combine([(hop.clone(), 1.), (intervals[j].clone(), -1.)]);
                    problem.prefer(&difference, 0., if compact { 12. } else { 2. });
                }
            }
            incident[station].push((track, intervals.len()));
        }
        intervals.push(hop);
    }
    let mut lengths: Vec<_> = intervals.iter().map(|row| super::value(row, &initial)).collect();
    lengths.sort_unstable_by(f64::total_cmp);
    let pitch = quality::median(&lengths)?.min(1.37 * (options.text_size / 0.3)).max(0.8);
    let pitch = if compact { pitch.min(1.) } else { pitch };
    for hop in intervals {
        // Apply the same short-hop penalty as the initial spacing solve,
        // once per interval rather than once per piece.
        problem.bounds.push((problem.reduce(&hop), 0., pitch));
        problem.prefer(&hop, pitch, if compact { 6. } else { 1. });
    }
    super::solve_clear(&mesh, graph, &bodies, &initial, problem)
}

#[derive(Clone, Copy, PartialEq)]
enum Goal {
    Page,
    FoldTail,
    RepairTurns,
    ShortenGaps,
    Trim,
    ShareIntervals,
    CompactIntervals,
    MatchEnds,
}

struct Pass<'a> {
    network: &'a Network,
    graph: &'a Graph,
    options: &'a Options,
    centre: Option<Centre<'a>>,
    bend_limit: usize,
    short_folds: Vec<(usize, usize)>,
}

impl Pass<'_> {
    fn typeset(&self, route: &Routed, before: &Map, order: &[Vec<usize>]) -> Option<Map> {
        let (labels, _) = label::place_compact(self.network, self.graph, route, order, self.options, &[]);
        if labels.len() != before.labels.len() {
            return None;
        }
        let mut map = Map::assemble(self.network, self.graph, route, order, labels);
        map.protected_walks.clone_from(&before.protected_walks);
        map.legend.clone_from(&before.legend);
        Some(map)
    }

    fn new_short_fold(&self, map: &Map) -> bool {
        route::short_crossing_folds(self.graph, map).iter().any(|fold| !self.short_folds.contains(fold))
    }

    fn reopen(&self, map: &Map, geometry: &Routed) -> Option<Map> {
        let order: Vec<_> = map.tracks.iter().map(|track| track.lines.clone()).collect();
        self.typeset(geometry, map, &order).filter(|m| !self.new_short_fold(m))
    }

    fn repair_projection(&self, candidate: &mut Candidate) {
        let map = &candidate.map;
        let required = route::short_crossing_folds(self.graph, map)
            .into_iter()
            .filter(|fold| !self.short_folds.contains(fold))
            .map(|(edge, side)| {
                let path = &map.tracks[edge].points;
                crate::shape::distance(path[1], path[side * 2])
            })
            .reduce(f64::min);
        let Some(shortest) = required else { return };
        let local = route::open_folds(self.graph, map, true);
        let dilation = || {
            let factor = 1.001 / shortest;
            (factor <= 1.35).then_some(())?;
            dilate(&route::from_map(self.graph, map)?, factor)
        };
        for geometry in local.into_iter().chain(std::iter::once_with(dilation).flatten()) {
            let Some(repaired) = self.reopen(map, &geometry) else { continue };
            let report = quality::measure_geometry(self.network, self.graph, &repaired, self.options.text_size);
            if report.hard_violations == 0 && report.labelled == candidate.report.labelled {
                candidate.map = repaired;
                candidate.report = report;
                return;
            }
        }
    }

    fn accept(&mut self, best: &mut Candidate, old: &mut svg::PageDetails, mut map: Map, goal: Goal) -> bool {
        if self.new_short_fold(&map) {
            if matches!(goal, Goal::ShortenGaps | Goal::RepairTurns) {
                return false;
            }
            let Some(route) = route::open_folds(self.graph, &map, true) else { return false };
            let Some(repaired) = self.reopen(&map, &route) else { return false };
            map = repaired;
        }
        let target = self.options.target_aspect_ratio;
        let size = self.options.text_size;
        let Some(page) = svg::compact_page_details(&map, size, target) else { return false };
        let fill = page.label_fill(target);
        let minimum_fill = match goal {
            // Translating linked stations can enlarge the page even when
            // the stop intervals improve. Check walks and score below.
            Goal::ShareIntervals if !self.graph.links.is_empty() => 0.,
            Goal::Trim | Goal::ShareIntervals => best.report.label_fill,
            Goal::MatchEnds => 0.,
            Goal::CompactIntervals => best.report.label_fill * 0.98,
            Goal::ShortenGaps | Goal::RepairTurns => 0.,
            Goal::Page | Goal::FoldTail => best.report.label_fill * 1.012,
        };
        if fill < minimum_fill
            || !map.protected_walks.iter().all(|pair| page.walks.contains(pair) || !old.walks.contains(pair))
            || minimum_stop_gap(&map) + EPS < (2. * MARKER_RADIUS).min(minimum_stop_gap(&best.map))
            || !walks_fit(&best.map, &map)
        {
            return false;
        }
        if let Some(target) = target {
            let fit = AspectFit::new(target, svg::fitted_aspect(page.size, target));
            let prior = best.map.aspect.unwrap();
            if fit.relative_error.abs() > prior.relative_error.abs().max(0.03) + EPS {
                return false;
            }
            map.aspect = Some(fit);
            map.paper_omissions = page.omissions(&map);
        }
        let mut report = quality::measure_geometry(self.network, self.graph, &map, size);
        let before = &best.report;
        // Removing both turns can redistribute spacing between services.
        // Only allow that trade when the network-wide ratio improves.
        let straightened = goal == Goal::RepairTurns && report.bends + 2 <= before.bends && report.spacing < before.spacing;
        if report.hard_violations != 0
            || report.labelled < before.labelled
            || report.bends > self.bend_limit
            || report.bends > before.bends + usize::from(goal == Goal::FoldTail)
            || report.ring_error > before.ring_error + 1e-7
            || report.spacing > before.spacing * 1.08 + EPS
            || (goal != Goal::Trim
                && report.spacing_median > before.spacing_median * 1.10 + EPS
                && !(straightened && report.spacing_median <= before.spacing))
        {
            return false;
        }
        if matches!(goal, Goal::Trim | Goal::ShareIntervals)
            && (report.score + EPS < before.score
                || report.spacing > before.spacing + EPS
                || report.short_bends > before.short_bends)
        {
            return false;
        }
        if matches!(goal, Goal::ShortenGaps | Goal::RepairTurns)
            && (report.score + EPS < before.score
                || report.short_bends > before.short_bends
                || report.kinks > before.kinks
                || (goal == Goal::ShortenGaps && report.spacing_worst > before.spacing_worst + EPS)
                || (goal == Goal::RepairTurns && report.bends_at_interchanges > before.bends_at_interchanges))
        {
            return false;
        }
        if goal == Goal::MatchEnds
            && ((report.spacing_worst + EPS >= before.spacing_worst && report.score <= before.score + EPS)
                || report.score + EPS < before.score
                || report.side_switches > before.side_switches
                || report.spacing_worst > before.spacing_worst + EPS
                || report.near_parallel > before.near_parallel + EPS)
        {
            return false;
        }
        if goal == Goal::CompactIntervals
            && (report.score + EPS < before.score
                || report.short_bends > before.short_bends
                || report.kinks > before.kinks
                || report.side_switches > before.side_switches
                || report.spacing_worst > before.spacing_worst + EPS
                || report.near_parallel > before.near_parallel + EPS
                || report.spacing > before.spacing + EPS
                || (fill < before.label_fill * 1.01
                    && report.spacing_worst + EPS >= before.spacing_worst
                    && report.spacing + EPS >= before.spacing))
        {
            return false;
        }
        if let Some(before) = before.paper {
            let centre = self.centre.get_or_insert_with(|| Centre::from_graph(self.network, self.graph));
            let metrics = centre.measure(&map, svg::page_size(page.size, target));
            if metrics.long_hop_ratio > before.long_hop_ratio * 1.05 + EPS
                || metrics.centre_area + EPS < before.centre_area * 0.89
            {
                return false;
            }
            report.paper = Some(metrics);
        }
        report.label_fill = fill;
        best.map = map;
        best.report = report;
        *old = page;
        true
    }
}

// Balancing a straight line needs no reduction in page area. Try it
// independently of the cuts, including when the grid drawing won.
fn balance(network: &Network, graph: &Graph, best: &mut Candidate, page: &mut svg::PageDetails, options: &Options) {
    let size = options.text_size;
    let Some(route) = route::from_map(graph, &best.map) else { return };
    let Some(mut mesh) = Mesh::new(graph, &route) else { return };
    let ring = paper::ring_edges(graph, best.map.lines.len());
    let hops = straight_hops(&mesh, graph, &ring);
    let moved = even_stops(&mut mesh, graph, &hops, Adjustment::Balance);
    let projected = share_at_junctions(&mesh, graph, &ring, &hops);
    if !moved && projected.is_none() {
        return;
    }
    let ids = label_stops(&best.map);
    let interpolated = std::mem::take(&mut mesh.points);
    for points in projected.into_iter().chain(moved.then_some(interpolated)) {
        mesh.points = points;
        let mut map = shifted_map(&best.map, &route, &mesh, &ids);
        let mut report = quality::measure_geometry(network, graph, &map, size);
        // An improved spacing can put an old name across the other line.
        // Only redo placement if the geometry itself passed every check.
        let clashes =
            report.label_track_overlaps + report.label_marker_overlaps + report.label_label_overlaps + report.ambiguous_labels;
        if clashes > 0 && clashes == report.hard_violations && report.spacing_worst + EPS < best.report.spacing_worst {
            let order: Vec<_> = map.tracks.iter().map(|t| t.lines.clone()).collect();
            let geometry = mesh.routed(graph.nodes.len(), &mesh.points);
            let (labels, _) = label::place_compact(network, graph, &geometry, &order, options, &[]);
            if labels.len() != map.labels.len() {
                continue;
            }
            map.labels = labels;
            report = quality::measure_geometry(network, graph, &map, size);
        }
        if report.hard_violations != 0
            || report.score + EPS < best.report.score
            || report.short_bends > best.report.short_bends
            || report.spacing_worst > best.report.spacing_worst + EPS
            || report.labelled < best.report.labelled
            || minimum_stop_gap(&map) + EPS < (2. * MARKER_RADIUS).min(minimum_stop_gap(&best.map))
            || !walks_fit(&best.map, &map)
        {
            continue;
        }
        let folds = route::short_crossing_folds(graph, &best.map);
        if route::short_crossing_folds(graph, &map).iter().any(|fold| !folds.contains(fold)) {
            continue;
        }
        let Some(next) = svg::compact_page_details(&map, size, None) else { continue };
        if !map.protected_walks.iter().all(|pair| next.walks.contains(pair) || !page.walks.contains(pair)) {
            continue;
        }
        report.label_fill = next.label_fill(None);
        *page = next;
        best.map = map;
        best.report = report;
        break;
    }
}

pub(crate) fn tighten(
    network: &Network,
    graph: &Graph,
    options: &Options,
    requests: &[Request],
    best: &mut Candidate,
    mut page: svg::PageDetails,
    bend_limit: usize,
) -> svg::PageDetails {
    if best.report.labelled != best.report.stations || !requests.is_empty() {
        return page;
    }
    let short_folds = route::short_crossing_folds(graph, &best.map);
    let mut pass = Pass { network, graph, options, centre: None, bend_limit, short_folds };
    let independent = graph.links.is_empty() && graph.nodes.iter().all(|n| n.station.is_none() || n.lines.len() == 1);
    if graph.local_refinements() && options.target_aspect_ratio.is_none() {
        // First use the local moves that leave unrelated lines alone.
        // A walking link can travel with its row when the pitch changes.
        if !graph.links.is_empty() && graph.nodes.iter().all(|v| v.station.is_some()) {
            balance(network, graph, best, &mut page, options);
        }
        let Some(route) = route::from_map(graph, &best.map) else { return page };
        let order: Vec<_> = best.map.tracks.iter().map(|track| track.lines.clone()).collect();
        let trimmed = trim_ends(graph, &route)
            .and_then(|r| pass.typeset(&r, &best.map, &order))
            .is_some_and(|map| pass.accept(best, &mut page, map, Goal::Trim));
        let shortened = !trimmed && independent && shorten_gaps(&mut pass, best, &mut page);
        // A cycle can pin both ends of a gap that lies beyond the
        // network's 90th percentile. Check the service range as well.
        let uneven = best.report.spacing_worst >= 2. - EPS;
        if !trimmed && !shortened && (uneven || best.report.spacing >= 2. - EPS) {
            if let Some(balanced) = share_intervals(network, graph, &route, options, false) {
                let mut offer = |geometry: &Routed| {
                    pass.typeset(geometry, &best.map, &order)
                        .is_some_and(|map| pass.accept(best, &mut page, map, Goal::ShareIntervals))
                };
                if !offer(&balanced) && uneven {
                    // Weak position anchors can put a small residual on
                    // one stop and spoil an otherwise even straight run.
                    if let Some(mut mesh) = Mesh::new(graph, &balanced) {
                        let ring = paper::ring_edges(graph, network.lines.len());
                        let hops = straight_hops(&mesh, graph, &ring);
                        if even_stops(&mut mesh, graph, &hops, Adjustment::Balance) {
                            offer(&mesh.routed(graph.nodes.len(), &mesh.points));
                        }
                    }
                }
            }
        }
    }
    if best.report.stations >= 24 && best.report.label_fill < 0.04 && best.report.label_fill > 0. {
        tighten_page(&mut pass, best, &mut page);
    }
    if graph.local_refinements() && options.target_aspect_ratio.is_none() {
        balance(network, graph, best, &mut page, options);
        if !independent {
            shorten_gaps(&mut pass, best, &mut page);
        }
        if best.report.bends >= 2 {
            if let Some(route) = route::from_map(graph, &best.map) {
                let order: Vec<_> = best.map.tracks.iter().map(|t| t.lines.clone()).collect();
                route::final_turns(graph, &route, |fixed| {
                    pass.typeset(fixed, &best.map, &order).is_some_and(|map| pass.accept(best, &mut page, map, Goal::RepairTurns))
                });
            }
        }
    }
    page
}

// Ratios cannot tell uniformly stretched tracks from compact ones.
// Once the label-based cuts are final, try a common pitch on straight
// networks. Recheck the complete page after each change of scale.
pub(crate) fn compact_intervals(network: &Network, graph: &Graph, options: &Options, best: &mut Candidate) {
    if graph.nodes.len() > 16
        || best.report.bends != 0
        || best.report.labelled != best.report.stations
        || !graph.station_groups.is_empty()
        || (best.report.label_fill >= 0.04 && best.report.spacing < 2. && graph.links.is_empty())
    {
        return;
    }
    let mut page = svg::page_details(&best.map, options.text_size, None);
    let short_folds = route::short_crossing_folds(graph, &best.map);
    let mut pass = Pass { network, graph, options, centre: None, bend_limit: 0, short_folds };
    let Some(route) = route::from_map(pass.graph, &best.map) else { return };
    let order: Vec<_> = best.map.tracks.iter().map(|t| t.lines.clone()).collect();
    let shared = if best.report.spacing_worst > 1.1 { share_intervals(network, graph, &route, options, true) } else { None };
    // A linked station is not free to slide. Move the end marker
    // instead, counting the full interval across any crossing.
    if (!graph.links.is_empty() && best.report.spacing_worst > 1. + EPS) || best.report.spacing_worst >= 2. - EPS {
        let before = best.map.clone();
        let ids = label_stops(&before);
        match_ends(graph, &route, network.lines.len(), &mut |r| {
            let Some(mesh) = Mesh::new(graph, r) else { return false };
            let map = shifted_map(&before, &route, &mesh, &ids);
            pass.accept(best, &mut page, map, Goal::MatchEnds)
        });
        if best.report.spacing_worst < 2. - EPS && !graph.links.is_empty() {
            return;
        }
    }
    let mut offer = |r: &Routed| {
        pass.typeset(r, &best.map, &order).is_some_and(|map| pass.accept(best, &mut page, map, Goal::CompactIntervals))
    };
    for r in shared.iter().chain([&route]) {
        offer(r);
        for fraction in [0.3, 0.36, 0.4, 0.45, 0.55, 0.7, 0.8, 0.94] {
            if dilate(r, fraction).is_some_and(|smaller| offer(&smaller)) {
                break;
            }
        }
    }
}

fn match_ends(graph: &Graph, route: &Routed, lines: usize, offer: &mut impl FnMut(&Routed) -> bool) {
    let Some(mesh) = Mesh::new(graph, route) else { return };
    let mut degree = vec![0; graph.nodes.len()];
    for &v in graph.edges.iter().flat_map(|e| &e.ends).chain(graph.links.iter().flatten()) {
        degree[v] += 1;
    }
    super::intervals::each_line(&mesh, graph, lines, |_, _, hops| {
        for hop in &hops {
            for [end, hub] in [hop.ends, [hop.ends[1], hop.ends[0]]] {
                if degree[end] != 1 {
                    continue;
                }
                let mut other = hops.iter().filter(|h| h.ends.contains(&hub) && !h.ends.contains(&end));
                let (Some(next), None) = (other.next(), other.next()) else { continue };
                let Some(&i) = hop.edges.iter().find(|&&e| graph.edges[e].ends.contains(&end)) else { continue };
                let [a, b] = graph.edges[i].ends;
                let near = if a == end { b } else { a };
                let length = crate::shape::distance(route.at[near], route.at[end]);
                let target = if graph.links.iter().any(|pair| pair.contains(&hub)) {
                    // Keep the crossing fixed. Only the terminal part of
                    // the split hop can absorb the difference.
                    length + next.length - hop.length
                } else if next.length + EPS >= 2. * hop.length && hop.edges.len() == 1 && graph.nodes[hub].lines.len() > 1 {
                    // A short terminal after a long, pinned interval can
                    // meet it halfway in ratio without stretching the trunk.
                    (next.length * hop.length).sqrt()
                } else {
                    continue;
                };
                if target < 0.501 || (target - length).abs() <= EPS || target > 2. * length {
                    continue;
                }
                let mut r = route.clone();
                r.at[end] = std::array::from_fn(|k| route.at[near][k] + (route.at[end][k] - route.at[near][k]) * target / length);
                r.paths[i] = vec![r.at[a], r.at[b]];
                offer(&r);
            }
        }
    });
}

// Balancing and label fitting can squeeze two independent tracks back
// together. Check the actual final bearings and replace only a clean map.
pub(crate) fn separate_tracks(network: &Network, graph: &Graph, options: &Options, best: &mut Candidate) {
    let local = graph.local_refinements();
    if !local && best.report.near_parallel <= EPS {
        return;
    }
    let Some(routed) = route::from_map(graph, &best.map).and_then(|r| route::open_corridor(graph, &r)) else {
        return;
    };
    let mut trial = Candidate::measure(network, graph, &routed, options, &[]);
    let before = &best.report;
    let after = &mut trial.report;
    if after.hard_violations != 0
        || after.labelled < before.labelled
        || after.bends > before.bends
        || after.short_bends > before.short_bends
        || after.kinks > before.kinks
        || after.ring_error > before.ring_error + EPS
        || after.near_parallel > before.near_parallel + EPS
        // An oblique approach need not register as parallel. Give it
        // the same score tolerance as fitting names, while protecting
        // intervals that are still within a factor of two.
        || (!local && after.score + EPS < before.score)
        || (after.near_parallel + EPS >= before.near_parallel
            && (after.score + 0.18 < before.score || (before.spacing_worst < 2. && after.spacing_worst >= 2.)))
        || !walks_fit(&best.map, &trial.map)
        || !route::short_crossing_folds(graph, &trial.map).is_empty()
    {
        return;
    }
    trial.map.protected_walks.clone_from(&best.map.protected_walks);
    let Some(page) = svg::compact_page_details(&trial.map, options.text_size, None) else { return };
    after.label_fill = page.label_fill(None);
    *best = trial;
}

fn shorten_gaps(pass: &mut Pass<'_>, best: &mut Candidate, page: &mut svg::PageDetails) -> bool {
    let (network, graph, options) = (pass.network, pass.graph, pass.options);
    // Local gaps can be present even on a small or densely printed map.
    // A requested aspect needs coordinated cuts on both page axes.
    if best.report.spacing_worst + EPS < 2. {
        return false;
    }
    let Some(route) = route::from_map(graph, &best.map) else { return false };
    let Some(mut mesh) = Mesh::new(graph, &route) else { return false };
    let gaps = gap_fractions(&mesh, graph, network.lines.len());
    if !gaps.iter().any(|&g| g > EPS) {
        return false;
    }
    let ring = paper::ring_edges(graph, network.lines.len());
    if !close_gaps(&mut mesh, graph, &ring, &mut [], &gaps) {
        return false;
    }
    // A name on the inside of a cut can face the other side instead.
    // If it cannot be placed again, try with the existing boxes as obstacles.
    let order: Vec<_> = best.map.tracks.iter().map(|track| track.lines.clone()).collect();
    let shifted = mesh.routed(graph.nodes.len(), &mesh.points);
    if let Some(map) = pass.typeset(&shifted, &best.map, &order) {
        if pass.accept(best, page, map, Goal::ShortenGaps) {
            return true;
        }
    }
    cut(graph, &route, &best.map, options.text_size, Some(&gaps))
        .is_some_and(|map| pass.accept(best, page, map, Goal::ShortenGaps))
}

fn try_projection(graph: &Graph, original_fill: f64, fill: f64) -> bool {
    // A new projection has to beat the tightened sheet by another 25%.
    // When walks tie many stops together, use the same gain from local
    // compression as a stopping heuristic for the optional natural retry.
    fill < 0.02 && (fill <= original_fill * 1.25 || !paper::many_walks(graph))
}

#[test]
fn successful_compression_with_many_walks_needs_no_new_projection() {
    let mut graph = Graph::default();
    graph.nodes.resize(100, Default::default());
    assert!(try_projection(&graph, 0.01, 0.015));
    graph.links = vec![[0, 1], [2, 3], [4, 5], [6, 7], [8, 9]];
    assert!(try_projection(&graph, 0.01, 0.011));
    assert!(!try_projection(&graph, 0.01, 0.015));
    assert!(!try_projection(&graph, 0.01, 0.02));
}

fn tighten_page(pass: &mut Pass<'_>, best: &mut Candidate, page: &mut svg::PageDetails) {
    let (network, graph, options) = (pass.network, pass.graph, pass.options);
    let [width, height] = page.size;
    let aspect = width / height;
    let alternate = (options.target_aspect_ratio.is_none()
        && best.report.label_fill < 0.012
        && best.report.stations >= 70
        && quality::measure_empty(&best.map, options.text_size) > 0.62
        && (0.50..=2.0).contains(&aspect))
    .then(|| best.clone());
    let Some(mut geometry) = route::from_map(graph, &best.map) else { return };
    let shortest = minimum_stop_gap(&best.map);
    let limit = (2. * MARKER_RADIUS / shortest).max(0.35);
    let first = (best.report.label_fill / 0.043).sqrt().max(limit);
    let order: Vec<_> = best.map.tracks.iter().map(|track| track.lines.clone()).collect();
    let second = first + (1. - first) * if first < 0.6 { 0.32 } else { 0.5 };
    let last = if best.report.label_fill < 0.019 && shortest > 0.78 { second + (1. - second) * 0.32 } else { 1. };
    // Bringing the grid inward gives the label placer a chance to set
    // long names diagonally along an entire horizontal run.
    for factor in [first, second, last] {
        if factor > 0.955 {
            break;
        }
        let Some(smaller) = dilate(&geometry, factor) else { break };
        let Some(map) = pass.typeset(&smaller, &best.map, &order) else { continue };
        if pass.accept(best, page, map, Goal::Page) {
            geometry = route::from_map(graph, &best.map).unwrap_or(smaller);
            break;
        }
    }
    if best.report.label_fill < 0.038 {
        if let Some(mut map) = cut(graph, &geometry, &best.map, options.text_size, None) {
            // A move that unbalances the sheet or hides a name can still
            // donate some space. Stay on the same motion back toward the
            // last verified drawing instead of stretching the other axis.
            if !pass.accept(best, page, map.clone(), Goal::Page) {
                let mix = |p: &mut Point, q: Point| *p = std::array::from_fn(|k| 0.45 * p[k] + 0.55 * q[k]);
                for (a, b) in map.stations.iter_mut().zip(&best.map.stations) {
                    mix(&mut a.at, b.at);
                }
                for (a, b) in map.labels.iter_mut().zip(&best.map.labels) {
                    mix(&mut a.at, b.at);
                }
                for (a, b) in map.tracks.iter_mut().zip(&best.map.tracks) {
                    for (p, q) in a.points.iter_mut().zip(&b.points) {
                        mix(p, *q);
                    }
                }
                pass.accept(best, page, map, Goal::Page);
            }
        }
    }
    // Try an alternate projection for a sparse natural view. This can
    // relocate whole branches when the existing bearings leave no cut.
    if let Some(base) = alternate.filter(|base| try_projection(graph, base.report.label_fill, best.report.label_fill)) {
        let aim = if (0.85..1.11).contains(&aspect) { 1.4 } else { 1. };
        let projection = Options { target_aspect_ratio: Some(aim), ..options.clone() };
        let important = base.map.protected_walks.clone();
        let (mut candidate, _) = paper::fit(network, graph, &projection, &[], base, aim);
        candidate.map.aspect = None;
        candidate.map.paper_omissions = None;
        candidate.map.protected_walks = important;
        candidate.report.paper = None;
        pass.repair_projection(&mut candidate);
        if let Some(candidate_page) = svg::compact_page_details(&candidate.map, options.text_size, None) {
            candidate.report.label_fill = candidate_page.label_fill(None);
            if candidate.report.label_fill > best.report.label_fill * 1.25
                && !pass.new_short_fold(&candidate.map)
                && quality::measure_empty(&candidate.map, options.text_size)
                    < quality::measure_empty(&best.map, options.text_size) * 0.9
                && candidate.report.bends <= best.report.bends
                && (candidate.report.ring_error - best.report.ring_error).abs() < 1e-7
                && minimum_stop_gap(&candidate.map) + EPS >= (2. * MARKER_RADIUS).min(minimum_stop_gap(&best.map))
                && page.walks.iter().all(|pair| candidate_page.walks.contains(pair))
                && walks_fit(&best.map, &candidate.map)
            {
                *best = candidate;
                *page = candidate_page;
            }
        }
    }
    if best.report.label_fill < 0.028 && best.report.stations >= 60 && quality::measure_empty(&best.map, options.text_size) > 0.50
    {
        if let Some(geometry) = route::from_map(graph, &best.map) {
            let paper = best.map.aspect.map(|fit| (fit.target, fit.actual));
            let order: Vec<_> = best.map.tracks.iter().map(|track| track.lines.clone()).collect();
            for shifted in Tails::new(graph).fold(graph, &geometry, paper) {
                let Some(map) = pass.typeset(&shifted, &best.map, &order) else { continue };
                if pass.accept(best, page, map, Goal::FoldTail) {
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::{Edge, Node};

    #[test]
    fn a_long_side_of_a_triangle_can_share_space_with_the_other_two() {
        // Extra approach stops put the long interval beyond the 90th percentile.
        let (before, after) = triangle_spacing(8);
        assert!(before.spacing < 2. && before.spacing_worst > 3.);
        assert!(after.spacing_worst < 2. && after.score >= before.score);
    }

    #[test]
    fn keep_the_diagonal_even_when_shortening_a_triangle() {
        // With one stop beyond the junction, the ratio between the two
        // legs and the three diagonal intervals already limits the score.
        let (before, after) = triangle_spacing(1);
        assert_eq!(before.spacing_worst, 2.);
        assert!(after.spacing_worst < 2. && after.score + EPS >= before.score, "{after:?}");
    }

    fn triangle_spacing(extra: usize) -> (quality::Report, quality::Report) {
        use crate::model::{Line, Station};

        let mut at = vec![[0., 0.], [6., 0.], [6., 6.], [4., 4.], [2., 2.]];
        if extra > 1 {
            at.push([6., 3.]);
        }
        let first = at.len();
        let pitch = if extra > 1 { 1.75 } else { 3. };
        at.extend((1..=extra).map(|i| [-(i as f64) * pitch, 0.]));
        let stations = at
            .iter()
            .enumerate()
            .map(|(i, &[x, y])| Station {
                id: format!("{i:02}"),
                name: i.to_string(),
                lon: x * 0.01,
                lat: -y * 0.01,
                ..Default::default()
            })
            .collect();
        let line = |id: &str, stops: &[usize]| Line {
            id: id.into(),
            paths: vec![stops.iter().map(|i| format!("{i:02}")).collect()],
            ..Default::default()
        };
        let approach: Vec<_> = (first..at.len()).rev().chain([0, 1]).collect();
        let side: &[usize] = if extra > 1 { &[1, 5, 2] } else { &[1, 2] };
        let lines = vec![line("a", &approach), line("b", side), line("c", &[2, 3, 4, 0])];
        let net = Network { stations, lines, ..Default::default() };
        let graph = crate::graph::build(&net).unwrap();
        let at: Vec<_> = graph.nodes.iter().map(|n| at[n.station.unwrap()]).collect();
        let paths = graph.edges.iter().map(|e| e.ends.map(|v| at[v]).to_vec()).collect();
        let options = Options::default();
        let mut best = Candidate::measure(&net, &graph, &Routed { at, paths }, &options, &[]);
        let page = svg::page_details(&best.map, options.text_size, None);
        best.report.label_fill = page.label_fill(None);
        assert_eq!(best.report.hard_violations, 0);
        let before = best.report.clone();
        tighten(&net, &graph, &options, &[], &mut best, page, 3);
        assert_eq!(best.report.hard_violations, 0);
        (before, best.report)
    }

    #[test]
    fn straighten_return_between_stops_on_a_shared_trunk() {
        use crate::model::{Line, Station};

        let at = vec![[0., 0.], [2., 0.], [4., 0.], [5., 1.], [7., 1.], [9., 1.]];
        let stations = at
            .iter()
            .enumerate()
            .map(|(i, &[x, y])| Station {
                id: i.to_string(),
                name: i.to_string(),
                lon: x * 0.01,
                lat: -y * 0.01,
                ..Default::default()
            })
            .collect();
        let stops: Vec<_> = (0..at.len()).map(|i| i.to_string()).collect();
        let lines = vec![
            Line { id: "a".into(), paths: vec![stops.clone()], ..Default::default() },
            Line { id: "b".into(), paths: vec![stops.into_iter().rev().collect()], ..Default::default() },
        ];
        let net = Network { stations, lines, ..Default::default() };
        let graph = crate::graph::build(&net).unwrap();
        let paths = graph.edges.iter().map(|e| e.ends.map(|v| at[v]).to_vec()).collect();
        let options = Options::default();
        let mut best = Candidate::measure(&net, &graph, &Routed { at, paths }, &options, &[]);
        let page = svg::page_details(&best.map, options.text_size, None);
        best.report.label_fill = page.label_fill(None);
        assert_eq!(best.report.kinks, 1);
        let score = best.report.score;
        tighten(&net, &graph, &options, &[], &mut best, page, 2);
        assert_eq!(best.report.kinks, 0);
        assert_eq!(best.report.bends, 0);
        assert_eq!(best.report.hard_violations, 0);
        assert_eq!(best.report.labelled, 6);
        assert!(best.report.score >= score);
        let stops = &best.map.stations;
        assert!(stops.windows(2).all(|w| (w[0].at[1] - w[1].at[1]).abs() < EPS && w[0].at[0] < w[1].at[0]));
    }

    #[test]
    fn crossing_gap_shortens_as_one_hop_without_stretching_the_other_line() {
        use crate::model::{Line, Station};

        let mut at = vec![[0., 0.], [3., 0.], [9., 0.], [6., -4.], [6., 4.]];
        let stations = at
            .iter()
            .enumerate()
            .map(|(i, &[x, y])| Station {
                id: i.to_string(),
                name: i.to_string(),
                lon: x * 0.01,
                lat: -y * 0.01,
                ..Default::default()
            })
            .collect();
        let line = |id: &str, stops: &[usize]| Line {
            id: id.into(),
            paths: vec![stops.iter().map(usize::to_string).collect()],
            ..Default::default()
        };
        let lines = vec![line("a", &[0, 1, 2]), line("b", &[3, 4])];
        let net = Network { stations, lines, ..Default::default() };
        let graph = crate::graph::build(&net).unwrap();
        at.push([6., 0.]);
        assert_eq!(graph.nodes.len(), at.len());
        let paths = graph.edges.iter().map(|e| e.ends.map(|v| at[v]).to_vec()).collect();
        let options = Options::default();
        let mut best = Candidate::measure(&net, &graph, &Routed { at, paths }, &options, &[]);
        let page = svg::page_details(&best.map, options.text_size, None);
        best.report.label_fill = page.label_fill(None);
        assert_eq!(best.report.hard_violations, 0);
        assert_eq!(best.report.labelled, 5);
        tighten(&net, &graph, &options, &[], &mut best, page, 0);

        let p = route::from_map(&graph, &best.map).unwrap().at;
        assert!((p[1][0] - p[0][0] - 3.).abs() < EPS);
        assert!(p[2][0] - p[1][0] <= 4.5 + EPS);
        assert!(p[1][0] < p[5][0] && p[5][0] < p[2][0]);
        assert_eq!(delta(p[4], p[3]), [0., 8.]);
        assert_eq!(delta(p[5], p[3]), [0., 4.]);
        assert_eq!(best.report.hard_violations, 0);
        assert_eq!(best.report.labelled, 5);
    }

    #[test]
    fn a_parallel_row_and_a_walk_can_pin_both_ends_of_a_gap() {
        // The upper row would have to shorten for the lower gap to close.
        let points = vec![[0., 0.], [2., 0.], [6., 0.], [8., 0.], [2., 2.], [4., 2.], [6., 2.]];
        let ends = [[0, 1], [1, 2], [2, 3], [4, 5], [5, 6]];
        let graph = Graph {
            nodes: points
                .iter()
                .enumerate()
                .map(|(i, &at)| Node { at, station: Some(i), lines: vec![usize::from(i >= 4)] })
                .collect(),
            edges: ends.into_iter().enumerate().map(|(i, ends)| Edge { ends, lines: vec![usize::from(i >= 3)] }).collect(),
            links: vec![[1, 4], [2, 6]],
            ..Default::default()
        };
        let mut mesh = Mesh { points: points.clone(), paths: ends.map(|p| p.to_vec()).to_vec() };
        let gaps = gap_fractions(&mesh, &graph, 2);
        assert_eq!(gaps, [0., 0.5, 0., 0., 0.]);
        assert!(!close_gaps(&mut mesh, &graph, &[false; 5], &mut [], &gaps));
        assert_eq!(mesh.points, points);

        // Compare against the longer neighbour, even at a near miss.
        mesh.points[3][0] += 0.1;
        assert_eq!(gap_fractions(&mesh, &graph, 2), [0.; 5]);
    }

    #[test]
    fn a_short_interval_does_not_pin_the_rest_of_the_row() {
        let points = vec![[0., 0.], [1., 0.], [5., 0.], [7., 0.], [3., 4.], [3., 6.]];
        let ends = [[0, 1], [1, 2], [2, 3], [4, 5]];
        let graph = Graph {
            nodes: (0..points.len()).map(|i| Node { station: Some(i), lines: vec![0], at: points[i] }).collect(),
            edges: ends.map(|ends| Edge { ends, lines: vec![0] }).to_vec(),
            ..Default::default()
        };
        let mut mesh = Mesh { points, paths: ends.map(|p| p.to_vec()).to_vec() };
        let moves = offsets(&mesh, &graph, &[false; 4], &[], 0, None);
        assert!(slide(&mut mesh, &mut [], 0, &moves, 1.));
        let length = |a: usize, b: usize| mesh.points[b][0] - mesh.points[a][0];
        assert!((length(0, 1) - 1.).abs() < EPS);
        assert!((1.8..4.).contains(&length(1, 2)));
        assert_eq!(mesh.points[4][0], mesh.points[5][0]);
        assert_eq!(mesh.points[5][1] - mesh.points[4][1], 2.);
    }

    #[test]
    fn balance_shares_space_across_a_walk_without_stretching_it() {
        use crate::model::{Line, Station};
        let points = [[0., 0.], [2., 0.], [6., 0.], [2., 1.5], [2., 4.]];
        let network = Network {
            stations: points
                .iter()
                .enumerate()
                .map(|(i, &[x, y])| Station {
                    id: i.to_string(),
                    name: i.to_string(),
                    lon: x / 100.,
                    lat: -y / 100.,
                    ..Default::default()
                })
                .collect(),
            lines: vec![
                Line { id: "a".into(), paths: vec![vec!["0".into(), "1".into(), "2".into()]], ..Default::default() },
                Line { id: "b".into(), paths: vec![vec!["3".into(), "4".into()]], ..Default::default() },
            ],
            links: vec![["1".into(), "3".into()]],
            ..Default::default()
        };
        let graph = crate::graph::build(&network).unwrap();
        let route =
            Routed { at: points.to_vec(), paths: graph.edges.iter().map(|edge| edge.ends.map(|i| points[i]).to_vec()).collect() };
        let options = Options::default();
        let mut best = Candidate::measure(&network, &graph, &route, &options, &[]);
        let page = svg::page_details(&best.map, options.text_size, None);
        tighten(&network, &graph, &options, &[], &mut best, page, 0);
        let at = |i: usize| best.map.stations[i].at;
        assert!(at(1)[0] - at(0)[0] > 2. && at(2)[0] - at(1)[0] < 4.);
        assert_eq!(delta(at(3), at(1)), [0., 1.5]);
        assert_eq!(best.report.hard_violations, 0);
        assert_eq!(best.report.labelled, points.len());
    }

    #[test]
    fn a_crossing_does_not_take_a_stop_on_a_three_station_run() {
        let points = vec![[0., 0.], [1., 0.], [3., 0.], [2., -1.], [2., 1.], [2., 0.]];
        let ends = [[0, 1], [1, 5], [2, 5], [3, 5], [4, 5]];
        let graph = Graph {
            nodes: points
                .iter()
                .enumerate()
                .map(|(i, &at)| Node {
                    station: (i != 5).then_some(i),
                    lines: match i {
                        0 | 2 => vec![0, 2],
                        1 => vec![0],
                        5 => vec![],
                        _ => vec![1],
                    },
                    at,
                })
                .collect(),
            edges: ends.iter().enumerate().map(|(i, &ends)| Edge { ends, lines: vec![usize::from(i >= 3)] }).collect(),
            ..Default::default()
        };
        let mut mesh = Mesh { points: points.clone(), paths: ends.map(|p| p.to_vec()).to_vec() };
        let hops = straight_hops(&mesh, &graph, &[false; 5]);
        even_stops(&mut mesh, &graph, &hops, Adjustment::Balance);
        let mut expected = points;
        expected[1] = [1.5, 0.];
        assert_eq!(mesh.points, expected);
    }

    #[test]
    fn ordinary_stops_take_equal_steps_between_fixed_ends() {
        let points = vec![[0., 0.], [1.1, 1.1], [2.2, 2.2], [3., 3.]];
        let ends = [[0, 1], [1, 2], [2, 3]];
        let graph = Graph {
            nodes: (0..points.len()).map(|i| Node { station: Some(i), lines: vec![0], at: points[i] }).collect(),
            edges: ends.map(|ends| Edge { ends, lines: vec![0] }).to_vec(),
            ..Default::default()
        };
        let mut mesh = Mesh { points, paths: ends.map(|p| p.to_vec()).to_vec() };
        let hops = straight_hops(&mesh, &graph, &[false; 3]);
        even_stops(&mut mesh, &graph, &hops, Adjustment::Balance);
        assert_eq!(mesh.points, [[0., 0.], [1., 1.], [2., 2.], [3., 3.]]);
    }
}
