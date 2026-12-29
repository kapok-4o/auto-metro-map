//! Remove room left by the routing grid and the paper layout.

use super::{delta, dilate, dot, paper, paper::tails::Tails, Mesh, AXES};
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

fn offsets(mesh: &Mesh, graph: &Graph, ring: &[bool], names: &[(usize, label::Rect)], axis: usize) -> Vec<f64> {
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
    let pitch = quality::median(&pitches).unwrap_or(0.);
    for (&in_ring, (edge, path)) in ring.iter().zip(graph.edges.iter().zip(&mesh.paths)) {
        let radius = 0.08 * edge.lines.len().max(1) as f64 + 0.01;
        for &[mut a, mut b] in path.array_windows() {
            if coord(mesh.points[a]) > coord(mesh.points[b]) {
                std::mem::swap(&mut a, &mut b);
            }
            let [p, q] = [mesh.points[a], mesh.points[b]];
            let old = coord(q) - coord(p);
            let axial = dot(delta(q, p), AXES[cross]).abs() < EPS;
            let stop = |v: usize| graph.nodes.get(v).is_some_and(|n| n.station.is_some());
            let minimum = if stop(a) && stop(b) {
                (MARKER_RADIUS * 2. + (radius - 0.09).max(0.)).max(pitch * 0.9)
            } else {
                0.25_f64.max((pitch * 0.4).min(old))
            };
            let spare = if in_ring || !axial { 0. } else { (old - minimum.max(old * 0.52)).max(0.) };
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

    let [low, high] =
        mesh.points.iter().map(|&p| coord(p)).fold([f64::INFINITY, f64::NEG_INFINITY], |[l, h], p| [l.min(p), h.max(p)]);
    let first = paper::envelope(&limits, mesh.points.iter().map(|&p| 0.55 * (high - coord(p))).collect());
    let mut reverse = vec![vec![]; mesh.points.len()];
    for (a, row) in limits.iter().enumerate() {
        for &(b, spare) in row {
            reverse[b].push((a, spare));
        }
    }
    let last = paper::envelope(&reverse, mesh.points.iter().map(|&p| 0.55 * (coord(p) - low)).collect());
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
    let movement = [0, 1].map(|axis| offsets(mesh, graph, ring, names, axis));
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
        let moves = if axis == first || !changed { movement[axis].clone() } else { offsets(mesh, graph, ring, names, axis) };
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

// Interpolate ordinary stops between fixed junctions on a straight run.
// Leave short local adjustments to the collision checks instead of
// moving a stop through a large fraction of its interval.
fn even_stops(mesh: &mut Mesh, graph: &Graph, ring: &[bool]) {
    let mut degree = vec![0; graph.nodes.len()];
    let mut neighbours = vec![vec![]; graph.nodes.len()];
    for (edge, (path, &closed)) in graph.edges.iter().zip(mesh.paths.iter().zip(ring)) {
        let [a, b] = edge.ends;
        degree[a] += 1;
        degree[b] += 1;
        if !closed && path.len() == 2 {
            neighbours[a].push(b);
            neighbours[b].push(a);
        }
    }
    let mut stays = vec![true; graph.nodes.len()];
    for (i, others) in neighbours.iter().enumerate() {
        if let &[a, b] = others.as_slice() {
            let u = delta(mesh.points[a], mesh.points[i]);
            let v = delta(mesh.points[b], mesh.points[i]);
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
    let mut placed = mesh.points.clone();
    for (start, others) in neighbours.iter().enumerate().filter(|(i, _)| stays[*i]) {
        for &next in others {
            let mut run = vec![start, next];
            let (mut prev, mut end) = (start, next);
            while !stays[end] {
                let two = &neighbours[end];
                (prev, end) = (end, if two[0] == prev { two[1] } else { two[0] });
                run.push(end);
            }
            if end <= start || run.len() < 4 {
                continue;
            }
            let [dx, dy] = delta(mesh.points[end], mesh.points[start]);
            let pitch = math::hypot(dx, dy) / (run.len() - 1) as f64;
            let positions = run.iter().enumerate().skip(1).take(run.len() - 2).map(|(i, &v)| {
                let t = i as f64 / (run.len() - 1) as f64;
                (v, [mesh.points[start][0] + t * dx, mesh.points[start][1] + t * dy])
            });
            if positions.clone().all(|(v, q)| {
                let [x, y] = delta(q, mesh.points[v]);
                math::hypot(x, y) <= 0.2 * pitch + EPS
            }) {
                for (v, q) in positions {
                    placed[v] = q;
                }
            }
        }
    }
    mesh.points = placed;
}

fn cut(graph: &Graph, route: &Routed, map: &Map, size: f64) -> Option<Map> {
    let mut mesh = Mesh::new(graph, route)?;
    let station_of: BTreeMap<_, _> = map.stations.iter().enumerate().map(|(i, station)| (station.id.as_str(), i)).collect();
    let label_ids: Vec<_> = map.labels.iter().map(|name| station_of[name.station.as_str()]).collect();
    let mut names: Vec<_> = label_ids.iter().zip(&map.labels).map(|(&i, name)| (i, label::name_box(name, size))).collect();
    let ring = paper::ring_edges(graph, map.lines.len());
    let changed = if let Some(fit) = map.aspect {
        two_sides(&mut mesh, graph, &ring, &mut names, fit.target / fit.actual)
    } else {
        let mut changed = false;
        for axis in 0..AXES.len() {
            let moves = offsets(&mesh, graph, &ring, &names, axis);
            changed |= slide(&mut mesh, &mut names, axis, &moves, 1.);
        }
        changed
    };
    if !changed {
        return None;
    }
    even_stops(&mut mesh, graph, &ring);
    let mut next = map.clone();
    for (i, placed) in next.stations.iter_mut().enumerate() {
        placed.at = mesh.points[i];
    }
    for (track, path) in next.tracks.iter_mut().zip(mesh.paths) {
        track.points = path.iter().map(|&i| mesh.points[i]).collect();
    }
    for (label, i) in next.labels.iter_mut().zip(label_ids) {
        let [dx, dy] = delta(mesh.points[i], route.at[i]);
        label.at[0] += dx;
        label.at[1] += dy;
    }
    Some(next)
}

fn minimum_stop_gap(map: &Map) -> f64 {
    let mut points: Vec<_> = map.stations.iter().map(|s| s.at).collect();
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

fn walks_fit(before: &Map, after: &Map) -> bool {
    let outside = |map: &Map| {
        map.links
            .iter()
            .filter(|&&[a, b]| {
                let [x, y] = delta(map.stations[a].at, map.stations[b].at);
                !(1. - 1e-7..=2. + 1e-7).contains(&math::hypot(x, y))
            })
            .count()
    };
    outside(after) <= outside(before)
        && before.links.iter().all(|&pair| quality::walk_clear(after, pair) || !quality::walk_clear(before, pair))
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

    fn accept(&mut self, best: &mut Candidate, old: &mut svg::PageDetails, mut map: Map, allow_fold: bool) -> bool {
        if self.new_short_fold(&map) {
            let Some(route) = route::open_folds(self.graph, &map, true) else { return false };
            let Some(repaired) = self.reopen(&map, &route) else { return false };
            map = repaired;
        }
        let target = self.options.target_aspect_ratio;
        let size = self.options.text_size;
        let Some(page) = svg::compact_page_details(&map, size, target) else { return false };
        let fill = page.label_fill(target);
        if fill < best.report.label_fill * 1.012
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
        if report.hard_violations != 0
            || report.labelled < before.labelled
            || report.bends > self.bend_limit
            || report.bends > before.bends + usize::from(allow_fold)
            || report.ring_error > before.ring_error + 1e-7
            || report.spacing > before.spacing * 1.08 + EPS
            || report.spacing_median > before.spacing_median * 1.10 + EPS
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

pub(crate) fn tighten(
    network: &Network,
    graph: &Graph,
    options: &Options,
    requests: &[Request],
    best: &mut Candidate,
    mut page: svg::PageDetails,
    bend_limit: usize,
) {
    if best.report.stations < 24 || best.report.labelled != best.report.stations || !requests.is_empty() {
        return;
    }
    if best.report.label_fill >= 0.04 || best.report.label_fill <= 0. {
        return;
    }
    let [width, height] = page.size;
    let aspect = width / height;
    let alternate = (options.target_aspect_ratio.is_none()
        && best.report.label_fill < 0.012
        && best.report.stations >= 70
        && best.report.empty > 0.62
        && (0.50..=2.0).contains(&aspect))
    .then(|| best.clone());
    let Some(mut geometry) = route::from_map(graph, &best.map) else { return };
    let short_folds = route::short_crossing_folds(graph, &best.map);
    let mut pass = Pass { network, graph, options, centre: None, bend_limit, short_folds };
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
        if pass.accept(best, &mut page, map, false) {
            geometry = route::from_map(graph, &best.map).unwrap_or(smaller);
            break;
        }
    }
    if best.report.label_fill < 0.038 {
        if let Some(mut map) = cut(graph, &geometry, &best.map, options.text_size) {
            // A move that unbalances the sheet or hides a name can still
            // donate some space. Stay on the same motion back toward the
            // last verified drawing instead of stretching the other axis.
            if !pass.accept(best, &mut page, map.clone(), false) {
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
                pass.accept(best, &mut page, map, false);
            }
        }
    }
    // Try an alternate projection for a sparse natural view. This can
    // relocate whole branches when the existing bearings leave no cut.
    if let Some(base) = alternate.filter(|_| best.report.label_fill < 0.02) {
        let aim = if (0.85..1.11).contains(&aspect) { 1.4 } else { 1. };
        let projection = Options { target_aspect_ratio: Some(aim), ..options.clone() };
        let important = base.map.protected_walks.clone();
        let (mut candidate, _) = paper::fit(network, graph, &projection, requests, base, aim);
        candidate.map.aspect = None;
        candidate.map.paper_omissions = None;
        candidate.map.protected_walks = important;
        candidate.report.paper = None;
        pass.repair_projection(&mut candidate);
        if let Some(candidate_page) = svg::compact_page_details(&candidate.map, options.text_size, None) {
            candidate.report.label_fill = candidate_page.label_fill(None);
            if candidate.report.label_fill > best.report.label_fill * 1.25
                && !pass.new_short_fold(&candidate.map)
                && candidate.report.empty < best.report.empty * 0.9
                && candidate.report.bends <= best.report.bends
                && (candidate.report.ring_error - best.report.ring_error).abs() < 1e-7
                && minimum_stop_gap(&candidate.map) + EPS >= (2. * MARKER_RADIUS).min(minimum_stop_gap(&best.map))
                && page.walks.iter().all(|pair| candidate_page.walks.contains(pair))
                && walks_fit(&best.map, &candidate.map)
            {
                *best = candidate;
                page = candidate_page;
            }
        }
    }
    if best.report.label_fill < 0.028 && best.report.empty > 0.50 && best.report.stations >= 60 {
        if let Some(geometry) = route::from_map(graph, &best.map) {
            let paper = best.map.aspect.map(|fit| (fit.target, fit.actual));
            let order: Vec<_> = best.map.tracks.iter().map(|track| track.lines.clone()).collect();
            for shifted in Tails::new(graph).fold(graph, &geometry, paper) {
                let Some(map) = pass.typeset(&shifted, &best.map, &order) else { continue };
                if pass.accept(best, &mut page, map, true) {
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
    fn a_short_interval_does_not_pin_the_rest_of_the_row() {
        let points = vec![[0., 0.], [1., 0.], [5., 0.], [7., 0.], [3., 4.], [3., 6.]];
        let ends = [[0, 1], [1, 2], [2, 3], [4, 5]];
        let graph = Graph {
            nodes: (0..points.len()).map(|i| Node { station: Some(i), lines: vec![0], at: points[i] }).collect(),
            edges: ends.map(|ends| Edge { ends, lines: vec![0] }).to_vec(),
            ..Default::default()
        };
        let mut mesh = Mesh { points, paths: ends.map(|p| p.to_vec()).to_vec() };
        let moves = offsets(&mesh, &graph, &[false; 4], &[], 0);
        assert!(slide(&mut mesh, &mut [], 0, &moves, 1.));
        let length = |a: usize, b: usize| mesh.points[b][0] - mesh.points[a][0];
        assert!((length(0, 1) - 1.).abs() < EPS);
        assert!((1.8..4.).contains(&length(1, 2)));
        assert_eq!(mesh.points[4][0], mesh.points[5][0]);
        assert_eq!(mesh.points[5][1] - mesh.points[4][1], 2.);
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
        even_stops(&mut mesh, &graph, &[false; 3]);
        assert_eq!(mesh.points, [[0., 0.], [1., 1.], [2., 2.], [3., 3.]]);
    }
}
