//! Take out slack after the route and the first set of names are known.

use super::{delta, dot, paper, walks_fit, Centre, Footprint, Graph, Mesh, Point, AXES, EPS, MARKER_RADIUS};
use crate::{
    continuation::Request,
    label,
    model::{Label, Map, Network, Options},
    quality,
    route::{self, Routed},
    svg, Candidate,
};
use std::collections::{BTreeMap, VecDeque};

const CLEARANCE: f64 = 0.005;

#[derive(Clone, Copy)]
pub(super) struct Name {
    pub(super) rect: label::Rect,
    pub(super) em: f64,
    pub(super) row: f64,
}

struct Segment {
    ends: [usize; 2],
    dir: Point,
    radius: f64,
    minimum: f64,
    ring: bool,
    straight_hop: bool,
}

pub(super) struct Geometry {
    mesh: Mesh,
    node_count: usize,
    names: Vec<Option<Name>>,
    segments: Vec<Segment>,
    marks: Vec<usize>,
    links: Vec<[usize; 2]>,
    transfers: Vec<usize>,
}

pub(super) struct District {
    inside: Vec<usize>,
    outside: Vec<usize>,
}

// For a diagonal, divide the space the boxes need on each page axis by
// the component along that axis. Clearing either projection is enough.
fn text_pitch(ends: [usize; 2], points: &[Point], names: &[Option<Name>], dir: Point) -> f64 {
    let [Some(a), Some(b)] = ends.map(|i| names.get(i).copied().flatten()) else { return 0. };
    let horizontal = dir[1] == 0.;
    let normal = [-dir[1], dir[0]];
    let u = dot(delta(a.rect.center, points[ends[0]]), normal);
    let v = dot(delta(b.rect.center, points[ends[1]]), normal);
    if dir[0] != 0. && u * v < 0. && (u - v).abs() >= a.rect.extent(normal) + b.rect.extent(normal) + 2. * label::PAD {
        return 0.;
    }
    let width = a.rect.extent(AXES[0]) + b.rect.extent(AXES[0]) + a.em.max(b.em);
    let height = a.rect.extent(AXES[1]) + b.rect.extent(AXES[1]) + 0.5 * a.row.max(b.row);
    if horizontal {
        width
    } else if dir[0] == 0. {
        height
    } else {
        (width / dir[0].abs()).min(height / dir[1].abs())
    }
}

impl Geometry {
    pub(super) fn names(map: &Map, size: f64) -> Vec<Option<Name>> {
        let indices: BTreeMap<_, _> = map.stations.iter().enumerate().rev().map(|(i, stop)| (stop.id.as_str(), i)).collect();
        let mut names = vec![None; map.stations.len()];
        for name in &map.labels {
            if let Some(&i) = indices.get(name.station.as_str()) {
                let em = name.size(size);
                names[i] = Some(Name { rect: label::name_box(name, size), em, row: crate::text::name_height(1, em) });
            }
        }
        names
    }

    pub(super) fn new(graph: &Graph, route: &Routed, names: Vec<Option<Name>>, lines: usize) -> Option<Self> {
        let mesh = Mesh::new(graph, route)?;
        let marks: Vec<_> = graph.nodes.iter().enumerate().filter_map(|(i, n)| n.station.map(|_| i)).collect();
        let transfers = marks
            .iter()
            .copied()
            .filter(|&i| graph.nodes[i].lines.len() > 1 || graph.links.iter().any(|e| e.contains(&i)))
            .collect();
        let rings = paper::ring_edges(graph, lines);
        let mut segments = Vec::new();
        for ((edge, path), ring) in graph.edges.iter().zip(&mesh.paths).zip(rings) {
            let radius = 0.08 * edge.lines.len().max(1) as f64 + 0.02;
            let marked = |i: usize| graph.nodes.get(i).is_some_and(|n| n.station.is_some());
            let straight_hop = path.len() == 2 && edge.ends.into_iter().all(marked);
            for &ends in path.array_windows() {
                let [a, b] = ends.map(|i| mesh.points[i]);
                let dir = super::super::bearing(a, b)?;
                let length = dot(delta(b, a), dir);
                let minimum = if straight_hop {
                    text_pitch(ends, &mesh.points, &names, dir).max(2. * MARKER_RADIUS + CLEARANCE + (radius - 0.10).max(0.))
                } else {
                    // Keep short bend arms recognizable and station-to-crossing
                    // legs open. Straight through crossings have no name box.
                    let gap: f64 =
                        if path.len() > 2 && ends.into_iter().any(|i| i < graph.nodes.len() && !marked(i)) { 1. } else { 0.5 };
                    gap.min(length)
                };
                segments.push(Segment { ends, dir, radius, minimum, ring, straight_hop });
            }
        }
        Some(Self { mesh, node_count: graph.nodes.len(), names, segments, marks, links: graph.links.clone(), transfers })
    }

