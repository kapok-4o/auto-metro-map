//! Fit anchored suburban branches around the outer edges of a sheet.

use crate::{
    graph::Graph,
    label::{self, Rect},
    model::{Anchor, Label, Map, Network, Options, Point},
    quality::{self, Centre},
    shape, svg, Candidate,
};
use std::{collections::BTreeMap, f64::consts::FRAC_1_SQRT_2};

use super::rows::{self, Row};

const EPS: f64 = 1e-7;
const MIN_STATIONS: usize = 200;
const SIDE_BIAS: f64 = 0.21;
const D: f64 = FRAC_1_SQRT_2;
const DIRS: [Point; 8] = [[1., 0.], [D, D], [0., 1.], [-D, D], [-1., 0.], [-D, -D], [0., -1.], [D, -D]];

fn add(a: Point, b: Point) -> Point {
    [a[0] + b[0], a[1] + b[1]]
}

fn scale(p: Point, k: f64) -> Point {
    [p[0] * k, p[1] * k]
}

fn dir(a: Point, b: Point) -> usize {
    let d = super::delta(b, a);
    (0..8).max_by(|&i, &j| super::dot(d, DIRS[i]).total_cmp(&super::dot(d, DIRS[j]))).unwrap()
}

fn length(p: Point) -> f64 {
    shape::distance([0.; 2], p)
}

fn bearing(geographic: Point, drawn: Point) -> Option<f64> {
    let norm = length(geographic) * length(drawn);
    (norm > EPS).then(|| (super::dot(geographic, drawn) / norm).clamp(-1., 1.))
}

fn correct_side(geographic: Point, drawn: Point) -> bool {
    geographic[0].abs() <= SIDE_BIAS * length(geographic) || geographic[0] * drawn[0] > EPS
}

fn direction(real: [Point; 3], drawn: [Point; 3]) -> Option<(f64, bool)> {
    let [origin, elbow, end] = real;
    let [start, pivot, tip] = drawn;
    let geo = super::delta(end, origin);
    let course = super::delta(tip, start);
    let cosine = bearing(geo, course)?;
    let suffix = correct_side(super::delta(end, elbow), super::delta(tip, pivot));
    Some((cosine, correct_side(geo, course) && suffix))
}

pub(crate) fn measure(net: &Network, graph: &Graph, map: &Map, report: &mut quality::Report) {
    if map.folded_arms.is_empty() {
        return;
    }
    let real: BTreeMap<_, _> =
        graph.nodes.iter().filter_map(|n| Some((net.stations.get(n.station?)?.id.as_str(), n.at))).collect();
    let sheet: BTreeMap<_, _> = map.stations.iter().map(|n| (n.id.as_str(), n.at)).collect();
    report.folded_termini = map.folded_arms.len();
    for [start, pivot, tip] in &map.folded_arms {
        let [start, pivot, tip] = [start.as_str(), pivot.as_str(), tip.as_str()];
        let [Some(a), Some(b), Some(c)] = [start, pivot, tip].map(|id| real.get(id).copied()) else {
            report.wrong_fold_directions += 1;
            continue;
        };
        let [Some(p), Some(q), Some(r)] = [start, pivot, tip].map(|id| sheet.get(id).copied()) else {
            report.wrong_fold_directions += 1;
            continue;
        };
        let Some((cosine, same_side)) = direction([a, b, c], [p, q, r]) else {
            report.wrong_fold_directions += 1;
            continue;
        };
        let angle = crate::math::atan2((1. - cosine * cosine).max(0.).sqrt(), cosine).to_degrees();
        report.maximum_fold_angle = Some(report.maximum_fold_angle.map_or(angle, |v| v.max(angle)));
        report.wrong_fold_directions += usize::from(cosine < 0.5 - EPS || !same_side);
    }
}

#[derive(Clone, Copy)]
struct Bounds {
    min: Point,
    max: Point,
}

impl Default for Bounds {
    fn default() -> Self {
        Self { min: [f64::INFINITY; 2], max: [f64::NEG_INFINITY; 2] }
    }
}

impl Bounds {
    fn new(a: Point, b: Point) -> Self {
        Self { min: [a[0].min(b[0]), a[1].min(b[1])], max: [a[0].max(b[0]), a[1].max(b[1])] }
    }

