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

    fn protrudes(self, tip: Point, pitch: f64) -> bool {
        // One interval of margin plus half an interval of slack.
        (0..2).any(|k| tip[k] < self.min[k] - 1.5 * pitch || tip[k] > self.max[k] + 1.5 * pitch)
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
    reverse: bool,
}

struct Arm {
    line: usize,
    departure: usize,
    nodes: Vec<usize>,
    steps: Vec<Step>,
}

impl Arm {
    fn all(graph: &Graph) -> Vec<Self> {
        let edges: BTreeMap<_, _> = graph
            .edges
            .iter()
            .enumerate()
            .flat_map(|(edge, e)| {
                let [a, b] = e.ends;
                [([a, b], Step { edge, reverse: false }), ([b, a], Step { edge, reverse: true })]
            })
            .collect();
        super::paper::tails::Tails::branches(graph, 1)
            .into_iter()
            .filter_map(|nodes| {
                let steps: Vec<_> = nodes.array_windows().map(|pair| edges[pair]).collect();
                let line = graph.edges[steps[0].edge].lines[0];
                let mut departure = nodes[0];
                // A crossing pins the approach. Measure its bearing from the
                // preceding physical stop on this service.
                let mut previous = nodes[1];
                for _ in 0..graph.nodes.len() {
                    if graph.nodes[departure].station.is_some() {
                        return Some(Self { line, departure, nodes, steps });
                    }
                    let next = graph.edges.iter().find_map(|e| {
                        if !e.lines.contains(&line) || !e.ends.contains(&departure) {
                            return None;
                        }
                        e.ends.into_iter().find(|&n| n != departure && n != previous)
                    })?;
                    (previous, departure) = (departure, next);
                }
                None
            })
            .collect()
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

    fn tip(&self) -> usize {
        *self.nodes.last().unwrap()
    }

    fn bearing_nodes(&self, pivot: usize) -> [usize; 3] {
        [self.departure, if pivot == 0 { self.departure } else { self.nodes[pivot] }, self.tip()]
    }

    fn compressed(&self, map: &Map, size: f64, pitch: f64) -> Edit {
        let mut paths = self.paths(map);
        let mut at = paths[0][0];
        let mut labels = Vec::with_capacity(paths.len());
        for (&i, path) in self.nodes[1..].iter().zip(&mut paths) {
            let length = path_length(path);
            let origin = path[0];
            for point in &mut *path {
                *point = add(at, scale(super::delta(*point, origin), pitch / length));
            }
            at = *path.last().unwrap();
            let mut name = map.labels[i].clone();
            name.at = add(at, super::delta(name.at, map.stations[i].at));
            labels.push(PlacedName::new(name, size));
        }
        Edit { score: 0., pivot: 0, slanted: false, paths, labels }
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
    }
}

fn path_length(path: &[Point]) -> f64 {
    path.array_windows().map(|&[a, b]| shape::distance(a, b)).sum()
}

fn corners(paths: &Paths) -> usize {
    let directions = paths.iter().flat_map(|p| p.array_windows().map(|&[a, b]| dir(a, b)));
    directions.clone().zip(directions.skip(1)).filter(|(a, b)| a != b).count()
}

// Match adjacent straight rows across overlapping stretches. Use the
// wider requirement, so the longest name still has room on either row.
fn match_parallel(arms: &[Arm], map: &Map, pitch: f64, floors: &mut [f64]) {
    let runs: Vec<_> = arms
        .iter()
        .map(|arm| {
            let paths = arm.paths(map);
            let a = paths[0][0];
            let b = *paths.last()?.last()?;
            if corners(&paths) > 0 {
                return None;
            }
            let d = dir(a, b);
            let along = |p| super::dot(p, DIRS[d]);
            Some((d, super::dot(a, normal(DIRS[d])), along(a), along(b)))
        })
        .collect();
    for (i, &run) in runs.iter().enumerate() {
        let Some((dir, x, low, high)) = run else {
            continue;
        };
        for (j, &other) in runs[..i].iter().enumerate() {
            if let Some((d, y, a, b)) = other {
                if d == dir && (x - y).abs() <= 2. * pitch && a < high && b > low {
                    let needed = floors[i].max(floors[j]);
                    floors[i] = needed;
                    floors[j] = needed;
                }
            }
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
    let pitch = (pivot..paths.len()).fold(pitch, |pitch, i| {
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
        pitch.max(minimum + 0.12)
    });
    for (i, original) in paths.iter().enumerate().skip(pivot) {
        let heading = if i - pivot < split { first } else { last };
        let direction = DIRS[heading];
        let mut path = vec![at];
        if i == pivot && lead > EPS {
            let original_heading = dir(original[0], original[1]);
            if original_heading != heading {
                path.push(add(at, scale(DIRS[original_heading], lead)));
            }
        }
        let corner = *path.last().unwrap();
        let to = add(corner, scale(direction, pitch));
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
            .flat_map(|(i, _)| {
                strokes(&edit.paths[i], [arm.nodes[i], arm.nodes[i + 1]], label::HALF_LINE * pen).map(move |t| (i, t))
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
            }) || edit.labels[..i].iter().any(|other| rect.overlaps(other.rect) || !rows::clear(&name.rows, &other.rows))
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
        let mut order = 0.;
        let prior = self.ends.iter().find(|(n, _)| *n == arm.tip())?.1;
        let tip = *paths.last()?.last()?;
        let nodes = arm.bearing_nodes(pivot);
        let real = nodes.map(|j| self.graph.nodes[j].at);
        let elbow = if pivot == 0 { map.stations[nodes[1]].at } else { paths[pivot][0] };
        let (cosine, same_side) = direction(real, [map.stations[nodes[0]].at, elbow, tip])?;
        let branch = self.graph.nodes[arm.nodes[pivot]].at;
        if cosine < 0.5 - EPS || !same_side || !correct_side(super::delta(real[2], branch), super::delta(tip, paths[pivot][0])) {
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
        Some(order)
    }

    fn choices(&self, arm: &Arm, map: &Map, scene: &Scene) -> Vec<Edit> {
        let original = arm.paths(map);
        let size = self.options.text_size;
        let rects: Vec<_> =
            arm.nodes.iter().map(|&i| label::name_box(map.labels.get(i).unwrap_or(&map.labels[arm.nodes[1]]), size)).collect();
        let extent = paths_bounds(&original).with(rects.iter().skip(1).fold(Bounds::default(), |b, &r| b.with(Bounds::name(r))));
        let fixed = scene.fixed;

        let cost = |b: Bounds| fixed.with(b).cost(self.ratio) + 0.65 * b.with(self.centre).cost(self.ratio);
        let baseline = cost(extent);
        let mut choices = Vec::new();
        let limit = corners(&original) + 2;
        let mut add = |paths: Paths, pivot, setting: Setting| {
            let bounds = paths_bounds(&paths);
            if cost(bounds) > baseline + EPS || corners(&paths) > limit {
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
                        let after = paths.get(i).map_or(before, |p| dir(p[0], p[1]));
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
        for pivot in 0..arm.steps.len().saturating_sub(1).max(1) {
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
            let remaining = arm.steps.len() - pivot;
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

    fn tighten(&self, arm: &Arm, map: &Map, base: &quality::Report, floor: f64) -> Option<(Map, quality::Report)> {
        let size = self.options.text_size;
        let mean = arm.steps.iter().map(|s| path_length(&map.tracks[s.edge].points)).sum::<f64>() / arm.steps.len() as f64;
        if mean <= floor + EPS {
            return None;
        }
        let scene = Scene::new(map, arm, self.graph, size);
        let mut attempts = 0;
        let mut pitch = floor;
        for _ in 0..24 {
            if pitch >= mean - EPS || attempts >= 3 {
                break;
            }
            let mut edit = arm.compressed(map, size, pitch);
            for side in [0., 1., -1.] {
                if side != 0. {
                    for (i, l) in edit.labels.iter_mut().enumerate() {
                        let path = &edit.paths[i];
                        let at = *path.last()?;
                        let before = dir(path[path.len() - 2], at);
                        let after = edit.paths.get(i + 1).map_or(before, |p| dir(at, p[1]));
                        let name = &map.labels[arm.nodes[i + 1]];
                        if let Some(new) = name_on_side(name, label::name_box(name, size), at, before, after, side, size) {
                            *l = PlacedName::new(new, size);
                        }
                    }
                }
                if !scene.clears(arm, &edit, map.pen_scale()) {
                    continue;
                }
                let mut next = map.clone();
                arm.apply(&edit, &mut next);
                let report = quality::measure_geometry(self.net, self.graph, &next, size);
                if report.hard_violations == 0
                    && report.labelled == base.labelled
                    && report.bends <= base.bends
                    && report.short_bends <= base.short_bends
                    && report.near_parallel <= base.near_parallel + EPS
                    && report.ring_error <= base.ring_error + EPS
                {
                    return Some((next, report));
                }
                attempts += 1;
            }
            pitch *= 1.08;
        }
        None
    }

    fn try_arm(&self, arm: &Arm, map: &Map, base: &quality::Report, cap: usize) -> Option<(Map, quality::Report)> {
        let size = self.options.text_size;
        let scene = Scene::new(map, arm, self.graph, size);
        for edit in self.choices(arm, map, &scene).into_iter().filter(|e| scene.clears(arm, e, map.pen_scale())).take(6) {
            let mut next = map.clone();
            arm.apply(&edit, &mut next);
            next.folded_arms.push(arm.bearing_nodes(edit.pivot).map(|j| map.stations[j].id.clone()));
            let report = quality::measure_geometry(self.net, self.graph, &next, size);
            if report.hard_violations == 0
                && report.labelled == base.labelled
                && report.bends <= cap
                && report.score + if map.stations.len() < 200 { 0.85 } else { 4. } >= base.score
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

/// Give a free horizontal tail the length its names need to lie level.
/// Consecutive names use alternate sides, so each only has to clear the
/// next but one. Nothing beyond the tail moves.
pub(crate) fn lengthen(net: &Network, graph: &Graph, options: &Options, best: &Candidate) -> Option<Candidate> {
    let map = &best.map;
    let n = map.stations.len();
    if !options.label_scales.is_empty()
        || !graph.station_groups.is_empty()
        || !map.continuations.is_empty()
        || map.labels.len() != n
        || map.labels.iter().zip(&map.stations).any(|(l, s)| l.station != s.id)
    {
        return None;
    }
    let size = options.text_size;
    let mut next = best.clone();
    let mut changed = false;
    for arm in Arm::all(graph).into_iter().filter(|arm| arm.nodes[1..].iter().all(|&i| i < n)) {
        let paths = arm.paths(&best.map);
        let start = paths[0][0];
        let tip = best.map.stations[arm.tip()].at;
        let stops = &arm.nodes[1..];
        if corners(&paths) != 0
            || dir(start, tip) % 4 != 0
            || stops.iter().filter(|&&i| best.map.labels[i].angle != 0.).count() < 2
        {
            continue;
        }
        let half = |i: usize| {
            let label = &best.map.labels[i];
            crate::text::text_width(&label.text.join(" "), label.size(size)) / 2.
        };
        let space = best.map.labels[stops[0]].size(size);
        let needed = match stops {
            [a, b] => (half(*a) + half(*b) + space) / 2.,
            _ => stops.array_windows().map(|&[a, _, c]| (half(a) + half(c) + space) / 2.).fold(0., f64::max),
        };
        let pitch = length(super::delta(tip, start)) / stops.len() as f64;
        if needed <= pitch || needed > 2. * pitch {
            continue;
        }
        let edit = arm.compressed(&next.map, size, needed);
        arm.apply(&edit, &mut next.map);
        changed = true;
    }
    if !changed {
        return None;
    }
    next.report = quality::measure_geometry(net, graph, &next.map, size);
    Some(next)
}

pub(crate) fn fit(net: &Network, graph: &Graph, options: &Options, best: &mut Candidate, old: &svg::PageDetails) -> bool {
    let base = &best.map;
    let n = base.stations.len();
    if (options.target_aspect_ratio.is_some() && n < 200)
        || !options.label_scales.is_empty()
        || !graph.station_groups.is_empty()
        || !base.continuations.is_empty()
        || base.labels.len() != n
        || base.labels.iter().zip(&base.stations).any(|(l, s)| l.station != s.id)
    {
        return false;
    }
    let ratio = options.target_aspect_ratio.or(options.fold_aspect_ratio).unwrap_or(4. / 3.);
    let target = options.target_aspect_ratio;
    // A fold can increase the ink density by cutting off the long side of
    // a fitted page. Keep the paper fit as well as the gain in density.
    let fits = |page: &svg::PageDetails| {
        target.is_none_or(|ratio| {
            let error = |p: &svg::PageDetails| (svg::fitted_aspect(p.size, ratio) / ratio - 1.).abs();
            error(page) <= error(old).max(0.03)
        })
    };
    let mut arms = Arm::all(graph);
    if arms.is_empty() {
        return false;
    }
    let centre = Centre::from_graph(net, graph);
    let mut frame = Bounds::default();
    for (i, node) in graph.nodes.iter().enumerate() {
        if node.station.is_some() && node.lines.len() > 1 {
            frame = frame.point(base.stations[i].at);
        }
    }
    if !frame.min[0].is_finite() {
        let [min, max] = centre.bounds(base);
        frame = Bounds { min, max };
    }
    let mut outer = vec![false; graph.edges.len()];
    for s in arms.iter().flat_map(|a| &a.steps) {
        outer[s.edge] = true;
    }
    // Leave movable branches out of the reference pitch.
    let mut lengths: Vec<_> = base
        .tracks
        .iter()
        .enumerate()
        .filter_map(|(i, t)| {
            let [a, b] = t.points.as_slice() else {
                return None;
            };
            (!outer[i]).then(|| shape::distance(*a, *b))
        })
        .collect();
    lengths.sort_by(f64::total_cmp);
    let Some(pitch) = quality::median(&lengths).filter(|&p| p > EPS) else {
        return false;
    };
    let ends = arms.iter().map(|a| (a.tip(), base.stations[a.tip()].at)).collect();
    let mut search = Search { net, graph, options, ratio, centre: frame, ends, pitch };
    let mut result = base.clone();
    let mut report = best.report.clone();
    let size = options.text_size;
    let floor = (pitch * 0.5).max(0.5 * base.pen_scale() + 0.07);
    // Reserve room for the final type pass when a wide page still has
    // an enlarged pen. Leave the narrowest central slots available.
    let floor = if n >= 200 && base.pen_scale() > 1. && old.size[0] * 13. > 2600. * size * base.pen_scale() * svg::DEFAULT_SCALE {
        floor.max(0.80 * base.pen_scale())
    } else {
        floor
    };
    let mut compacted = false;
    if target.is_none() {
        let mut floors: Vec<_> = arms
            .iter()
            .map(|a| {
                let at = base.stations[a.tip()].at;
                let paths = a.paths(base);
                if corners(&paths) != 0 || dir(paths[0][0], at) % 4 != 0 {
                    return floor;
                }
                a.nodes[1..]
                    .array_windows()
                    .map(|&[a, b]| {
                        let [x, y] = [a, b].map(|i| label::name_box(&base.labels[i], size));
                        x.extent([1., 0.]) + y.extent([1., 0.]) + size * base.pen_scale()
                    })
                    .fold(floor, f64::max)
            })
            .collect();
        match_parallel(&arms, base, pitch, &mut floors);
        for (arm, &needed) in arms.iter().zip(&floors) {
            if let Some((next, r)) = search.tighten(arm, &result, &report, needed) {
                result = next;
                report = r;
                compacted = true;
            }
        }
    }
    let mut best_fold = None;
    if compacted && report.score + if n < 200 { 0.85 } else { 3. } < best.report.score {
        result = base.clone();
        report = best.report.clone();
        compacted = false;
        // On short lines the spacing score can be dominated by one row.
        // Try a gentler common reduction before giving up the entire page.
        if n < 200 {
            for arm in &arms {
                if let Some((next, r)) = search.tighten(arm, &result, &report, floor.max(0.80 * pitch)) {
                    if r.score + 0.85 >= best.report.score {
                        result = next;
                        report = r;
                        compacted = true;
                    }
                }
            }
        }
    }
    if compacted {
        if let Some(page) = svg::compact_page_details(&result, size, target) {
            if fits(&page)
                && page.label_fill(target) > old.label_fill(target)
                && old.walks.iter().all(|pair| page.walks.contains(pair))
            {
                best_fold = Some((result.clone(), report.clone(), page));
            }
        }
    }
    for (i, p) in &mut search.ends {
        *p = result.stations[*i].at;
    }
    arms.retain(|a| frame.protrudes(result.stations[a.tip()].at, pitch));
    let center = scale(add(frame.min, frame.max), 0.5);
    let reach = |a: &Arm| {
        let [x, y] = super::delta(result.stations[a.tip()].at, center);
        (x / ratio).abs().max(y.abs())
    };
    arms.sort_by(|a, b| reach(b).total_cmp(&reach(a)));
    let cap = best.report.bends + if n < 200 { 0 } else { base.lines.len() * 3 / 2 };
    let mut extra = vec![0; base.lines.len()];
    let mut changed = vec![false; arms.len()];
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
            if fits(&page)
                && fill >= old.label_fill(target) * 1.005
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
    // The small-network pass already balances a short terminal against
    // an immovable adjacent span. Do not reopen that disparity.
    if n <= 16 && report.spacing_worst > best.report.spacing_worst + EPS {
        return false;
    }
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
    fn stop_each_free_tail_at_the_first_fork() {
        let nodes = (0..7)
            .map(|i| Node { station: Some(i), lines: if i < 2 { vec![0, 1] } else { vec![0] }, ..Node::default() })
            .collect();
        let edges = [[0, 2], [1, 2], [2, 3], [3, 4], [4, 5], [4, 6]].map(|ends| Edge { ends, lines: vec![0] }).to_vec();
        let arms = Arm::all(&Graph { nodes, edges, ..Graph::default() });
        assert_eq!(arms.iter().map(|a| &a.nodes[..]).collect::<Vec<_>>(), [&[4, 5], &[4, 6]]);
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

    // Two lines join the corners of a square. The northbound tails
    // start with uneven pitches, and the core intervals are two cells.
    fn suburbs() -> (Network, Graph, Options, Candidate) {
        use crate::model::{Line, Station};
        let p = [[0., 0.], [2., 0.], [0., 2.], [2., 2.], [0., -4.], [0., -7.], [0., -11.], [2., -3.], [2., -8.], [2., -10.]];
        let path = |ids: &[usize]| ids.iter().map(usize::to_string).collect();
        let net = Network {
            stations: p
                .iter()
                .enumerate()
                .map(|(i, &[x, y])| Station {
                    id: i.to_string(),
                    name: format!("A{i}"),
                    lon: x * 0.01,
                    lat: -y * 0.01,
                    ..Station::default()
                })
                .collect(),
            lines: vec![
                Line { id: "a".into(), paths: vec![path(&[6, 5, 4, 0, 2, 3, 1, 7, 8, 9])], ..Line::default() },
                Line { id: "b".into(), paths: vec![path(&[0, 1])], ..Line::default() },
            ],
            ..Network::default()
        };
        let graph = crate::graph::build(&net).unwrap();
        let at: Vec<_> = graph.nodes.iter().map(|n| p[n.station.unwrap()]).collect();
        let paths = graph.edges.iter().map(|e| e.ends.map(|i| at[i]).to_vec()).collect();
        let options = Options::default();
        let best = Candidate::measure(&net, &graph, &crate::route::Routed { at, paths }, &options, &[]);
        assert_eq!(best.report.hard_violations, 0);
        (net, graph, options, best)
    }

    #[test]
    fn parallel_tails_share_half_the_core_pitch_without_moving_the_junctions() {
        let (net, g, opt, mut best) = suburbs();
        let old = svg::page_details(&best.map, opt.text_size, None);
        fit(&net, &g, &opt, &mut best, &old);
        let at = |id: usize| best.map.stations[g.node_of[id].unwrap()].at;
        assert_eq!(at(0), [0., 0.]);
        assert_eq!(at(1), [2., 0.]);
        for [a, b] in [[0, 4], [4, 5], [5, 6], [1, 7], [7, 8], [8, 9]] {
            assert!((shape::distance(at(a), at(b)) - 1.).abs() < 1e-5, "{a} {b} {:?} {:?} {}", at(a), at(b), best.report.score);
        }
        assert!(best.map.folded_arms.is_empty());
    }

    #[test]
    fn compressed_page_fits_every_name_at_a_larger_relative_size() {
        let (net, g, opt, mut best) = suburbs();
        let old = svg::page_details(&best.map, opt.text_size, None);
        fit(&net, &g, &opt, &mut best, &old);
        let page = svg::compact_page_details(&best.map, opt.text_size, None).unwrap();
        assert!(page.size[1] < old.size[1]);
        assert!(page.label_fill(None) > old.label_fill(None));
        assert_eq!(best.report.labelled, net.stations.len());
        assert_eq!(best.report.hard_violations, 0);
        assert_eq!(best.report.crowded_name_pairs, 0);
    }

    #[test]
    fn repacked_rows_use_the_widest_pair_for_every_interval() {
        let (_, g, opt, best) = suburbs();
        let paths = Arm::all(&g)[0].paths(&best.map);
        let mut rects = vec![label::name_box(&best.map.labels[0], opt.text_size); 4];
        rects[2].half[0] = 1.8;
        let row = repack(&paths, &rects, 0, (0, 0, 3), (1., 0.), Setting::Spread);
        let lengths: Vec<_> = row.iter().map(|p| shape::distance(p[0], p[1])).collect();
        assert!(lengths.iter().all(|&d| d > 2. && (d - lengths[0]).abs() < EPS));
    }

    #[test]
    fn fold_only_when_a_tip_still_overruns_the_padded_frame() {
        let frame = Bounds::new([0., 0.], [4., 6.]);
        assert!(!frame.protrudes([5., 4.], 1.));
        assert!(!frame.protrudes([-1.2, 5.], 1.));
        assert!(frame.protrudes([1., -2.], 1.));
        assert!(frame.protrudes([6., 3.], 1.));
    }

    #[test]
    fn tightening_stops_before_an_unrelated_track_or_neighbouring_name() {
        let (_, g, opt, best) = suburbs();
        let arm = &Arm::all(&g)[0];
        let mut scene = Scene::new(&best.map, arm, &g, opt.text_size);
        let mut edit = arm.compressed(&best.map, opt.text_size, 1.);
        assert!(scene.clears(arm, &edit, 1.));
        scene.tracks.extend(strokes(&[[-1., -1.5], [1., -1.5]], [100, 101], label::HALF_LINE));
        assert!(!scene.clears(arm, &edit, 1.));
        scene.tracks.pop();
        let copy = edit.labels[0].label.clone();
        edit.labels[1] = PlacedName::new(copy, opt.text_size);
        assert!(!scene.clears(arm, &edit, 1.));
    }

    #[test]
    fn after_cropping_retry_larger_type_on_the_fixed_tracks() {
        let (net, g, opt, mut best) = suburbs();
        let old = svg::page_details(&best.map, opt.text_size, None);
        let before = best.map.labels[0].size(opt.text_size);
        fit(&net, &g, &opt, &mut best, &old);
        let tracks: Vec<_> = best.map.tracks.iter().map(|t| t.points.clone()).collect();
        crate::space::compact::enlarge::after_tails(&net, &g, &opt, &mut best);
        assert!(best.map.labels.iter().all(|l| l.size(opt.text_size) > before));
        assert!(best.map.tracks.iter().zip(tracks).all(|(t, p)| t.points == p));
        assert_eq!(best.report.hard_violations, 0);
    }
    #[test]
    fn parallel_neighbours_share_a_limit_even_with_different_names() {
        let (_, g, _, best) = suburbs();
        let arms = Arm::all(&g);
        let mut floors = vec![1., 1.4];
        match_parallel(&arms, &best.map, 2., &mut floors);
        assert_eq!(floors, [1.4, 1.4]);
    }
    #[test]
    fn a_fold_has_at_most_two_new_corners() {
        let mut paths = vec![vec![[0., 0.], [1., 0.]], vec![[1., 0.], [1., 1.]], vec![[1., 1.], [2., 1.]]];
        assert!(corners(&paths) <= 2);
        paths.push(vec![[2., 1.], [2., 2.], [3., 2.]]);
        assert!(corners(&paths) > 2);
    }
}