    pub(super) fn route(&self, points: &[Point]) -> Routed {
        self.mesh.routed(self.node_count, points)
    }

    pub(super) fn restore_hops(&self, points: &[Point], missing: &[usize], floors: &mut [f64]) -> bool {
        let mut raised = false;
        for &stop in missing {
            let choice = self
                .segments
                .iter()
                .enumerate()
                .filter_map(|(i, s)| {
                    if s.ring || !s.ends.contains(&stop) {
                        return None;
                    }
                    let [a, b] = s.ends;
                    let length = dot(delta(points[b], points[a]), s.dir);
                    let old = dot(delta(self.mesh.points[b], self.mesh.points[a]), s.dir);
                    (old > s.minimum.max(floors[i]).max(length) + EPS).then_some((i, old - length, old))
                })
                .max_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((i, _, old)) = choice {
                floors[i] = old;
                raised = true;
            }
        }
        raised
    }

    pub(super) fn floors(&self) -> Vec<f64> {
        let length = |s: &Segment| dot(delta(self.mesh.points[s.ends[1]], self.mesh.points[s.ends[0]]), s.dir);
        let mut hops: Vec<_> = self.segments.iter().filter(|s| s.straight_hop).map(length).collect();
        hops.sort_unstable_by(f64::total_cmp);
        let pitch = hops.get(hops.len() / 10).copied().unwrap_or(0.) * 0.88;
        self.segments.iter().map(|s| if s.straight_hop { pitch.min(length(s)) } else { 0. }).collect()
    }

    pub(super) fn district(&self, network: &Network, graph: &Graph) -> Option<District> {
        if self.transfers.len() < 3 {
            return None;
        }
        let centre = Centre::from_graph(network, graph);
        let mut inside = Vec::new();
        let mut outside = Vec::new();
        for (i, s) in self.segments.iter().enumerate().filter(|(_, s)| s.straight_hop) {
            let central = s.ends.map(|j| crate::shape::distance(graph.nodes[j].at, centre.at) <= centre.radius + EPS);
            match central {
                [true, true] => inside.push(i),
                [false, false] => outside.push(i),
                _ => {}
            }
        }
        (!inside.is_empty() && !outside.is_empty()).then_some(District { inside, outside })
    }

    pub(super) fn centre_room(&self, district: &District, points: &[Point], floors: &mut [f64]) -> (bool, bool) {
        let length = |points: &[Point], i: usize| {
            let s = &self.segments[i];
            dot(delta(points[s.ends[1]], points[s.ends[0]]), s.dir)
        };
        let median = |points: &[Point]| {
            let mut suburb: Vec<_> = district.outside.iter().map(|&i| length(points, i)).collect();
            suburb.sort_unstable_by(f64::total_cmp);
            crate::quality::median(&suburb).unwrap()
        };
        let outside = median(points);
        let scale = outside / median(&self.mesh.points);
        let mut fits = true;
        let mut changed = false;
        for &i in &district.inside {
            let floor = (0.8 * outside).min(length(&self.mesh.points, i) * scale);
            if length(points, i) + EPS < floor {
                fits = false;
            }
            if floors[i] + EPS < floor && !self.segments[i].ring {
                floors[i] = floor;
                changed = true;
            }
        }
        (fits, changed)
    }

    pub(super) fn solve(&self, floors: &[f64]) -> Vec<Point> {
        let mut points = self.mesh.points.clone();
        for axis in 0..AXES.len() {
            if let Some(next) = self.slide(&points, axis, floors, !floors.is_empty()) {
                points = next;
            }
        }
        points
    }

    pub(super) fn interpolate(&self, points: &[Point], fraction: f64) -> Vec<Point> {
        self.mesh.points.iter().zip(points).map(|(a, b)| std::array::from_fn(|k| a[k] + fraction * (b[k] - a[k]))).collect()
    }