    fn with(self, other: Self) -> Self {
        Self {
            min: [self.min[0].min(other.min[0]), self.min[1].min(other.min[1])],
            max: [self.max[0].max(other.max[0]), self.max[1].max(other.max[1])],
        }
    }

    fn point(self, p: Point) -> Self {
        self.with(Self { min: p, max: p })
    }

    fn name(rect: Rect) -> Self {
        let half = [rect.extent([1., 0.]), rect.extent([0., 1.])];
        Self { min: super::delta(rect.center, half), max: add(rect.center, half) }
    }

    fn near(self, other: Self, gap: f64) -> bool {
        (0..2).all(|i| self.max[i] + gap > other.min[i] && other.max[i] + gap > self.min[i])
    }

    fn cost(self, ratio: f64) -> f64 {
        let [w, h] = super::delta(self.max, self.min);
        let sheet = (w / ratio).max(h);
        // While one side fixes the sheet size, still make room on its neighbours.
        sheet + 0.35 * (w / ratio + h)
    }
}

#[derive(Clone, Copy)]
struct Step {
    edge: usize,
    parent: usize,
    reverse: bool,
}

struct Arm {
    line: usize,
    departure: usize,
    nodes: Vec<usize>,
    steps: Vec<Step>,
    children: Vec<Vec<usize>>,
    stem: usize,
}

impl Arm {
    fn all(graph: &Graph) -> Vec<Self> {
        let mut fixed: Vec<_> = graph.nodes.iter().map(|n| n.station.is_none() || n.lines.len() != 1).collect();
        for &n in graph.links.iter().flatten().chain(graph.station_groups.iter().flatten()) {
            fixed[n] = true;
        }
        let mut adj = vec![Vec::new(); fixed.len()];
        for (i, edge) in graph.edges.iter().enumerate() {
            let [a, b] = edge.ends;
            adj[a].push((b, i, false));
            adj[b].push((a, i, true));
        }
        // Peel leaves towards the protected network. The middle of a Y
        // may connect two interchanges, yet have a third, free branch.
        let mut degree: Vec<_> = adj.iter().map(Vec::len).collect();
        let mut queue: Vec<_> = (0..degree.len()).filter(|&i| !fixed[i] && degree[i] <= 1).collect();
        let mut outer = vec![false; fixed.len()];
        while let Some(i) = queue.pop() {
            if outer[i] {
                continue;
            }
            outer[i] = true;
            for &(j, ..) in &adj[i] {
                if !fixed[j] && !outer[j] {
                    degree[j] -= 1;
                    if degree[j] == 1 {
                        queue.push(j);
                    }
                }
            }
        }
        let fixed: Vec<_> = outer.into_iter().map(|v| !v).collect();
        let mut seen = fixed.clone();
        let mut arms = Vec::new();
        for root in 0..fixed.len() {
            if !fixed[root] {
                continue;
            }
            for &(first, edge, reverse) in &adj[root] {
                if seen[first] {
                    continue;
                }
                let line = graph.nodes[first].lines[0];
                // A crossing can pin the first hop of an arm, but the
                // direction must be measured from a physical station.
                let mut departure = root;
                let mut previous = first;
                for _ in 0..graph.nodes.len() {
                    if graph.nodes[departure].station.is_some() {
                        break;
                    }
                    let Some(&(next, _, _)) = adj[departure]
                        .iter()
                        .find(|&&(next, edge, _)| next != previous && graph.edges[edge].lines.contains(&line))
                    else {
                        break;
                    };
                    if !fixed[next] {
                        break;
                    }
                    (previous, departure) = (departure, next);
                }
                if graph.nodes[departure].station.is_none() {
                    continue;
                }
                let mut arm = Self {
                    line,
                    departure,
                    nodes: vec![root, first],
                    steps: vec![Step { edge, parent: 0, reverse }],
                    children: vec![vec![1], vec![]],
                    stem: 1,
                };
                let mut valid = graph.edges[edge].lines == [line];
                seen[first] = true;
                let mut i = 1;
                while i < arm.nodes.len() {
                    for &(next, edge, reverse) in &adj[arm.nodes[i]] {
                        if edge == arm.steps[i - 1].edge {
                            continue;
                        }
                        if seen[next] {
                            valid = false;
                            continue;
                        }
                        valid &= graph.edges[edge].lines == [line] && graph.nodes[next].lines == [line];
                        seen[next] = true;
                        arm.children[i].push(arm.nodes.len());
                        arm.nodes.push(next);
                        arm.steps.push(Step { edge, parent: i, reverse });
                        arm.children.push(vec![]);
                    }
                    i += 1;
                }
                while let [child] = arm.children[arm.stem].as_slice() {
                    arm.stem = *child;
                }
                if valid {
                    arms.push(arm);
                }
            }
        }
        arms
    }