    fn slide(&self, points: &[Point], axis: usize, floors: &[f64], protect_transfers: bool) -> Option<Vec<Point>> {
        let direction = AXES[axis];
        let cross = axis ^ 1;
        let mut groups: Vec<_> = (0..points.len()).collect();
        for segment in &self.segments {
            if segment.ring || dot(segment.dir, direction).abs() < 1. - EPS {
                join(&mut groups, segment.ends);
            }
        }
        for &link in &self.links {
            join(&mut groups, link);
        }
        if protect_transfers {
            if let Some((&first, others)) = self.transfers.split_first() {
                for &transfer in others {
                    join(&mut groups, [first, transfer]);
                }
            }
        }
        for i in 0..groups.len() {
            groups[i] = root(&groups, i);
        }
        if groups.iter().all(|&i| i == groups[0]) {
            return None;
        }
        let mut limits = vec![Vec::new(); points.len()];
        let mut adjacent = vec![Vec::new(); points.len()];
        for (i, segment) in self.segments.iter().enumerate() {
            let [mut a, mut b] = segment.ends;
            if groups[a] == groups[b] {
                continue;
            }
            if dot(segment.dir, direction) < 0. {
                std::mem::swap(&mut a, &mut b);
            }
            let length = dot(delta(points[b], points[a]), direction);
            let minimum = segment.minimum.max(floors.get(i).copied().unwrap_or(0.));
            limits[groups[a]].push((groups[b], length - minimum));
            if segment.straight_hop {
                adjacent[a].push(b);
                adjacent[b].push(a);
            }
        }
        let mut objects = self.footprints(points);
        let mut ranges = vec![[f64::INFINITY, f64::NEG_INFINITY]; points.len()];
        let mut members = vec![0; points.len()];
        for (i, &point) in points.iter().enumerate() {
            let k = groups[i];
            let x = dot(point, direction);
            ranges[k][0] = ranges[k][0].min(x);
            ranges[k][1] = ranges[k][1].max(x);
            members[k] += 1;
        }
        for object in &objects {
            let [a, b] = object.support[axis].map(|i| groups[i]);
            ranges[a][0] = ranges[a][0].min(object.bounds[axis][0]);
            ranges[b][1] = ranges[b][1].max(object.bounds[axis][1]);
        }
        objects.sort_by(|a, b| a.bounds[cross][0].total_cmp(&b.bounds[cross][0]));
        for (i, a) in objects.iter().enumerate() {
            for b in objects[i + 1..].iter().take_while(|b| b.bounds[cross][0] <= a.bounds[cross][1] + CLEARANCE) {
                separate(a, b, &groups, direction, &mut limits);
            }
        }
        let shifts = shortest_span(&mut limits, &ranges, &members, |i, shift, bias| {
            let &[a, b] = adjacent[i].as_slice() else { return None };
            let [u, v] = [a, b].map(|j| dot(delta(points[j], points[i]), direction));
            (u * v < 0.).then(|| (u + v + shift[groups[a]] + bias[groups[a]] + shift[groups[b]] + bias[groups[b]]) * 0.5)
        })?;
        let next: Vec<_> =
            points.iter().zip(&groups).map(|(p, &i)| std::array::from_fn(|k| p[k] + shifts[i] * direction[k])).collect();
        // Diagonal motion couples x and y. Keep it only when their page
        // area improves, since the minimum diagonal span alone can widen it.
        if axis >= 2 && self.page_area(&next) > self.page_area(points) + EPS {
            return None;
        }
        Some(next)
    }

    fn footprints(&self, points: &[Point]) -> Vec<Footprint> {
        let names = self.names.iter().enumerate().filter_map(|(i, n)| {
            let mut rect = n.as_ref()?.rect;
            let shift = delta(points[i], self.mesh.points[i]);
            rect.center = std::array::from_fn(|k| rect.center[k] + shift[k]);
            Some(Footprint::name(i, rect))
        });
        let markers = self.marks.iter().map(|&i| Footprint::segment(points, [i; 2], MARKER_RADIUS));
        let tracks = self.segments.iter().map(|s| Footprint::segment(points, s.ends, s.radius));
        let walks = self.links.iter().map(|&ends| Footprint::segment(points, ends, 0.025));
        markers.chain(tracks).chain(walks).chain(names).collect()
    }