    fn paths(&self, map: &Map) -> Vec<Vec<Point>> {
        self.steps
            .iter()
            .map(|s| {
                let mut p = map.tracks[s.edge].points.clone();
                if s.reverse {
                    p.reverse();
                }
                p
            })
            .collect()
    }

    fn tips(&self) -> impl Iterator<Item = usize> + '_ {
        (1..self.nodes.len()).filter(|&i| self.children[i].is_empty())
    }

    fn bearing_nodes(&self, pivot: usize, tip: usize) -> [usize; 3] {
        [self.departure, if pivot == 0 { self.departure } else { self.nodes[self.steps[pivot].parent] }, self.nodes[tip]]
    }

    fn apply(&self, edit: &Edit, map: &mut Map) {
        for (i, (step, path)) in self.steps.iter().zip(&edit.paths).enumerate() {
            map.stations[self.nodes[i + 1]].at = *path.last().unwrap();
            let track = &mut map.tracks[step.edge].points;
            track.clone_from(path);
            if step.reverse {
                track.reverse();
            }
            map.labels[self.nodes[i + 1]].clone_from(&edit.labels[i].label);
        }
        for i in self.tips() {
            let ids = self.bearing_nodes(edit.pivot, i).map(|j| map.stations[j].id.clone());
            map.folded_arms.push(ids);
        }
    }
}

type Paths = Vec<Vec<Point>>;

struct Edit {
    score: f64,
    pivot: usize,
    slanted: bool,
    paths: Paths,
    labels: Vec<PlacedName>,
}

struct PlacedName {
    label: Label,
    rect: Rect,
    bounds: Bounds,
    rows: Vec<Row>,
}

impl PlacedName {
    fn new(label: Label, size: f64) -> Self {
        let rect = label::name_box(&label, size);
        let rows = Row::of(&label, size);
        Self { label, rect, bounds: Bounds::name(rect), rows }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Setting {
    Even,
    Alternate,
    Spread,
    Slanted,
}

impl Setting {
    fn cost(self) -> f64 {
        match self {
            Self::Even => 0.,
            Self::Alternate => 0.19,
            Self::Spread => 0.25,
            Self::Slanted => 1.2,
        }
    }
}

fn paths_bounds(paths: &[Vec<Point>]) -> Bounds {
    paths.iter().flatten().fold(Bounds::default(), |b, &p| b.point(p))
}

fn rotated(paths: &Paths, at: usize, angle: usize, shrink: f64) -> Paths {
    let pivot = paths[at][0];
    let [c, s] = DIRS[angle];
    let turn = |p| {
        let [x, y] = super::delta(p, pivot);
        add(pivot, scale([c * x - s * y, s * x + c * y], shrink))
    };
    let mut next = paths.clone();
    next[at..].iter_mut().flatten().for_each(|p| *p = turn(*p));
    next
}

fn normal([x, y]: Point) -> Point {
    [-y, x]
}

fn name_on_side(original: &Label, rect: Rect, at: Point, before: usize, after: usize, side: f64, size: f64) -> Option<Label> {
    let normals = [before, after].map(|d| scale(normal(DIRS[d]), side));
    let [w, h] = rect.half;
    let mut best: Option<(f64, Point, Point)> = None;
    for ray in DIRS {
        let proj = normals.map(|n| super::dot(n, ray));
        if proj.iter().any(|&d| d < EPS) {
            continue;
        }
        let shift = [w * ray[0].signum() * f64::from(ray[0] != 0.), h * ray[1].signum() * f64::from(ray[1] != 0.)];
        let pad = (0.22 * original.size(size) / size).max(0.22);
        let mut distance = pad;
        for (n, d) in normals.into_iter().zip(proj) {
            let extent = w * n[0].abs() + h * n[1].abs();
            distance = distance.max((extent + 0.55 * pad - super::dot(n, shift)) / d);
        }
        let offset = scale(ray, distance);
        let cost = distance + 0.06 * (ray[0].abs() + ray[1].abs());
        if best.as_ref().is_none_or(|(old, ..)| cost < *old) {
            best = Some((cost, shift, offset));
        }
    }
    let (_, shift, offset) = best?;
    let mut name = original.clone();
    name.angle = 0.;
    name.anchor = if shift[0] > 0. {
        Anchor::Start
    } else if shift[0] < 0. {
        Anchor::End
    } else {
        Anchor::Middle
    };
    name.at = add(at, add(offset, [0., shift[1] + 0.85 * original.size(size) - h]));
    Some(name)
}

fn repack(
    paths: &[Vec<Point>],
    rects: &[Rect],
    pivot: usize,
    turn: (usize, usize, usize),
    step: (f64, f64),
    setting: Setting,
) -> Paths {
    let (first, last, split) = turn;
    let (pitch, lead) = step;
    let mut at = paths[pivot][0];
    let mut next = paths[..pivot].to_vec();
    for i in pivot..paths.len() {
        let heading = if i - pivot < split { first } else { last };
        let direction = DIRS[heading];
        let [a, b] = [rects[i], rects[i + 1]];
        // Upright labels on a vertical or diagonal run give up length by
        // stacking. Along a horizontal run their widths determine the pitch.
        let minimum = if direction[1] == 0. {
            let width = a.half[0] + b.half[0];
            let em = 2. * a.half[1].min(b.half[1]) / 1.1;
            match setting {
                Setting::Even => width,
                Setting::Alternate => (width + em) * 0.5,
                Setting::Spread => width + em,
                Setting::Slanted => width * 0.88,
            }
        } else {
            (a.half[1] + b.half[1]) / direction[1].abs()
        };
        let hop = (minimum + 0.12).max(pitch);
        let mut path = vec![at];
        if i == pivot && lead > EPS {
            let original_heading = dir(paths[i][0], paths[i][1]);
            if original_heading != heading {
                path.push(add(at, scale(DIRS[original_heading], lead)));
            }
        }
        let corner = *path.last().unwrap();
        let to = add(corner, scale(direction, hop));
        path.push(to);
        next.push(path);
        at = to;
    }
    next
}

#[derive(Clone, Copy)]
struct Stroke {
    points: [Point; 2],
    ends: [Option<usize>; 2],
    bounds: Bounds,
    width: f64,
}

fn strokes(path: &[Point], ends: [usize; 2], width: f64) -> impl Iterator<Item = Stroke> + '_ {
    path.array_windows().enumerate().map(move |(i, &points)| Stroke {
        points,
        ends: [(i == 0).then_some(ends[0]), (i + 2 == path.len()).then_some(ends[1])],
        bounds: Bounds::new(points[0], points[1]),
        width,
    })
}

impl Stroke {
    fn clear(self, other: Self, gap: f64) -> bool {
        if self.ends.iter().flatten().any(|&n| other.ends.contains(&Some(n))) {
            return true;
        }
        let gap = gap + self.width + other.width;
        !self.bounds.near(other.bounds, gap) || quality::track_gap(self.points, other.points) >= gap
    }