    fn page_area(&self, points: &[Point]) -> f64 {
        let mut bounds = [[f64::INFINITY, f64::NEG_INFINITY]; 2];
        for object in self.footprints(points) {
            for (k, [lo, hi]) in bounds.iter_mut().enumerate() {
                *lo = lo.min(object.bounds[k][0]);
                *hi = hi.max(object.bounds[k][1]);
            }
        }
        bounds.into_iter().map(|[lo, hi]| hi - lo).product()
    }
}

fn root(groups: &[usize], mut i: usize) -> usize {
    while groups[i] != i {
        i = groups[i];
    }
    i
}

fn join(groups: &mut [usize], ends: [usize; 2]) {
    let [a, b] = ends.map(|i| root(groups, i));
    groups[a.max(b)] = a.min(b);
}

type Limits = Vec<Vec<(usize, f64)>>;

fn separate(a: &Footprint, b: &Footprint, groups: &[usize], direction: Point, limits: &mut Limits) {
    if a.ends.iter().any(|v| b.ends.contains(v)) {
        return;
    }
    let mut best = None;
    let mut closest = None;
    for (k, axis) in AXES.into_iter().enumerate() {
        for (left, right, speed) in [(a, b, dot(direction, axis)), (b, a, -dot(direction, axis))] {
            let gap = right.bounds[k][0] - left.bounds[k][1];
            let [x, y] = [groups[left.support[k][1]], groups[right.support[k][0]]];
            let (from, to) = if speed > 0. { (x, y) } else { (y, x) };
            if gap < -EPS {
                if closest.is_none_or(|(_, _, _, old)| gap > old) {
                    closest = Some((from, to, speed, gap));
                }
                continue;
            }
            if speed.abs() < EPS || x == y {
                return;
            }
            let loss = (gap - CLEARANCE).max(0.) / speed.abs();
            if best.is_none_or(|(_, _, old)| loss > old) {
                best = Some((from, to, loss));
            }
        }
    }
    if let Some((a, b, loss)) = best {
        limits[a].push((b, loss));
    } else if let Some((a, b, speed, _)) = closest {
        // An incumbent may already touch a reserved margin. Keep its
        // best separating projection from getting any tighter.
        if a != b && speed.abs() >= EPS {
            limits[a].push((b, 0.));
        }
    }
}

// Convert signed losses to nonnegative losses using a feasible potential.
// Negative losses ask an originally short hop to open as the page shrinks.
fn potential(limits: &Limits) -> Option<Vec<f64>> {
    let n = limits.len();
    let mut shift = vec![0.; n];
    let mut queued = vec![false; n];
    let mut pending = VecDeque::new();
    for (i, row) in limits.iter().enumerate() {
        if row.iter().any(|&(_, loss)| loss < -EPS) {
            pending.push_back(i);
            queued[i] = true;
        }
    }
    let mut steps = 0;
    while let Some(a) = pending.pop_front() {
        steps += 1;
        if steps > n * 8 {
            return None;
        }
        queued[a] = false;
        for &(b, loss) in &limits[a] {
            let next = shift[a] - loss;
            if next > shift[b] + EPS {
                shift[b] = next;
                if !queued[b] {
                    pending.push_back(b);
                    queued[b] = true;
                }
            }
        }
    }
    Some(shift)
}