    fn crosses_name(self, name: Rect, bounds: Bounds) -> bool {
        self.bounds.near(bounds, self.width + label::PAD) && name.intersects_track(self.points, self.width)
    }
}

struct Scene {
    tracks: Vec<Stroke>,
    names: Vec<(Rect, Bounds, Vec<Row>)>,
    fixed: Bounds,
}

impl Scene {
    fn new(map: &Map, arm: &Arm, graph: &Graph, size: f64) -> Self {
        let mut fixed = Bounds::default();
        let tracks = graph
            .edges
            .iter()
            .zip(&map.tracks)
            .enumerate()
            .filter(|(i, _)| !arm.steps.iter().any(|s| s.edge == *i))
            .flat_map(|(_, (edge, track))| {
                strokes(&track.points, edge.ends, label::HALF_LINE * map.pen_scale() * edge.lines.len() as f64)
            })
            .chain(map.links.iter().map(|&ends| {
                let points = ends.map(|n| map.stations[n].at);
                Stroke { points, ends: ends.map(Some), bounds: Bounds::new(points[0], points[1]), width: label::HALF_LINE }
            }))
            .inspect(|s| fixed = fixed.with(s.bounds))
            .collect();
        let names = map
            .labels
            .iter()
            .enumerate()
            .filter(|(i, _)| !arm.nodes[1..].contains(i))
            .map(|(_, l)| {
                let rect = label::name_box(l, size);
                let bounds = Bounds::name(rect);
                fixed = fixed.with(bounds);
                (rect, bounds, Row::of(l, size))
            })
            .collect();
        Self { tracks, names, fixed }
    }

    fn clears(&self, arm: &Arm, edit: &Edit, pen: f64) -> bool {
        // Keep a white strip between the arm and unrelated track. Exact
        // crossings and ambiguous names are also checked on the finished map.
        let gap = 0.30 * pen;
        let segments: Vec<_> = arm
            .steps
            .iter()
            .enumerate()
            .flat_map(|(i, s)| {
                strokes(&edit.paths[i], [arm.nodes[s.parent], arm.nodes[i + 1]], label::HALF_LINE * pen).map(move |t| (i, t))
            })
            .collect();
        for (j, &(i, t)) in segments.iter().enumerate().filter(|(_, (i, _))| *i >= edit.pivot) {
            if self.tracks.iter().any(|&f| !t.clear(f, gap))
                || self.names.iter().any(|&(r, b, _)| t.crosses_name(r, b))
                || segments[..j].iter().any(|&(k, other)| k != i && !t.clear(other, gap))
            {
                return false;
            }
        }
        for (i, name) in edit.labels.iter().enumerate() {
            let (rect, b) = (name.rect, name.bounds);
            if self.names.iter().any(|&(f, bounds, ref other)| {
                let within_row = b.near(bounds, 2. * rect.half[1].max(f.half[1]));
                within_row && (rect.overlaps(f) || i >= edit.pivot && !rows::clear(&name.rows, other))
            }) || edit.labels[..i].iter().any(|other| b.near(other.bounds, 2. * label::PAD) && rect.overlaps(other.rect))
                || self.tracks.iter().chain(segments.iter().map(|(_, t)| t)).any(|&t| t.crosses_name(rect, b))
            {
                return false;
            }
        }
        true
    }
}

struct Search<'a> {
    net: &'a Network,
    graph: &'a Graph,
    options: &'a Options,
    ratio: f64,
    centre: Bounds,
    ends: Vec<(usize, Point)>,
    pitch: f64,
}

impl Search<'_> {
    fn terminal_cost(&self, arm: &Arm, map: &Map, paths: &Paths, pivot: usize) -> Option<f64> {
        let center = scale(add(self.centre.min, self.centre.max), 0.5);
        let mut order = 0.;
        for i in arm.tips() {
            let prior = self.ends.iter().find(|(n, _)| *n == arm.nodes[i])?.1;
            let tip = *paths[i - 1].last().unwrap();
            let nodes = arm.bearing_nodes(pivot, i);
            let real = nodes.map(|j| self.graph.nodes[j].at);
            let elbow = if pivot == 0 { map.stations[nodes[1]].at } else { paths[pivot][0] };
            let (cosine, same_side) = direction(real, [map.stations[nodes[0]].at, elbow, tip])?;
            let branch = self.graph.nodes[arm.nodes[arm.steps[pivot].parent]].at;
            if cosine < 0.5 - EPS
                || !same_side
                || !correct_side(super::delta(real[2], branch), super::delta(tip, paths[pivot][0]))
            {
                return None;
            }
            let d = super::delta(prior, center);
            let axis = usize::from((d[0] / self.ratio).abs() < d[1].abs());
            let sign = d[axis].signum();
            let boundary = if sign > 0. { self.centre.max[axis] } else { self.centre.min[axis] };
            if sign * (tip[axis] - center[axis]) < (sign * (boundary - center[axis])).min(d[axis].abs()) - EPS {
                return None;
            }
            order += 0.045 * shape::distance(tip, prior);
            for &(_, other) in self.ends.iter().filter(|(n, _)| !arm.nodes.contains(n)) {
                for k in 0..2 {
                    let a = prior[k] - other[k];
                    let b = tip[k] - other[k];
                    if a * b < 0. && a.abs() > 2. * self.pitch {
                        order += 0.025 * a.abs().min(b.abs());
                    }
                }
            }
        }
        Some(order)
    }

    fn choices(&self, arm: &Arm, map: &Map, scene: &Scene) -> Vec<Edit> {
        let original = arm.paths(map);
        let size = self.options.text_size;
        let rects: Vec<_> =
            arm.nodes.iter().map(|&i| label::name_box(map.labels.get(i).unwrap_or(&map.labels[arm.nodes[1]]), size)).collect();
        let extent = paths_bounds(&original).with(rects.iter().skip(1).fold(Bounds::default(), |b, &r| b.with(Bounds::name(r))));
        let fixed = scene.fixed;
        let full = fixed.with(extent);
        let cost = |b: Bounds| fixed.with(b).cost(self.ratio) + 0.16 * b.with(self.centre).cost(self.ratio);
        if (0..2).all(|k| extent.min[k] > full.min[k] + 2. * self.pitch && extent.max[k] < full.max[k] - 2. * self.pitch) {
            return vec![];
        }
        let baseline = cost(extent);
        let mut choices = Vec::new();
        let mut add = |paths: Paths, pivot, setting: Setting| {
            let bounds = paths_bounds(&paths);
            if cost(bounds) > baseline + EPS {
                return;
            }
            let Some(order) = self.terminal_cost(arm, map, &paths, pivot) else { return };
            for side in [-1., 1.] {
                let labels: Option<Vec<_>> = (1..arm.nodes.len())
                    .map(|i| {
                        let original = &map.labels[arm.nodes[i]];
                        if i <= pivot {
                            return Some(PlacedName::new(original.clone(), size));
                        }
                        let &[.., a, b] = paths[i - 1].as_slice() else { return None };
                        let before = dir(a, b);
                        let after = arm.children[i].first().map_or(before, |&j| dir(paths[j - 1][0], paths[j - 1][1]));
                        let horizontal = before % 4 == 0 || after % 4 == 0;
                        let side = if horizontal && setting == Setting::Alternate && (i - pivot) % 2 == 0 { -side } else { side };
                        let mut name = name_on_side(original, rects[i], b, before, after, side, size)?;
                        if horizontal && setting == Setting::Slanted {
                            name.angle = 35. * side;
                        }
                        Some(PlacedName::new(name, size))
                    })
                    .collect();
                let Some(labels) = labels else { continue };
                if labels
                    .iter()
                    .enumerate()
                    .skip(pivot)
                    .any(|(i, name)| labels[..i].iter().any(|other| !rows::clear(&name.rows, &other.rows)))
                {
                    continue;
                }
                let envelope = labels.iter().fold(bounds, |b, name| b.with(name.bounds));
                let score = cost(envelope) + order + setting.cost() * self.pitch;
                if score + 0.13 * self.pitch < baseline {
                    choices.push(Edit { score, pivot, slanted: setting == Setting::Slanted, paths: paths.clone(), labels });
                }
            }
        };
        for pivot in 0..arm.stem.min(arm.steps.len().saturating_sub(1).max(1)) {
            let after = dir(original[pivot][0], original[pivot][1]);
            let before = original
                .get(pivot.wrapping_sub(1))
                .map_or(after, |incoming| dir(incoming[incoming.len() - 2], incoming[incoming.len() - 1]));
            if pivot > 0 {
                for angle in [1, 7, 2, 6] {
                    let turn = (after + angle + 8 - before) % 8;
                    if !(3..=5).contains(&turn) {
                        let paths = rotated(&original, pivot, angle, 1.);
                        for setting in [Setting::Even, Setting::Alternate] {
                            add(paths.clone(), pivot, setting);
                        }
                    }
                }
            }
            if arm.steps.len() != arm.stem {
                continue;
            }
            let remaining = arm.stem - pivot;
            for turn in [0, 1, 7, 2, 6] {
                let heading = (if pivot == 0 { after } else { before } + turn) % 8;
                for pitch in [self.pitch * 0.93, self.pitch * 0.72, self.pitch * 0.55] {
                    let pitch = pitch.max(0.50 * map.pen_scale() + 0.07);
                    let lead = if pivot == 0 { 0.76 * self.pitch } else { 0. };
                    let straight = (heading, heading, remaining);
                    let horizontal = heading % 4 == 0;
                    let settings: &[_] = if horizontal {
                        &[Setting::Even, Setting::Alternate, Setting::Spread, Setting::Slanted]
                    } else {
                        &[Setting::Even]
                    };
                    for &setting in settings {
                        add(repack(&original, &rects, pivot, straight, (pitch, lead), setting), pivot, setting);
                    }
                    if pivot == 0 && turn != 0 {
                        for &setting in settings {
                            add(repack(&original, &rects, pivot, straight, (pitch, lead * 1.8), setting), pivot, setting);
                        }
                    }
                    if remaining > 3 && (turn == 1 || turn == 7) {
                        for split in [2, remaining / 2] {
                            let second = (heading + turn) % 8;
                            for setting in [Setting::Even, Setting::Alternate, Setting::Spread] {
                                add(
                                    repack(&original, &rects, pivot, (heading, second, split), (pitch, lead), setting),
                                    pivot,
                                    setting,
                                );
                            }
                        }
                    }
                }
            }
        }
        choices.sort_by(|a, b| a.slanted.cmp(&b.slanted).then(a.score.total_cmp(&b.score)));
        choices
    }

    fn try_arm(&self, arm: &Arm, map: &Map, base: &quality::Report, cap: usize) -> Option<(Map, quality::Report)> {
        let size = self.options.text_size;
        let scene = Scene::new(map, arm, self.graph, size);
        for edit in self.choices(arm, map, &scene).into_iter().filter(|e| scene.clears(arm, e, map.pen_scale())).take(6) {
            let mut next = map.clone();
            arm.apply(&edit, &mut next);
            let report = quality::measure_geometry(self.net, self.graph, &next, size);
            if report.hard_violations == 0
                && report.labelled == base.labelled
                && report.bends <= cap
                && report.score + 4. >= base.score
                && report.near_parallel <= (base.near_parallel * 1.10 + 0.8)
                && report.ring_error <= base.ring_error + EPS
                && report.side_switches <= base.side_switches + arm.nodes.len() / 2
                && report.short_bends <= base.short_bends + 2
            {
                return Some((next, report));
            }
        }
        None
    }
}