fn shortest_span(
    limits: &mut Limits,
    ranges: &[[f64; 2]],
    members: &[usize],
    midpoint: impl Fn(usize, &[f64], &[f64]) -> Option<f64>,
) -> Option<Vec<f64>> {
    let [low, high] = ranges.iter().fold([f64::INFINITY, f64::NEG_INFINITY], |[l, h], &[a, b]| [l.min(a), h.max(b)]);
    let bias = potential(limits).unwrap_or_else(|| {
        // The inherited drawing can already be tighter than the desired
        // name pitch. If opening all of those gaps is infeasible on this
        // axis, protect their current lengths and tighten the rest.
        for row in limits.iter_mut() {
            for (_, loss) in row {
                *loss = loss.max(0.);
            }
        }
        vec![0.; limits.len()]
    });
    let mut reverse = vec![Vec::new(); limits.len()];
    for (a, row) in limits.iter_mut().enumerate() {
        for (b, loss) in row {
            *loss = (*loss + bias[*b] - bias[a]).max(0.);
            reverse[*b].push((a, *loss));
        }
    }
    let ranges: Vec<_> = ranges.iter().zip(bias.iter()).map(|(&[a, b], shift)| [a + shift, b + shift]).collect();
    let first_origin =
        ranges.iter().map(|&[a, _]| a).fold(f64::NEG_INFINITY, |max, a| if a.is_finite() { max.max(a) } else { max });
    let last_origin = ranges.iter().map(|&[_, b]| b).fold(f64::INFINITY, |min, b| if b.is_finite() { min.min(b) } else { min });
    let first = paper::envelope(limits, ranges.iter().map(|&[a, _]| (first_origin - a).max(0.)).collect());
    let last = paper::envelope(&reverse, ranges.iter().map(|&[_, b]| (b - last_origin).max(0.)).collect());
    let width = first.iter().zip(&ranges).map(|(&x, &[_, b])| x - first_origin + b).fold(f64::NEG_INFINITY, f64::max);
    if width > high - low + EPS {
        return None;
    }
    let left = (high + low - width) * 0.5;
    let centre = high + low - first_origin - last_origin;
    let mut shifts: Vec<_> = first.iter().zip(last).map(|(&a, b)| (a - b + centre) * 0.5).collect();
    for pass in 0..2 {
        for index in 0..limits.len() {
            let i = if pass == 0 { index } else { limits.len() - index - 1 };
            if members[i] != 1 {
                continue;
            }
            let Some(want) = midpoint(i, &shifts, &bias) else { continue };
            let [lo, hi] = ranges[i];
            let min = reverse[i].iter().map(|&(a, loss)| shifts[a] - loss).fold(left - lo, f64::max);
            let max = limits[i].iter().map(|&(b, loss)| shifts[b] + loss).fold(left + width - hi, f64::min);
            // The midpoint uses physical rather than reweighted shifts.
            shifts[i] = (want - bias[i]).max(min).min(max.max(min));
        }
    }
    Some(shifts.into_iter().zip(bias).map(|(x, b)| x + b).collect())
}

fn angle_counts(names: &[Label]) -> [usize; 2] {
    let mut counts = [0; 2];
    for name in names {
        let angle = name.angle.rem_euclid(180.);
        if angle > EPS {
            counts[usize::from((angle - 90.).abs() > EPS)] += 1;
        }
    }
    counts
}