pub(crate) fn fit(net: &Network, graph: &Graph, options: &Options, best: &mut Candidate, old: &svg::PageDetails) -> bool {
    let base = &best.map;
    let n = base.stations.len();
    if n < MIN_STATIONS
        || !base.continuations.is_empty()
        || base.labels.len() != n
        || base.labels.iter().zip(&base.stations).any(|(l, s)| l.station != s.id)
    {
        return false;
    }
    let ratio = options.target_aspect_ratio.or(options.fold_aspect_ratio).unwrap_or(4. / 3.);
    let target = options.target_aspect_ratio;
    let mut arms = Arm::all(graph);
    if arms.is_empty() {
        return false;
    }
    let centre = Centre::from_graph(net, graph);
    let [min, max] = centre.bounds(base);
    let center = scale(add(min, max), 0.5);
    let reach = |a: &Arm| {
        a.tips()
            .map(|i| {
                let [x, y] = super::delta(base.stations[a.nodes[i]].at, center);
                (x / ratio).abs().max(y.abs())
            })
            .fold(0., f64::max)
    };
    arms.sort_by(|a, b| reach(b).total_cmp(&reach(a)));
    let mut lengths: Vec<_> = base
        .tracks
        .iter()
        .filter_map(|t| {
            let [a, b] = t.points.as_slice() else { return None };
            Some(shape::distance(*a, *b))
        })
        .collect();
    lengths.sort_by(f64::total_cmp);
    let Some(pitch) = quality::median(&lengths).filter(|&p| p > EPS) else { return false };
    arms.retain(|arm| {
        arm.steps
            .iter()
            .flat_map(|step| base.tracks[step.edge].points.array_windows())
            .map(|&[a, b]| shape::distance(a, b))
            .sum::<f64>()
            >= 3.5 * pitch
    });
    let ends = arms.iter().flat_map(|a| a.tips().map(|i| (a.nodes[i], base.stations[a.nodes[i]].at))).collect();
    let search = Search { net, graph, options, ratio, centre: Bounds { min, max }, ends, pitch };
    let mut result = base.clone();
    let mut report = best.report.clone();
    let cap = best.report.bends + base.lines.len() * 3 / 2;
    let mut extra = vec![0; base.lines.len()];
    let mut changed = vec![false; arms.len()];
    let size = options.text_size;
    let proportion = old.size[0] / old.size[1];
    if (0.86..=1.17).contains(&proportion) && quality::measure_empty(base, size) <= 0.32 {
        return false;
    }
    let mut best_fold = None;
    for pass in 0..2 {
        let mut touched = false;
        for (arm, changed) in arms.iter().zip(&mut changed).take(18) {
            if *changed {
                continue;
            }
            let allowance = 3usize.saturating_sub(extra[arm.line]).min(2);
            if let Some((map, next)) = search.try_arm(arm, &result, &best.report, (report.bends + allowance).min(cap)) {
                let added = next.bends.saturating_sub(report.bends);
                extra[arm.line] += added;
                *changed = true;
                result = map;
                report = next;
                touched = true;
            }
        }
        if !touched {
            break;
        }
        if let Some(page) = svg::compact_page_details(&result, size, target) {
            let fill = page.label_fill(target);
            if fill >= old.label_fill(target) * 1.035
                && old.walks.iter().all(|pair| page.walks.contains(pair))
                && best_fold
                    .as_ref()
                    .is_none_or(|(_, _, p): &(Map, quality::Report, svg::PageDetails)| fill > p.label_fill(target))
            {
                best_fold = Some((result.clone(), report.clone(), page));
            }
        }
        if pass == 0 && best_fold.is_none() && arms.len() < 3 {
            break;
        }
        if best_fold.is_some() {
            break;
        }
    }
    let Some((mut result, mut report, page)) = best_fold else { return false };
    if let Some(target) = target {
        result.aspect = Some(crate::model::AspectFit::new(target, svg::fitted_aspect(page.size, target)));
        result.paper_omissions = page.omissions(&result);
        report.paper = Some(centre.measure(&result, svg::page_size(page.size, Some(target))));
    }
    report.label_fill = page.label_fill(target);
    best.map = result;
    best.report = report;
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::{Edge, Node};

    #[test]
    fn a_fork_can_have_two_fixed_approaches_and_a_free_tail() {
        let nodes = (0..7)
            .map(|i| Node { station: Some(i), lines: if i < 2 { vec![0, 1] } else { vec![0] }, ..Node::default() })
            .collect();
        let edges = [[0, 2], [1, 2], [2, 3], [3, 4], [4, 5], [4, 6]].map(|ends| Edge { ends, lines: vec![0] }).to_vec();
        let arms = Arm::all(&Graph { nodes, edges, ..Graph::default() });
        assert_eq!(arms.len(), 1);
        assert_eq!(arms[0].nodes, [2, 3, 4, 5, 6]);
        assert_eq!(arms[0].tips().collect::<Vec<_>>(), [3, 4]);
    }

    #[test]
    fn an_eastbound_tail_cannot_turn_back_to_the_west() {
        let real = [[0., 0.], [2., -2.], [4., -6.]];
        let (cosine, side) = direction(real, [[0., 0.], [2., -2.], [1., -6.]]).unwrap();
        assert!(cosine >= 0.5);
        assert!(!side);
        let (cosine, side) = direction(real, [[0., 0.], [2., -2.], [5., -3.]]).unwrap();
        assert!(cosine >= 0.5 && side);
        let (cosine, _) = direction(real, [[0., 0.], [2., -2.], [3., 2.]]).unwrap();
        assert!(cosine < 0.5);
        assert!(correct_side([0.1, -1.], [-1., -1.]));
    }
}