pub(crate) fn fit_names(
    network: &Network,
    graph: &Graph,
    options: &Options,
    requests: &[Request],
    best: &mut Candidate,
    old_page: &svg::PageDetails,
) {
    let size = options.text_size;
    let before = &best.map;
    let report = &best.report;
    if before.aspect.is_some() || !requests.is_empty() || report.labelled < report.stations || report.stations < 3 {
        return;
    }
    let Some(route) = route::from_map(graph, before) else { return };
    let Some(geometry) = Geometry::new(graph, &route, Geometry::names(before, size), before.lines.len()) else {
        return;
    };
    let angles = angle_counts(&before.labels);
    let folds = route::short_crossing_folds(graph, before);
    let positions: BTreeMap<_, _> = before.stations.iter().enumerate().rev().map(|(i, s)| (s.id.as_str(), i)).collect();
    let order: Vec<_> = before.tracks.iter().map(|t| t.lines.clone()).collect();
    let supports = |routed: &Routed| {
        let labels = before
            .labels
            .iter()
            .cloned()
            .map(|mut l| {
                let i = positions[l.station.as_str()];
                let shift = delta(routed.at[i], route.at[i]);
                l.at = std::array::from_fn(|k| l.at[k] + shift[k]);
                l
            })
            .collect();
        let mut map = Map::assemble(network, graph, routed, &order, labels);
        map.protected_walks.clone_from(&before.protected_walks);
        map
    };
    let district = geometry.district(network, graph);
    let mut floors = geometry.floors();
    let mut points = geometry.solve(&floors);
    let mut fraction = 1.;
    let large = report.stations >= 120;
    if large && geometry.transfers.len() >= 3 {
        fraction = 0.5;
    }
    for _ in 0..if large { 2 } else { 3 } {
        let solution = geometry.interpolate(&points, fraction);
        if let Some(district) = &district {
            let (fits, raised) = geometry.centre_room(district, &solution, &mut floors);
            if !fits {
                if raised {
                    points = geometry.solve(&floors);
                    continue;
                }
                return;
            }
        }
        let routed = geometry.route(&solution);
        let mut map = supports(&routed);
        if route::short_crossing_folds(graph, &map).iter().any(|fold| !folds.contains(fold)) {
            fraction *= 0.5;
            continue;
        }
        let mut page = svg::compact_page_details(&map, size, None);
        if page.as_ref().is_some_and(|p| p.label_fill(None) < report.label_fill * 1.004) {
            break;
        }
        let mut measured = page.as_ref().map(|_| quality::measure_geometry(network, graph, &map, size));
        if measured.as_ref().is_none_or(|m| m.hard_violations != 0) {
            let (labels, _) = label::place_compact(network, graph, &routed, &order, options, &[]);
            if labels.len() < before.labels.len() {
                let present: std::collections::BTreeSet<_> = labels.iter().map(|l| l.station.as_str()).collect();
                let missing: Vec<_> = positions.iter().filter_map(|(&id, &i)| (!present.contains(id)).then_some(i)).collect();
                if geometry.restore_hops(&solution, &missing, &mut floors) {
                    points = geometry.solve(&floors);
                    continue;
                }
                fraction *= 0.5;
                continue;
            }
            map.labels = labels;
            page = svg::compact_page_details(&map, size, None);
            measured = page.as_ref().map(|_| quality::measure_geometry(network, graph, &map, size));
        }
        if let (Some(mut measured), Some(page)) = (measured, page) {
            let new_angles = angle_counts(&map.labels);
            let new_fill = page.label_fill(None);
            if measured.spacing > report.spacing * 1.08 + EPS || measured.spacing_median > report.spacing_median * 1.10 + EPS {
                break;
            }
            if measured.hard_violations == 0
                && measured.labelled == report.labelled
                && measured.bends <= report.bends
                && measured.short_bends <= report.short_bends
                && measured.kinks <= report.kinks
                && measured.horizontal_ratio + EPS >= report.horizontal_ratio
                && new_angles.into_iter().zip(angles).all(|(a, b)| a <= b)
                && measured.ring_error <= report.ring_error + 1e-7
                && measured.direction_error <= report.direction_error + 1e-7
                // Protect the local turn repair from a subsequent pitch
                // change. Large networks never ran that repair.
                && measured.score + 0.18 >= report.score
                && (!graph.local_refinements() || measured.kinks == 0 || measured.score + EPS >= report.score)
                && new_fill >= report.label_fill * 1.004
                && page.size[0] * page.size[1] <= old_page.size[0] * old_page.size[1]
                && walks_fit(before, &map)
            {
                measured.label_fill = new_fill;
                best.map = map;
                best.report = measured;
                break;
            }
        }
        // Geometry and legibility checks may leave only part of this
        // motion usable. The two drawings have the same segment bearings.
        fraction *= 0.5;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        graph::{self, Edge, Node},
        label::Rect,
        model::{Line, Station},
    };
    use std::f64::consts::SQRT_2;

    fn geometry(points: &[Point], edges: &[[usize; 2]], labels: &[(usize, f64, Point)]) -> Geometry {
        let nodes = points.iter().enumerate().map(|(i, &at)| Node { at, station: Some(i), lines: vec![0] }).collect();
        let edges = edges.iter().map(|&ends| Edge { ends, lines: vec![0] }).collect();
        let graph = Graph { nodes, edges, ..Graph::default() };
        let paths = graph.edges.iter().map(|edge| edge.ends.map(|i| points[i]).to_vec()).collect();
        let route = Routed { at: points.to_vec(), paths };
        let mut names = vec![None; points.len()];
        for &(i, width, offset) in labels {
            let [x, y] = points[i];
            names[i] = Some(Name {
                rect: Rect { center: [x + offset[0], y + offset[1]], axis: [1., 0.], half: [width / 2., 0.2] },
                em: 0.3,
                row: 0.4,
            });
        }
        Geometry::new(&graph, &route, names, 1).unwrap()
    }

    fn close(actual: f64, expected: f64) {
        assert!((actual - expected).abs() < 1e-7, "{actual} != {expected}");
    }

    #[test]
    fn three_long_names_on_one_side() {
        let points = geometry(
            &[[0., 0.], [5., 0.], [10., 0.]],
            &[[0, 1], [1, 2]],
            &[(0, 2.4, [0., -0.8]), (1, 2.4, [0., -0.8]), (2, 2.4, [0., -0.8])],
        )
        .solve(&[]);
        close(points[1][0] - points[0][0], 2.7);
        close(points[2][0] - points[1][0], 2.7);
    }

    #[test]
    fn alternating_short_names_leave_only_marker_clearance() {
        let points = geometry(
            &[[0., 0.], [4., 0.], [8., 0.]],
            &[[0, 1], [1, 2]],
            &[(0, 0.6, [0., -0.8]), (1, 0.6, [0., 0.8]), (2, 0.6, [0., -0.8])],
        )
        .solve(&[]);
        close(points[1][0] - points[0][0], 0.525);
        close(points[2][0] - points[1][0], 0.525);
    }

    #[test]
    fn vertical_pitch_is_a_row_and_a_half() {
        let points = geometry(&[[0., 0.], [0., 4.]], &[[0, 1]], &[(0, 1.6, [1.2, 0.]), (1, 1.6, [1.2, 0.])]).solve(&[]);
        close(points[1][1] - points[0][1], 0.6);
    }

    #[test]
    fn diagonal_pitch_uses_the_row_projection() {
        let points = geometry(&[[0., 0.], [4., 4.]], &[[0, 1]], &[(0, 1.6, [1.2, 0.]), (1, 1.6, [1.2, 0.])]).solve(&[]);
        close((points[1][0] - points[0][0]) * SQRT_2, 0.6 * SQRT_2);
        close(points[1][0] - points[0][0], points[1][1] - points[0][1]);
    }

    #[test]
    fn parallel_tracks_leave_space_for_a_name_between_them() {
        let points = geometry(&[[0., 0.], [4., 0.], [0., 4.], [4., 4.]], &[[0, 1], [2, 3]], &[(0, 1.2, [0.6, 0.8])]).solve(&[]);
        // The upper marker lies over the box and protrudes past its track.
        close(points[2][1] - points[0][1], 0.8 + 0.2 + 0.01 + MARKER_RADIUS + CLEARANCE);
    }

    #[test]
    fn a_branch_can_shorten_while_the_ring_keeps_its_intervals() {
        let points = geometry(
            &[[0., 0.], [3., 0.], [3., 3.], [0., 3.], [9., 0.]],
            &[[0, 1], [1, 2], [2, 3], [3, 0], [1, 4]],
            &[(1, 1.2, [0., -0.8]), (4, 1.2, [0., -0.8])],
        )
        .solve(&[]);
        for i in 0..4 {
            let j = (i + 1) % 4;
            close(crate::shape::distance(points[i], points[j]), 3.);
        }
        close(points[4][0] - points[1][0], 1.5);
    }

    #[test]
    fn the_central_interval_gets_four_fifths_of_the_outside_median() {
        let at = [[0., 0.], [6., 0.], [0., 4.], [4., 4.], [0., 8.], [6., 8.]];
        let shape = geometry(&at, &[[0, 1], [2, 3], [4, 5]], &[]);
        let district = District { inside: vec![0], outside: vec![1, 2] };
        let mut compact = at;
        compact[1][0] = 3.;
        let mut floors = vec![0.; 3];
        assert_eq!(shape.centre_room(&district, &compact, &mut floors), (false, true));
        assert_eq!(floors, [4., 0., 0.]);
        compact[1][0] = 4.;
        assert_eq!(shape.centre_room(&district, &compact, &mut floors), (true, false));
    }

    #[test]
    fn a_short_central_interval_keeps_its_share_if_the_outside_grows() {
        let at = [[0., 0.], [3., 0.], [0., 4.], [4., 4.], [0., 8.], [6., 8.]];
        let shape = geometry(&at, &[[0, 1], [2, 3], [4, 5]], &[]);
        let district = District { inside: vec![0], outside: vec![1, 2] };
        let mut compact = at;
        compact[3][0] = 5.;
        compact[5][0] = 7.;
        let mut floors = vec![0.; 3];
        assert_eq!(shape.centre_room(&district, &compact, &mut floors), (false, true));
        close(floors[0], 3.6);
        assert_eq!(&floors[1..], [0., 0.]);
    }

    #[test]
    fn a_missing_name_opens_only_its_most_shortened_hop() {
        let shape = geometry(&[[0., 0.], [5., 0.], [9., 0.], [13., 0.]], &[[0, 1], [1, 2], [2, 3]], &[]);
        let compact = [[0., 0.], [2., 0.], [5., 0.], [6., 0.]];
        let mut floors = vec![0.; 3];
        assert!(shape.restore_hops(&compact, &[1], &mut floors));
        assert_eq!(floors, [5., 0., 0.]);
    }

    #[test]
    fn random_small_networks_keep_their_shape_and_names() {
        let mut seed = 0x5eed_0010_u32;
        let mut next = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            seed >> 16
        };
        let options = Options::default();
        let mut improved = 0;
        for case in 0..1000 {
            let a = 3. + f64::from(next() % 9) / 3.;
            let b = 3. + f64::from(next() % 9) / 3.;
            let c = 3. + f64::from(next() % 9) / 3.;
            let (mut at, services) = match next() % 4 {
                0 => (vec![[0., 0.], [a, 0.], [a + b, 0.], [a + b + c, c]], vec![vec![0, 1, 2, 3]]),
                1 => (vec![[0., 0.], [a, 0.], [a + b, 0.], [0., c], [a + b, c]], vec![vec![0, 1, 2], vec![3, 4]]),
                2 => (vec![[0., 0.], [a, 0.], [a, b], [0., b], [a + c, 0.]], vec![vec![0, 1, 2, 3, 0], vec![1, 4]]),
                _ => (vec![[0., 0.], [a, 0.], [a + b, 0.], [a, -c], [a + c, c]], vec![vec![0, 1, 2], vec![3, 1, 4]]),
            };
            for p in &mut at {
                if case % 2 == 0 {
                    p.swap(0, 1);
                }
                if case % 3 == 0 {
                    p[1] = -p[1];
                }
            }
            let net = Network {
                stations: at
                    .iter()
                    .enumerate()
                    .map(|(i, &[x, y])| Station {
                        id: i.to_string(),
                        name: ["Pine", "Oak", "Mill Road", "Town Hall", "Glen"][(i + next() as usize) % 5].into(),
                        lon: x * 0.001,
                        lat: -y * 0.001,
                        ..Station::default()
                    })
                    .collect(),
                lines: services
                    .into_iter()
                    .enumerate()
                    .map(|(i, path)| Line {
                        id: i.to_string(),
                        name: format!("Line {i}"),
                        paths: vec![path.iter().map(usize::to_string).collect()],
                        ..Line::default()
                    })
                    .collect(),
                ..Network::default()
            };
            let graph = graph::build(&net).unwrap();
            let at: Vec<_> = graph.nodes.iter().map(|n| at[n.station.unwrap()]).collect();
            let paths = graph.edges.iter().map(|e| e.ends.map(|i| at[i]).to_vec()).collect();
            let route = Routed { at, paths };
            let mut result = Candidate::measure(&net, &graph, &route, &options, &[]);
            assert_eq!(result.report.hard_violations, 0, "case {case}");
            assert_eq!(result.report.labelled, net.stations.len(), "case {case}");
            let page = crate::svg::page_details(&result.map, options.text_size, None);
            result.report.label_fill = page.label_fill(None);
            let seed = result.clone();
            fit_names(&net, &graph, &options, &[], &mut result, &page);
            let mut shuffled = net.clone();
            shuffled.stations.reverse();
            shuffled.lines.reverse();
            let canonical = crate::canonical_network(shuffled);
            let reordered = graph::build(&canonical).unwrap();
            let mut repeated = seed.clone();
            fit_names(&canonical, &reordered, &options, &[], &mut repeated, &page);
            assert_eq!(serde_json::to_vec(&result.map).unwrap(), serde_json::to_vec(&repeated.map).unwrap(), "case {case}");
            let next = &result.report;
            assert_eq!(next.hard_violations, 0, "case {case}");
            assert_eq!(next.labelled, seed.report.labelled, "case {case}");
            let new_page = crate::svg::page_details(&result.map, options.text_size, None);
            let area = |p: &crate::svg::PageDetails| p.size[0] * p.size[1];
            assert!(area(&new_page) <= area(&page) + EPS, "case {case}");
            improved += usize::from(area(&new_page) + EPS < area(&page));
            for (old, new) in seed.map.tracks.iter().zip(&result.map.tracks) {
                assert_eq!(old.lines, new.lines, "case {case}");
                assert_eq!(old.points.len(), new.points.len(), "case {case}");
                for (&[a, b], &[c, d]) in old.points.array_windows().zip(new.points.array_windows()) {
                    let bearing = super::super::super::bearing;
                    assert_eq!(bearing(a, b), bearing(c, d), "case {case}");
                }
            }
        }
        assert!(improved > 0, "every proposal was rejected");
    }
}
