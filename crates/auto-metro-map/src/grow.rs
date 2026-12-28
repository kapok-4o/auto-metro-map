//! Add a service without moving an existing station or redrawing an old track.
//!
//! Search in map coordinates. Intersecting rays preserves fractional endpoints
//! and lets a whole straight run cross several tracks without a bend. Try the
//! cheapest courses first, including the cost of finding another home for an
//! obstructing name. Only commit a course once all its stops and names fit.

use crate::{
    label::text_width,
    model::{Anchor, Error, Label, Map, MapLine, MapStation, Mode, Options, Point, Track},
};
use std::{collections::BTreeMap, f64::consts::FRAC_1_SQRT_2};

/// A line to add to a finished map.
#[derive(Clone, Debug)]
pub struct NewLine {
    pub id: String,
    pub name: String,
    pub short: String,
    pub color: String,
    pub stops: Vec<Stop>,
}

/// A stop in a line being added.
#[derive(Clone, Debug)]
pub enum Stop {
    Existing(String),
    New { id: String, name: String },
}

/// The original names keep their indices in `map.labels`.
#[derive(Clone, Debug)]
pub struct Addition {
    pub map: Map,
    /// Station ids in original label order, excluding names of new stops.
    pub moved_labels: Vec<String>,
}

/// Add a line. Use [add_line_with_report] to also get the list of names moved.
pub fn add_line(map: &Map, line: &NewLine, options: &Options) -> Result<Map, Error> {
    Ok(add_line_with_report(map, line, options)?.map)
}

/// Keep the old station and track geometry. The extra lane runs alongside
/// an existing bundle so its centre line and lane order stay unchanged.
/// Names are moved only if a short detour cannot keep them in place.
/// The search is bounded and commits intervals in order. It can return
/// [Error::NoLayout] even when changing an earlier interval would work.
pub fn add_line_with_report(map: &Map, line: &NewLine, options: &Options) -> Result<Addition, Error> {
    if line.stops.len() < 2 {
        return Err(Error::Empty);
    }
    if map.lines.iter().any(|old| old.id == line.id) {
        return Err(Error::DuplicateId(line.id.clone()));
    }
    let mut indices = BTreeMap::new();
    for (i, s) in map.stations.iter().enumerate() {
        if indices.insert(&s.id, i).is_some() {
            return Err(Error::DuplicateId(s.id.clone()));
        }
    }
    let mut fixed = Vec::new();
    let mut new = std::collections::BTreeSet::new();
    let mut result = map.clone();
    let service = map.lines.len();
    for (i, stop) in line.stops.iter().enumerate() {
        match stop {
            Stop::Existing(id) => {
                let &index =
                    indices.get(id).ok_or_else(|| Error::UnknownStation { line: line.id.clone(), station: id.clone() })?;
                let station = &mut result.stations[index];
                if !station.lines.contains(&service) {
                    station.lines.push(service);
                }
                fixed.push((i, station.at));
            }
            Stop::New { id, .. } => {
                if indices.contains_key(id) || !new.insert(id) {
                    return Err(Error::DuplicateId(id.clone()));
                }
            }
        }
    }
    result.lines.push(MapLine {
        id: line.id.clone(),
        name: line.name.clone(),
        short: if line.short.is_empty() { line.id.clone() } else { line.short.clone() },
        color: line.color.clone(),
        mode: Mode::Metro,
    });
    let mut scene = Scene::new(map, &indices, options.text_size)?;
    let gap = spacing(map).max(1.1).max(scene.size * 2.);
    let last = line.stops.len() - 1;
    let center = scene.center();
    let bottom = scene
        .markers
        .iter()
        .map(|p| p[1])
        .chain(scene.tracks.iter().map(|t| t.area.max[1]))
        .chain(scene.signs.iter().map(|l| l.area.max[1]))
        .reduce(f64::max)
        .unwrap_or(-2. * gap);
    let mut incoming = None;
    let mut extend = |start: usize, end: usize, courses: Vec<Course>| {
        let stops = &line.stops[start..=end];
        let plan = scene.fit(&result, stops, courses, incoming).ok_or(Error::NoLayout)?;
        incoming = plan.tracks.last().and_then(|t| t.points.last_chunk::<2>()).map(|&[a, b]| sub(b, a));
        result.tracks.extend(plan.tracks);
        result.stations.extend(plan.stations);
        for (i, label) in plan.names {
            if let Some(slot) = result.labels.get_mut(i) {
                *slot = label;
            } else {
                result.labels.push(label);
            }
        }
        Ok::<_, Error>(())
    };
    if let Some(&(first, a)) = fixed.first() {
        if first > 0 {
            let away = fixed.get(1).map_or(center, |&(_, p)| p);
            extend(0, first, extensions(a, sub(a, away), gap * first as f64, true))?;
        }
        for &[(i, a), (j, b)] in fixed.array_windows() {
            extend(i, j, courses(a, b, j - i))?;
        }
        if let Some(&(i, b)) = fixed.last().filter(|(i, _)| *i < last) {
            let away = fixed.iter().rev().nth(1).map_or(center, |&(_, p)| p);
            let mut direction = sub(b, away);
            if fixed.len() == 1 && first > 0 {
                direction = if length(direction) < EPS { [-1., 0.] } else { scale(direction, -1.) };
            }
            extend(i, last, extensions(b, direction, gap * (last - i) as f64, false))?;
        }
    } else {
        let a = [center[0] - gap * last as f64 / 2., bottom + 2. * gap];
        extend(0, last, vec![Course::new(vec![a, add(a, [gap * last as f64, 0.])])])?;
    }
    let moved_labels = map
        .labels
        .iter()
        .zip(&result.labels)
        .filter(|(a, b)| a.at != b.at || a.angle != b.angle || a.anchor != b.anchor)
        .map(|(a, _)| a.station.clone())
        .collect();
    Ok(Addition { map: result, moved_labels })
}

const EPS: f64 = 1e-7;
const MARKER: f64 = 0.2;
const INK: f64 = 0.08;
const DIAG: f64 = FRAC_1_SQRT_2;
const DIR: [Point; 8] = [[1., 0.], [DIAG, DIAG], [0., 1.], [-DIAG, DIAG], [-1., 0.], [-DIAG, -DIAG], [0., -1.], [DIAG, -DIAG]];

fn add([x, y]: Point, [u, v]: Point) -> Point {
    [x + u, y + v]
}
fn sub([x, y]: Point, [u, v]: Point) -> Point {
    [x - u, y - v]
}
fn scale([x, y]: Point, k: f64) -> Point {
    [x * k, y * k]
}
fn dot([x, y]: Point, [u, v]: Point) -> f64 {
    x * u + y * v
}
fn normal([x, y]: Point) -> Point {
    [-y, x]
}
fn det(u: Point, v: Point) -> f64 {
    dot(normal(u), v)
}
fn length(v: Point) -> f64 {
    dot(v, v).sqrt()
}
fn distance(a: Point, b: Point) -> f64 {
    length(sub(a, b))
}
fn valid(p: Point) -> bool {
    p.into_iter().all(|x| x.abs() < 1e12)
}

#[derive(Clone, Copy)]
struct Area {
    min: Point,
    max: Point,
}
impl Area {
    fn new([x, y]: Point, [u, v]: Point, r: f64) -> Self {
        Self { min: [x.min(u) - r, y.min(v) - r], max: [x.max(u) + r, y.max(v) + r] }
    }
    fn intersects(self, b: Self) -> bool {
        self.min[0] <= b.max[0] && self.max[0] >= b.min[0] && self.min[1] <= b.max[1] && self.max[1] >= b.min[1]
    }
    fn contains(self, [x, y]: Point) -> bool {
        x >= self.min[0] && x <= self.max[0] && y >= self.min[1] && y <= self.max[1]
    }
}

#[derive(Clone, Copy)]
struct Stroke {
    a: Point,
    b: Point,
    axis: Point,
    len: f64,
    radius: f64,
    area: Area,
}
impl Stroke {
    fn new(a: Point, b: Point, radius: f64) -> Self {
        let v = sub(b, a);
        let len = length(v);
        Self { a, b, axis: scale(v, 1. / len.max(EPS)), len, radius, area: Area::new(a, b, radius) }
    }
    fn gap(self, p: Point) -> f64 {
        let t = dot(sub(p, self.a), self.axis).clamp(0., self.len);
        distance(add(self.a, scale(self.axis, t)), p)
    }
    fn ends_at(self, p: Point) -> bool {
        distance(p, self.a) < 1e-8 || distance(p, self.b) < 1e-8
    }
    fn parallel_overlap(self, other: Self) -> bool {
        let u = sub(other.a, self.a);
        let x = dot(u, self.axis);
        let y = dot(sub(other.b, self.a), self.axis);
        det(self.axis, u).abs() < self.radius + other.radius + EPS && x.min(y) < self.len - EPS && x.max(y) > EPS
    }
    // Distances along the two centre lines. Crossing at the end of a
    // segment is legal only at an actual common stop, never at an elbow.
    fn crossing(self, other: Self) -> Option<[f64; 2]> {
        let d = det(self.axis, other.axis);
        if d.abs() < EPS {
            return None;
        }
        let v = sub(other.a, self.a);
        let t = det(v, other.axis) / d;
        let s = det(v, self.axis) / d;
        (t >= -EPS && t <= self.len + EPS && s >= -EPS && s <= other.len + EPS).then_some([t, s])
    }
}

#[derive(Clone, Copy)]
struct Sign {
    owner: Point,
    center: Point,
    axis: Point,
    half: Point,
    area: Area,
    sight: Stroke,
}
impl Sign {
    fn new(owner: Point, label: &Label, size: f64) -> Self {
        let width = label.text.iter().map(|row| text_width(row, size)).fold(0., f64::max);
        let extra = label.text.len().saturating_sub(1) as f64 * 1.15 * size;
        let (sin, cos) = label.angle.to_radians().sin_cos();
        let axis = [cos, sin];
        let dx = match label.anchor {
            Anchor::Middle => 0.,
            Anchor::Start => width / 2.,
            Anchor::End => -width / 2.,
        };
        let center = add(label.at, add(scale(axis, dx), scale(normal(axis), extra / 2. - 0.3 * size)));
        Self::at(owner, center, axis, [width / 2., (extra + size) / 2.])
    }
    fn at(owner: Point, center: Point, axis: Point, half: Point) -> Self {
        let y = normal(axis);
        let v = sub(owner, center);
        let near = |u, w: f64| scale(u, dot(v, u).clamp(-w, w));
        let closest = add(center, add(near(axis, half[0]), near(y, half[1])));
        let sight = Stroke::new(owner, closest, 0.);
        let extent = add(scale(axis.map(f64::abs), half[0]), scale(y.map(f64::abs), half[1]));
        let area = Area::new(sub(center, extent), add(center, extent), sight.len.max(MARKER) + 0.02);
        Self { owner, center, axis, half, area, sight }
    }
    fn extent(self, u: Point) -> f64 {
        self.half[0] * dot(self.axis, u).abs() + self.half[1] * det(self.axis, u).abs()
    }
    fn overlaps(self, b: Self) -> bool {
        self.area.intersects(b.area)
            && [self.axis, normal(self.axis), b.axis, normal(b.axis)]
                .into_iter()
                .all(|u| dot(sub(b.center, self.center), u).abs() < self.extent(u) + b.extent(u) + 0.01)
    }
    fn hides(self, p: Point) -> bool {
        if !self.area.contains(p) {
            return false;
        }
        let v = sub(p, self.center);
        let dx = (dot(v, self.axis).abs() - self.half[0]).max(0.);
        let dy = (det(self.axis, v).abs() - self.half[1]).max(0.);
        dx * dx + dy * dy < (self.sight.len.max(MARKER) + 0.01).powi(2)
    }
    fn hits(self, s: Stroke) -> bool {
        if !self.area.intersects(s.area) {
            return false;
        }
        let v = sub(self.center, s.a);
        let ink = [self.axis, normal(self.axis), normal(s.axis)].into_iter().all(|u| {
            let end = dot(s.axis, u) * s.len;
            let x = dot(v, u);
            x.max(x - end) >= -self.extent(u) - s.radius - 0.005 && x.min(x - end) <= self.extent(u) + s.radius + 0.005
        });
        ink || (s.a != self.owner && s.b != self.owner && self.sight.crossing(s).is_some_and(|[d, _]| d > MARKER))
    }
}

// A ray from either end plus one free length describes every two-bend
// course. Sample that length both in cells (for neighbouring lanes) and
// as a fraction of the interval (for wider detours).
struct Course {
    path: Vec<Point>,
    score: f64,
    displaced: Vec<usize>,
}
impl Course {
    fn new(path: Vec<Point>) -> Self {
        let mut score = 0.;
        let mut previous = None;
        for &[a, b] in path.array_windows() {
            let v = sub(b, a);
            score += length(v);
            if let Some(u) = previous {
                score += turn(u, v);
            }
            previous = Some(v);
        }
        Self { path, score, displaced: Vec::new() }
    }
}

fn turn(u: Point, v: Point) -> f64 {
    let cos = dot(u, v) / (length(u) * length(v)).max(EPS);
    if cos > 1. - EPS {
        0.
    } else if cos > 0.5 {
        1.25
    } else if cos >= -EPS {
        2.1
    } else {
        f64::INFINITY
    }
}

fn elbows(a: Point, b: Point, mut offer: impl FnMut(Point)) {
    let delta = sub(b, a);
    for u in DIR {
        let side = det(u, delta);
        if side.abs() < 0.12 {
            continue;
        }
        let perp = scale(normal(u), side.signum());
        for v in [perp, add(u, perp)] {
            let t = det(delta, v) / det(u, v);
            if t >= 0.12 {
                offer(add(a, scale(u, t)))
            }
        }
    }
}

fn courses(a: Point, b: Point, parts: usize) -> Vec<Course> {
    let span = distance(a, b);
    if span < EPS {
        return Vec::new();
    }
    let mut result = Vec::new();
    let [dx, dy] = sub(b, a).map(f64::abs);
    if dx.min(dy) < 1e-9 || (dx - dy).abs() < 1e-9 {
        result.push(Course::new(vec![a, b]));
    }
    elbows(a, b, |p| result.push(Course::new(vec![a, p, b])));
    let limit = (span * 1.45 + 3.).max(parts as f64 * 1.6);
    for (start, end) in [(a, b), (b, a)] {
        for u in DIR {
            for t in [
                0.27,
                0.44,
                0.65,
                0.93,
                1.25,
                1.7,
                2.25,
                3.,
                4.,
                5.5,
                span * 0.2,
                span * 0.35,
                span * 0.5,
                span * 0.7,
                parts as f64 * 0.55,
            ] {
                let p = add(start, scale(u, t));
                if t + distance(p, end) > limit {
                    continue;
                }
                elbows(p, end, |q| {
                    let v = sub(q, p);
                    if dot(u, v) < -EPS || det(u, v).abs() < EPS || t + length(v) + distance(q, end) > limit {
                        return;
                    }
                    let path = if start == a { vec![a, p, q, b] } else { vec![a, q, p, b] };
                    result.push(Course::new(path));
                });
            }
        }
    }
    result
}

// When neither endpoint has a clear approach, search a local lattice.
// Only the intermediate bends are on it. The final elbow lands exactly on
// the station, even if it is a fraction of a cell off the lattice.
fn corridors(scene: &Scene, a: Point, b: Point, incoming: Option<Point>, pitch: f64) -> Vec<Course> {
    use std::{
        cmp::Reverse,
        collections::{BinaryHeap, HashMap},
    };
    let mut paths = Vec::new();
    let at = |x: i32, y: i32| add(a, [pitch * x as f64, pitch * y as f64]);
    // On the finer lattice the same journey needs more steps. Aim more
    // directly at the destination and charge less per step inside a name.
    let (weight, name_cost) = if pitch > 0.5 { (115., 260) } else { (157., 170) };
    let estimate = |p: Point| {
        let [x, y] = sub(b, p).map(f64::abs);
        ((x.max(y) + 0.414 * x.min(y)) * weight) as i64
    };
    let origin = (0_i32, 0_i32, 8_usize);
    let mut queue = BinaryHeap::from([Reverse((estimate(a), 0_i64, origin))]);
    let mut best = HashMap::from([(origin, (0_i64, origin))]);
    let mut tiles = HashMap::new();
    // Hash tables are only used for lookups. The queue orders ties by
    // coordinates and incoming heading, never by insertion or hash order.
    for _ in 0..7000 {
        let Some(Reverse((_, cost, key @ (x, y, dir)))) = queue.pop() else { break };
        if best.get(&key).is_none_or(|&(d, _)| d != cost) {
            continue;
        }
        let p = at(x, y);

        if distance(p, b) < 3.6 && key != origin {
            let mut tail = key;
            let mut prefix = vec![p];
            while let Some(&(_, parent)) = best.get(&tail) {
                if parent == origin {
                    break;
                }
                if parent.2 != tail.2 {
                    prefix.push(at(parent.0, parent.1));
                }
                tail = parent;
            }
            prefix.push(a);
            prefix.reverse();
            let mut finish = |q: Point| {
                let mut line = prefix.clone();
                if det(DIR[dir], sub(q, p)).abs() < EPS && dot(DIR[dir], sub(q, p)) > 0. {
                    line.pop();
                }
                if q != b {
                    line.push(q);
                }
                line.push(b);
                let mut c = Course::new(line);
                if scene.rate(&mut c, incoming) {
                    paths.push(c);
                }
            };
            let [dx, dy] = sub(p, b).map(f64::abs);
            if dx.min(dy) < 1e-9 || (dx - dy).abs() < 1e-9 {
                finish(b);
            }
            elbows(p, b, finish);
            if paths.len() >= 32 {
                break;
            }
        }
        // A small tile and one step of padding fit all eight outgoing
        // edges, including the stroke widths already in the scene.
        let tile = (x.div_euclid(6), y.div_euclid(6));
        let nearby = tiles.entry(tile).or_insert_with(|| {
            let center = at(tile.0 * 6 + 3, tile.1 * 6 + 3);
            let area = Area::new(center, center, 4. * pitch + MARKER + INK);
            Scene {
                size: scene.size,
                markers: scene.markers.iter().copied().filter(|&m| area.contains(m)).collect(),
                tracks: scene.tracks.iter().copied().filter(|t| area.intersects(t.area)).collect(),
                signs: scene.signs.iter().copied().filter(|l| area.intersects(l.area)).collect(),
            }
        });
        for (next, &axis) in DIR.iter().enumerate() {
            let u = DIR.get(dir).copied().or(incoming);
            let bend = u.map_or(0., |v| turn(v, axis));
            if !bend.is_finite() {
                continue;
            }
            let state = (x + axis[0].round() as i32, y + axis[1].round() as i32, next);
            let q = at(state.0, state.1);
            let s = Stroke::new(p, q, INK);
            let mut new_cost = cost + ((s.len + bend) * 100.).round() as i64;
            if best.get(&state).is_some_and(|&(old, _)| old <= new_cost) {
                continue;
            }
            if nearby.markers.iter().any(|&m| m != a && m != b && s.gap(m) <= MARKER + INK + EPS) {
                continue;
            }
            let blocked = nearby.tracks.iter().any(|&t| {
                if !s.area.intersects(t.area) {
                    return false;
                }
                if det(s.axis, t.axis).abs() < EPS {
                    return s.parallel_overlap(t);
                }
                if p == a && (t.a == a || t.b == a) {
                    return false;
                }
                if bend > 0. && t.gap(p) < t.radius + 0.04 {
                    return true;
                }
                if let Some([_, along]) = s.crossing(t) {
                    new_cost += 25;
                    return along.min(t.len - along) < INK + 0.04;
                }
                false
            });
            if blocked {
                continue;
            }
            new_cost += nearby.signs.iter().filter(|l| l.hits(s)).count() as i64 * name_cost;
            if best.get(&state).is_none_or(|&(old, _)| old > new_cost) {
                best.insert(state, (new_cost, key));
                queue.push(Reverse((new_cost.saturating_add(estimate(q)), new_cost, state)));
            }
        }
    }
    paths
}

// With both approaches fixed, a long middle run can still clear a dense
// district without turning at every obstacle.
fn detours(a: Point, b: Point, parts: usize) -> Vec<Course> {
    let mut result = Vec::new();
    let span = distance(a, b);
    let limit = (span * 1.6 + 5.).max(parts as f64 * 1.8);
    for u in DIR {
        for v in DIR {
            for h in [0.55, 1.2, 2.4, 4., span * 0.25] {
                let p = add(a, scale(u, h));
                for k in [0.55, 1.2, 2.4, 4., span * 0.25] {
                    let q = add(b, scale(v, k));
                    if h + k + distance(p, q) > limit {
                        continue;
                    }
                    elbows(p, q, |r| {
                        let x = sub(r, p);
                        let y = sub(r, q);
                        if dot(u, x) < -EPS || dot(v, y) < -EPS || det(u, x).abs() < EPS || det(v, y).abs() < EPS {
                            return;
                        }
                        if h + k + length(x) + length(y) <= limit {
                            result.push(Course::new(vec![a, p, r, q, b]));
                        }
                    });
                }
            }
        }
    }
    result
}

fn extensions(a: Point, away: Point, span: f64, reverse: bool) -> Vec<Course> {
    let mut result = Vec::new();
    for u in DIR {
        let b = add(a, scale(u, span));
        let mut path = if reverse { Course::new(vec![b, a]) } else { Course::new(vec![a, b]) };
        path.score += 6. * (1. - dot(away, u) / length(away).max(EPS));
        result.push(path);
    }
    result
}

struct Plan {
    tracks: Vec<Track>,
    stations: Vec<MapStation>,
    names: Vec<(usize, Label)>,
}

impl Plan {
    fn unevenness(&self) -> f64 {
        let lengths = self.tracks.iter().map(|t| t.points.array_windows().map(|&[a, b]| distance(a, b)).sum::<f64>());
        let mean = lengths.clone().sum::<f64>() / self.tracks.len() as f64;
        lengths.map(|d| (1. - d / mean).abs()).fold(0., f64::max) * 2.
    }
}

#[derive(Clone)]
struct Scene {
    markers: Vec<Point>,
    tracks: Vec<Stroke>,
    signs: Vec<Sign>,
    size: f64,
}
impl Scene {
    fn new(map: &Map, indices: &BTreeMap<&String, usize>, size: f64) -> Result<Self, Error> {
        let size = if size.is_finite() && size > EPS { size } else { 0.3 };
        if size > 1e6 || map.stations.iter().any(|s| !valid(s.at)) {
            return Err(Error::NoLayout);
        }
        let mut tracks = Vec::new();
        for track in &map.tracks {
            if !track.points.iter().copied().all(valid) {
                return Err(Error::NoLayout);
            }
            let radius = INK * track.lines.len().max(1) as f64;
            for &[a, b] in track.points.array_windows() {
                if distance(a, b) > EPS {
                    tracks.push(Stroke::new(a, b, radius));
                }
            }
        }
        let mut signs = Vec::new();
        for l in &map.labels {
            if !valid(l.at) || !l.angle.is_finite() {
                return Err(Error::NoLayout);
            }
            let owner = indices.get(&l.station).map_or(l.at, |&i| map.stations[i].at);
            let sign = Sign::new(owner, l, size);
            if !valid(sign.center) || !valid(sign.half) {
                return Err(Error::NoLayout);
            }
            signs.push(sign);
        }
        Ok(Self { markers: map.stations.iter().map(|s| s.at).collect(), tracks, signs, size })
    }

    fn center(&self) -> Point {
        let sum = self.markers.iter().copied().fold([0.; 2], add);
        scale(sum, 1. / self.markers.len().max(1) as f64)
    }

    fn rate(&self, c: &mut Course, incoming: Option<Point>) -> bool {
        let path = &c.path;
        let start = path[0];
        let end = path[path.len() - 1];
        if let Some(v) = incoming {
            let departure = sub(path[1], start);
            c.score += turn(v, departure);
            // Keep the same lateral offset on consecutive shared hops.
            // The approach vector points *towards* the station, so its
            // cross product has the opposite sign on the same side.
            let axis = sub(end, start);
            if det(axis, v) * det(axis, departure) > EPS && self.tracks.iter().any(|t| t.ends_at(start) && t.ends_at(end)) {
                c.score += 3.;
            }
        }
        if !c.score.is_finite() {
            return false;
        }
        for (i, &[a, b]) in path.array_windows().enumerate() {
            let s = Stroke::new(a, b, INK);
            if s.len < EPS || !valid(a) || !valid(b) {
                return false;
            }
            let area = Area::new(a, b, INK + MARKER + EPS);
            if self.markers.iter().any(|&m| area.contains(m) && m != start && m != end && s.gap(m) <= MARKER + INK + EPS) {
                return false;
            }
            for t in self.tracks.iter().filter(|t| s.area.intersects(t.area)) {
                if det(s.axis, t.axis).abs() < EPS {
                    if s.parallel_overlap(*t) {
                        return false;
                    }
                } else if let Some([d, e]) = s.crossing(*t) {
                    if (a == start && t.ends_at(a)) || (b == end && t.ends_at(b)) {
                        continue;
                    }
                    if d.min(s.len - d) < t.radius + 0.04 || e.min(t.len - e) < INK + 0.04 {
                        return false;
                    }
                    c.score += 0.25;
                }
            }
            for &[p, q] in path[..i].array_windows() {
                let earlier = Stroke::new(p, q, INK);
                if s.crossing(earlier).is_some() || (det(s.axis, earlier.axis).abs() < EPS && s.parallel_overlap(earlier)) {
                    return false;
                }
            }
            for (j, sign) in self.signs.iter().enumerate() {
                if sign.hits(s) && !c.displaced.contains(&j) {
                    c.displaced.push(j);
                    c.score += 4.5;
                }
            }
        }
        true
    }

    fn fit(&mut self, map: &Map, stops: &[Stop], mut paths: Vec<Course>, incoming: Option<Point>) -> Option<Plan> {
        let (a, b) = (*paths.first()?.path.first()?, *paths.first()?.path.last()?);
        // A full junction cannot take a ninth ray without moving an old
        // lane. Detect it before searching the surrounding neighbourhood.
        for (stop, p) in [(&stops[0], a), (&stops[stops.len() - 1], b)] {
            if matches!(stop, Stop::Existing(_))
                && DIR.iter().all(|&v| {
                    self.tracks
                        .iter()
                        .any(|t| t.ends_at(p) && det(v, t.axis).abs() < EPS && dot(v, sub(t.a, p)).max(dot(v, sub(t.b, p))) > EPS)
                })
            {
                return None;
            }
        }
        // A clear, straight hop is optimal and is common when attaching a
        // service to many fixed stops. Avoid scoring every possible detour.
        if paths.first().is_some_and(|c| c.path.len() == 2) && stops.iter().all(|s| matches!(s, Stop::Existing(_))) {
            let mut direct = paths.remove(0);
            if self.rate(&mut direct, incoming)
                && direct.displaced.is_empty()
                && incoming.is_none_or(|v| turn(v, sub(b, a)) == 0.)
            {
                let mut trial = self.clone();
                if let Some(plan) = trial.layout(map, stops, &direct, false) {
                    *self = trial;
                    return Some(plan);
                }
            }
            paths.push(Course::new(direct.path));
        }
        paths.retain_mut(|c| self.rate(c, incoming));
        let mut best = None;
        let mut limit = f64::INFINITY;
        let mut retry = Vec::new();
        for round in 0..4 {
            paths.sort_by(|a, b| a.score.total_cmp(&b.score));
            paths.dedup_by(|a, b| a.path == b.path);
            for c in paths.iter().take(48) {
                if c.score >= limit {
                    break;
                }
                let mut trial = self.clone();
                if let Some(plan) = trial.layout(map, stops, c, false) {
                    let score = c.score + plan.unevenness();
                    if score < limit {
                        limit = score;
                        best = Some((trial, plan));
                    }
                }
            }
            // A marker or its text can need more space than a clear
            // centre line. Defer these changes until ordinary routes fail.
            if best.is_none() && stops.iter().any(|s| matches!(s, Stop::New { .. })) {
                retry.extend(paths.drain(..).take(8));
            }
            // A second search may save several labels with one more turn.
            // Reserve the lattice for places without a viable simple course.
            if best
                .as_ref()
                .is_some_and(|(_, plan)| round > 0 || plan.names.iter().filter(|(i, _)| *i < map.labels.len()).count() < 2)
            {
                break;
            }
            if round == 0 {
                paths = detours(a, b, stops.len() - 1);
                paths.retain_mut(|c| self.rate(c, incoming));
            } else if round == 1 {
                paths = corridors(self, a, b, incoming, 0.57);
            } else if round == 2 {
                paths = corridors(self, a, b, incoming, 0.39);
            }
        }
        if best.is_none() {
            retry.sort_by(|a, b| a.score.total_cmp(&b.score));
            for c in retry {
                let mut trial = self.clone();
                if let Some(plan) = trial.layout(map, stops, &c, true) {
                    *self = trial;
                    return Some(plan);
                }
            }
        }
        let (trial, plan) = best?;
        *self = trial;
        Some(plan)
    }

    fn refit(&mut self, map: &Map, displaced: &[usize], names: &mut Vec<(usize, Label)>) -> Option<()> {
        for (k, &i) in displaced.iter().enumerate() {
            let mut label = map.labels.get(i)?.clone();
            let at = self.signs[i].owner;
            if !map.stations.iter().any(|s| s.id == label.station) {
                return None;
            }
            self.signs[i] = self.place(at, &mut label, &displaced[k..])?;
            names.push((i, label));
        }
        Some(())
    }

    fn layout(&mut self, map: &Map, stops: &[Stop], c: &Course, defer_old: bool) -> Option<Plan> {
        let path = &c.path;
        let first_track = self.tracks.len();
        let first_marker = self.markers.len();
        self.tracks.extend(path.array_windows().map(|&[a, b]| Stroke::new(a, b, INK)));
        let mut names = Vec::new();
        let mut old = if defer_old {
            std::mem::take(&mut self.signs)
        } else {
            self.refit(map, &c.displaced, &mut names)?;
            Vec::new()
        };
        let mut lengths = vec![0.];
        let mut total = 0.;
        for s in &self.tracks[first_track..] {
            total += s.len;
            lengths.push(total);
        }
        let last = stops.len() - 1;
        let step = total / last as f64;
        let mut cuts = Vec::new();
        let mut stations = Vec::new();
        let service = map.lines.len().checked_sub(1)?;
        for (i, stop) in stops.iter().enumerate() {
            let target = step * i as f64;
            let Stop::New { id, name } = stop else {
                cuts.push((target, if i == 0 { path[0] } else { *path.last()? }));
                continue;
            };
            let mut label = Label { station: id.clone(), text: vec![name.clone()], ..Label::default() };
            let samples = if i == 0 || i == last { 0 } else { 12 };
            let (cut, at, sign) = (0..=samples).find_map(|k| {
                let shift = ((k + 1) / 2) as f64 * if k % 2 == 0 { 1. } else { -1. };
                let cut = target + shift * (step * 0.075).min(0.24);
                let j = lengths[1..].partition_point(|&d| d < cut).min(path.len() - 2);
                let s = self.tracks[first_track + j];
                let at = if i == last { *path.last()? } else { add(s.a, scale(s.axis, cut - lengths[j])) };
                if !valid(at)
                    || self.markers.iter().any(|&m| distance(m, at) < 0.46)
                    || self.tracks[..first_track].iter().any(|t| t.gap(at) <= MARKER + t.radius + EPS)
                    || self.signs.iter().any(|l| l.hides(at))
                {
                    return None;
                }
                let sign = if name.trim().is_empty() { None } else { Some(self.place(at, &mut label, &[])?) };
                Some((cut, at, sign))
            })?;
            cuts.push((cut, at));
            stations.push(MapStation { id: id.clone(), at, lines: vec![service] });
            self.markers.push(at);
            if let Some(sign) = sign {
                names.push((old.len() + self.signs.len(), label));
                self.signs.push(sign);
            }
        }
        if defer_old {
            let mut displaced = c.displaced.clone();
            for (i, l) in old.iter().enumerate() {
                if !displaced.contains(&i)
                    && (self.markers[first_marker..].iter().any(|&m| l.hides(m))
                        || self.signs.iter().any(|&other| l.overlaps(other)))
                {
                    displaced.push(i);
                }
            }
            old.append(&mut self.signs);
            self.signs = old;
            self.refit(map, &displaced, &mut names)?;
        }
        let mut tracks = Vec::new();
        for &[(from, a), (to, b)] in cuts.array_windows() {
            let mut points = vec![a];
            for (p, &d) in path.iter().zip(&lengths).skip(1).take(path.len() - 2) {
                if d > from + 1e-10 && d < to - 1e-10 {
                    points.push(*p);
                }
            }
            points.push(b);
            for &[p, q] in points.array_windows() {
                let s = Stroke::new(p, q, INK);
                if self.markers.iter().any(|&m| m != a && m != b && s.gap(m) <= MARKER + INK + EPS) {
                    return None;
                }
            }
            tracks.push(Track { points, lines: vec![service] });
        }
        Some(Plan { tracks, stations, names })
    }

    // Limit expensive rotated-box tests to objects within reach of the
    // longest row. Slide the baseline along each edge before moving it away.
    fn place(&self, p: Point, label: &mut Label, skip: &[usize]) -> Option<Sign> {
        let width = label.text.iter().map(|row| text_width(row, self.size)).fold(0., f64::max);
        let extra = label.text.len().saturating_sub(1) as f64 * 1.15 * self.size;
        let [w, h] = [width / 2., (extra + self.size) / 2.];
        let area = Area::new(p, p, width + 2. * h + 1.5);
        let tracks: Vec<_> = self.tracks.iter().filter(|s| area.intersects(s.area)).collect();
        let markers: Vec<_> = self.markers.iter().copied().filter(|&m| m != p && area.contains(m)).collect();
        let signs: Vec<_> = self.signs.iter().enumerate().filter(|(i, l)| area.intersects(l.area) && !skip.contains(i)).collect();
        for gap in [0.23, 0.27, 0.36, 0.5, 0.62] {
            for (axis, angle) in [(DIR[0], 0.), (DIR[7], -45.), (DIR[1], 45.)] {
                for t in [0., -0.5, 0.5, 1., -1., 0.75, -0.75, 0.25, -0.25] {
                    for side in [1., -1.] {
                        for (x, y, anchor) in [
                            (side * (w + gap), t * h, if side > 0. { Anchor::Start } else { Anchor::End }),
                            (t * w, side * (h + gap), Anchor::Middle),
                        ] {
                            let center = add(p, add(scale(axis, x), scale(normal(axis), y)));
                            let sign = Sign::at(p, center, axis, [w, h]);
                            if tracks.iter().any(|s| sign.hits(**s))
                                || markers.iter().any(|&m| sign.hides(m))
                                || signs.iter().any(|(_, other)| sign.overlaps(**other))
                            {
                                continue;
                            }
                            let shift = if anchor == Anchor::Middle { 0. } else { -side * w };
                            label.at = add(center, add(scale(axis, shift), scale(normal(axis), 0.3 * self.size - extra / 2.)));
                            label.anchor = anchor;
                            label.angle = angle;
                            return Some(sign);
                        }
                    }
                }
            }
        }
        None
    }
}

fn spacing(map: &Map) -> f64 {
    let mut lengths: Vec<f64> = map
        .tracks
        .iter()
        .map(|track| track.points.windows(2).map(|pair| distance(pair[0], pair[1])).sum::<f64>())
        .filter(|length| length.is_finite() && *length > EPS)
        .collect();
    lengths.sort_by(f64::total_cmp);
    lengths.get(lengths.len() / 2).copied().unwrap_or(1.0).clamp(0.5, 4.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{graph, lay_out, quality, Network};
    use std::time::{Duration, Instant};

    fn regular_map() -> Map {
        Map {
            name: "Test".into(),
            attribution: "Test data".into(),
            lines: vec![MapLine {
                id: "old".into(),
                name: "Old".into(),
                short: "O".into(),
                color: "#111111".into(),
                mode: Mode::Metro,
            }],
            stations: vec![
                MapStation { id: "a".into(), at: [0.0, 0.0], lines: vec![0] },
                MapStation { id: "b".into(), at: [4.0, 0.0], lines: vec![0] },
                MapStation { id: "block".into(), at: [2.0, 0.0], lines: vec![] },
            ],
            tracks: vec![Track { points: vec![[0.0, 0.0], [4.0, 0.0]], lines: vec![0] }],
            labels: vec![Label {
                station: "a".into(),
                text: vec!["Old A".into()],
                at: [0.3, 0.2],
                angle: 0.0,
                anchor: Anchor::Start,
            }],
            ..Map::default()
        }
    }

    fn new_line() -> NewLine {
        NewLine {
            id: "new".into(),
            name: "New Line".into(),
            short: "N".into(),
            color: "#222222".into(),
            stops: vec![
                Stop::Existing("a".into()),
                Stop::New { id: "n1".into(), name: "New One".into() },
                Stop::New { id: "n2".into(), name: "New Two".into() },
                Stop::Existing("b".into()),
            ],
        }
    }

    #[test]
    fn adds_a_parallel_line_without_mutating_old_content() {
        let map = regular_map();
        let old_lines = serde_json::to_vec(&map.lines).unwrap();
        let old_tracks = serde_json::to_vec(&map.tracks).unwrap();
        let old_labels = serde_json::to_vec(&map.labels).unwrap();
        let grown = add_line(&map, &new_line(), &Options::default()).unwrap();

        assert_eq!(serde_json::to_vec(&map.lines).unwrap(), old_lines);
        assert_eq!(serde_json::to_vec(&map.tracks).unwrap(), old_tracks);
        assert_eq!(serde_json::to_vec(&map.labels).unwrap(), old_labels);
        let mut expected_stations = map.stations.clone();
        expected_stations[0].lines.push(1);
        expected_stations[1].lines.push(1);
        assert_eq!(serde_json::to_vec(&grown.stations[..3]).unwrap(), serde_json::to_vec(&expected_stations).unwrap());
        assert_eq!(grown.lines.len(), 2);
        assert_eq!(grown.stations.len(), 5);
        assert_eq!(grown.tracks.len(), 4);
        assert!(grown.stations[0].lines.contains(&1));
        assert!(grown.stations[1].lines.contains(&1));
        assert!(!grown.stations[2].lines.contains(&1));
        assert!(grown.labels.iter().any(|label| label.station == "n1"));
        assert!(grown.labels.iter().any(|label| label.station == "n2"));

        for track in &grown.tracks[1..] {
            for pair in track.points.windows(2) {
                assert!(octilinear(pair[0], pair[1]));
            }
            assert!(!track.points.windows(2).any(|new_segment| {
                map.tracks.iter().any(|old_track| {
                    old_track.points.windows(2).any(|old_segment| {
                        let a = Stroke::new(new_segment[0], new_segment[1], INK);
                        let b = Stroke::new(old_segment[0], old_segment[1], INK);
                        det(a.axis, b.axis).abs() < EPS && a.parallel_overlap(b)
                    })
                })
            }));
            assert!(!track
                .points
                .windows(2)
                .any(|segment| Stroke::new(segment[0], segment[1], INK).gap([2., 0.]) <= MARKER + INK));
        }
    }

    #[test]
    fn snaps_off_grid_stations_without_moving_them() {
        let mut map = regular_map();
        map.stations[0].at = [0.23, 0.41];
        map.stations[1].at = [4.37, 0.41];
        map.tracks[0].points = vec![[0.23, 0.41], [4.37, 0.41]];
        let grown = add_line(&map, &new_line(), &Options::default()).unwrap();
        assert_eq!(grown.stations[0].at, [0.23, 0.41]);
        assert_eq!(grown.stations[1].at, [4.37, 0.41]);
        for track in &grown.tracks[1..] {
            assert!(track.points.windows(2).all(|pair| octilinear(pair[0], pair[1])));
        }
    }

    #[test]
    fn extends_at_both_ends_and_can_start_without_old_stops() {
        let map = regular_map();
        let prefix = NewLine {
            stops: vec![
                Stop::New { id: "prefix".into(), name: "Prefix".into() },
                Stop::Existing("a".into()),
                Stop::Existing("b".into()),
            ],
            ..new_line()
        };
        let grown = add_line(&map, &prefix, &Options::default()).unwrap();
        assert_eq!(grown.stations.last().map(|station| station.id.as_str()), Some("prefix"));
        assert_eq!(grown.tracks.len(), map.tracks.len() + 2);

        let suffix = NewLine {
            id: "suffix".into(),
            stops: vec![
                Stop::Existing("a".into()),
                Stop::Existing("b".into()),
                Stop::New { id: "suffix-stop".into(), name: "Suffix".into() },
            ],
            ..new_line()
        };
        let grown = add_line(&map, &suffix, &Options::default()).unwrap();
        assert!(grown.stations.iter().any(|station| station.id == "suffix-stop"));
        assert_eq!(grown.tracks.len(), map.tracks.len() + 2);

        let all_new = NewLine {
            id: "new-only".into(),
            stops: vec![
                Stop::New { id: "free-a".into(), name: "Free A".into() },
                Stop::New { id: "free-b".into(), name: "Free B".into() },
            ],
            ..new_line()
        };
        let grown = add_line(&map, &all_new, &Options::default()).unwrap();
        assert!(grown.stations.iter().any(|station| station.id == "free-a"));
        assert!(grown.stations.iter().any(|station| station.id == "free-b"));
        assert_eq!(grown.tracks.len(), map.tracks.len() + 1);

        let one_old = NewLine {
            id: "one-old".into(),
            stops: vec![
                Stop::New { id: "before".into(), name: "Before".into() },
                Stop::Existing("a".into()),
                Stop::New { id: "after".into(), name: "After".into() },
            ],
            ..new_line()
        };
        let grown = add_line(&map, &one_old, &Options::default()).unwrap();
        assert_ne!(
            grown.stations.iter().find(|station| station.id == "before").map(|station| station.at),
            grown.stations.iter().find(|station| station.id == "after").map(|station| station.at)
        );
    }

    fn fixed_line(ids: &[&str]) -> NewLine {
        NewLine { stops: ids.iter().map(|id| Stop::Existing((*id).into())).collect(), ..new_line() }
    }

    #[test]
    fn holds_the_same_side_along_a_shared_run() {
        let mut map = regular_map();
        map.labels.clear();
        map.stations[2].at = [8., 0.];
        // Store the second piece backwards. Its stored orientation must not
        // change which side of the bundle carries the new service.
        map.tracks.push(Track { points: vec![[8., 0.], [4., 0.]], lines: vec![0] });
        let line = fixed_line(&["a", "b", "block"]);
        let result = add_line(&map, &line, &Options::default()).unwrap();
        let offset = result.tracks[2].points[1][1];
        assert!((2. * INK..=0.25).contains(&offset.abs()));
        assert!((offset - result.tracks[3].points[1][1]).abs() < EPS);
        assert_eq!(
            serde_json::to_vec(&result).unwrap(),
            serde_json::to_vec(&add_line(&map, &line, &Options::default()).unwrap()).unwrap()
        );
    }

    #[test]
    fn takes_a_short_detour_but_reports_an_unavoidable_move() {
        let mut map = regular_map();
        map.tracks.clear();
        map.stations.truncate(2);
        map.stations[1].at = [8., 0.];
        map.labels[0] = Label { station: "a".into(), text: vec!["Oak".into()], at: [0.32, 0.09], ..Label::default() };
        let line = fixed_line(&["a", "b"]);
        let detour = add_line_with_report(&map, &line, &Options::default()).unwrap();
        assert!(detour.moved_labels.is_empty());
        assert!(detour.map.tracks[0].points.len() > 2);
        // Close every other exit. The text can still be placed alongside
        // the sole open ray without covering any of the seven old tracks.
        for &v in &DIR[1..] {
            map.tracks.push(Track { points: vec![[0.; 2], scale(v, 0.3)], lines: vec![0] });
        }
        let shifted = add_line_with_report(&map, &line, &Options::default()).unwrap();
        assert_eq!(shifted.moved_labels, ["a"]);
        assert_eq!(shifted.map.labels[0].text, map.labels[0].text);
        let sign = Sign::new([0.; 2], &shifted.map.labels[0], 0.3);
        assert!(shifted.map.tracks.iter().all(|t| !sign.hits(Stroke::new(t.points[0], t.points[1], INK))));
    }

    #[test]
    fn keeps_new_stops_clear_of_a_straight_crossing() {
        let mut map = regular_map();
        map.stations.truncate(2);
        map.labels.clear();
        map.tracks[0].points = vec![[2., -2.], [2., 2.]];
        let mut line = new_line();
        line.stops.remove(2);
        let grown = add_line(&map, &line, &Options::default()).unwrap();
        let [x, y] = grown.stations[2].at;
        assert!(y.abs() < EPS && (x - 2.).abs() > MARKER + INK);
        assert!(grown.tracks[1..].iter().all(|t| t.points.len() == 2));
    }

    #[test]
    fn a_clear_track_can_still_need_room_for_a_marker() {
        let mut map = regular_map();
        map.stations[1].at = [1.2, 0.];
        map.stations[2].at = [0.6, 0.7];
        map.labels[0] = Label {
            station: "block".into(),
            text: vec!["Bay".into()],
            at: [0.6, 0.39],
            anchor: Anchor::Middle,
            ..Label::default()
        };
        map.tracks.clear();
        let indices = map.stations.iter().enumerate().map(|(i, s)| (&s.id, i)).collect();
        let mut scene = Scene::new(&map, &indices, 0.3).unwrap();
        let mut path = Course::new(vec![[0.; 2], [1.2, 0.]]);
        assert!(scene.rate(&mut path, None) && path.displaced.is_empty());
        let mut line = new_line();
        line.stops.remove(2);
        assert!(scene.clone().layout(&map, &line.stops, &path, false).is_none());
        let plan = scene.layout(&map, &line.stops, &path, true).unwrap();
        assert_eq!(plan.stations[0].at, [0.6, 0.]);
        assert!(plan.names.iter().any(|(i, l)| *i == 0 && l.at != map.labels[0].at));
    }

    #[test]
    fn rejects_nonfinite_geometry_and_repeated_stops() {
        let mut map = regular_map();
        let bad = fixed_line(&["a", "a"]);
        assert!(matches!(add_line(&map, &bad, &Options::default()), Err(Error::NoLayout)));
        map.labels[0].angle = f64::NAN;
        assert!(matches!(add_line(&map, &new_line(), &Options::default()), Err(Error::NoLayout)));
        map.labels.clear();
        map.tracks[0].points[1] = [f64::INFINITY, 0.];
        assert!(matches!(add_line(&map, &new_line(), &Options::default()), Err(Error::NoLayout)));
    }

    #[test]
    fn rejects_bad_stops_without_panicking() {
        let map = regular_map();
        let line = NewLine {
            stops: vec![Stop::Existing("missing".into()), Stop::New { id: "n".into(), name: String::new() }],
            ..new_line()
        };
        assert!(matches!(
            add_line(&map, &line, &Options::default()),
            Err(Error::UnknownStation { line, station }) if line == "new" && station == "missing"
        ));
        let line =
            NewLine { stops: vec![Stop::Existing("a".into()), Stop::New { id: "a".into(), name: String::new() }], ..new_line() };
        assert!(matches!(add_line(&map, &line, &Options::default()), Err(Error::DuplicateId(id)) if id == "a"));
    }

    #[test]
    fn grows_a_twenty_by_twenty_grid_quickly() {
        let mut map = Map { name: "Grid".into(), ..Map::default() };
        for y in 0..20 {
            for x in 0..20 {
                map.stations.push(MapStation { id: format!("{x}-{y}"), at: [x as f64, y as f64], lines: vec![] });
            }
        }
        for y in 0..20 {
            for x in 0..19 {
                let a = [x as f64, y as f64];
                let b = [(x + 1) as f64, y as f64];
                map.tracks.push(Track { points: vec![a, b], lines: vec![] });
            }
        }
        for x in 0..20 {
            for y in 0..19 {
                let a = [x as f64, y as f64];
                let b = [x as f64, (y + 1) as f64];
                map.tracks.push(Track { points: vec![a, b], lines: vec![] });
            }
        }
        let line = NewLine {
            id: "diagonal".into(),
            name: "Diagonal".into(),
            short: "D".into(),
            color: "#333333".into(),
            stops: (0..20).map(|i| Stop::Existing(format!("{i}-{i}"))).collect(),
        };
        let start = Instant::now();
        let grown = add_line(&map, &line, &Options::default()).unwrap();
        let elapsed = start.elapsed();
        println!(
            "20x20: old_stations={}, old_tracks={}, new_stops=20, new_tracks=19, grow={elapsed:?}",
            map.stations.len(),
            map.tracks.len()
        );
        assert!(elapsed < Duration::from_millis(if cfg!(debug_assertions) { 250 } else { 50 }), "20 by 20 grow took {elapsed:?}");
        assert_eq!(grown.tracks.len(), map.tracks.len() + 19);
        assert!(grown.tracks[map.tracks.len()..]
            .iter()
            .all(|track| track.points.windows(2).all(|pair| octilinear(pair[0], pair[1]))));
    }

    // Allocate the 19 hops in proportion to the drawn distances between
    // fixed stops. An extension has a single fixed stop and 19 new ones.
    fn route(map: &Map, ids: &str) -> NewLine {
        let anchors: Vec<_> = ids.split_whitespace().map(|id| map.stations.iter().find(|s| s.id == id).unwrap()).collect();
        let mut intervals = vec![1; anchors.len() - 1];
        for _ in anchors.len()..20 {
            let longest = (0..intervals.len()).max_by(|&i, &j| {
                let space = |k: usize| distance(anchors[k].at, anchors[k + 1].at) / intervals[k] as f64;
                space(i).total_cmp(&space(j))
            });
            if let Some(i) = longest {
                intervals[i] += 1;
            }
        }
        let mut stops = vec![Stop::Existing(anchors[0].id.clone())];
        let new_stop = |n| Stop::New { id: format!("extra-{n}"), name: format!("Park {n}") };
        for (count, station) in intervals.into_iter().zip(&anchors[1..]) {
            for _ in 1..count {
                stops.push(new_stop(stops.len()));
            }
            stops.push(Stop::Existing(station.id.clone()));
        }
        while stops.len() < 20 {
            stops.push(new_stop(stops.len()));
        }
        NewLine { stops, ..new_line() }
    }

    fn canvas(map: &Map) -> [f64; 4] {
        let image = crate::svg::render(map, &crate::svg::Theme::default());
        let bounds = image.split_once(r#"viewBox=""#).unwrap().1.split('"').next().unwrap();
        bounds.split_whitespace().map(|s| s.parse().unwrap()).collect::<Vec<_>>().try_into().unwrap()
    }

    fn check(city: &str, kind: &str, network: &Network, map: &Map, line: &NewLine) -> bool {
        let start = Instant::now();
        let result = add_line_with_report(map, line, &Options::default());
        let elapsed = start.elapsed();
        let Ok(Addition { map: grown, moved_labels }) = result else {
            eprintln!("{city} {kind} failed after {elapsed:?}");
            return false;
        };
        if kind == "extend" {
            let [x, y, w, h] = canvas(map);
            let [u, v, width, height] = canvas(&grown);
            assert!(u < x || v < y || u + width > x + w || v + height > y + h, "{city} extension did not expand the canvas");
        }
        let new_stations = grown.stations.len() - map.stations.len();
        let added = &grown.tracks[map.tracks.len()..];
        let mut from = 0;
        for (i, stop) in line.stops.iter().enumerate() {
            let id = match stop {
                Stop::Existing(id) => id,
                Stop::New { id, name } => {
                    assert!(grown.labels.iter().any(|l| l.station == *id && l.text.join(" ") == *name));
                    id
                }
            };
            let station = grown.stations.iter().find(|s| s.id == *id).unwrap();
            assert!(station.lines.contains(&map.lines.len()));
            if i > 0 {
                assert_eq!(added[i - 1].points.last(), Some(&station.at));
            }
            if i < added.len() {
                assert_eq!(added[i].points.first(), Some(&station.at));
            }
            if i > 0 && (matches!(stop, Stop::Existing(_)) || i == added.len()) {
                // Each sample may slide by at most 45% of one interval.
                // Check cumulative distances, even if a hop spans a bend.
                let lengths = added[from..i].iter().map(|t| t.points.array_windows().map(|&[a, b]| distance(a, b)).sum::<f64>());
                let mean = lengths.clone().sum::<f64>() / (i - from) as f64;
                let mut position = 0.;
                for (k, d) in lengths.enumerate() {
                    position += d;
                    assert!((position - mean * (k + 1) as f64).abs() <= mean * 0.45 + EPS, "{city} spacing");
                }
                from = i;
            }
        }
        assert_eq!(new_stations, line.stops.iter().filter(|s| matches!(s, Stop::New { .. })).count());
        let changed: Vec<_> = map
            .labels
            .iter()
            .zip(&grown.labels)
            .filter_map(|(old, new)| {
                assert_eq!((&old.station, &old.text), (&new.station, &new.text));
                (serde_json::to_vec(old).unwrap() != serde_json::to_vec(new).unwrap()).then_some(old.station.clone())
            })
            .collect();
        assert_eq!(moved_labels, changed);
        for t in &grown.tracks[map.tracks.len()..] {
            for &[_, bend, _] in t.points.array_windows() {
                for old in &map.tracks {
                    assert!(
                        old.points.array_windows().all(|&[p, q]| Stroke::new(p, q, INK).gap(bend) > EPS),
                        "{city} turn at crossing"
                    );
                }
            }
        }
        assert_eq!(grown.lines.len(), map.lines.len() + 1);
        assert_eq!(grown.tracks.len(), map.tracks.len() + line.stops.len() - 1);
        assert_eq!(grown.labels.len(), map.labels.len() + new_stations);
        assert_eq!(serde_json::to_vec(&grown.tracks[..map.tracks.len()]).unwrap(), serde_json::to_vec(&map.tracks).unwrap());
        for (old, now) in map.stations.iter().zip(&grown.stations) {
            assert_eq!((old.id.as_str(), old.at), (now.id.as_str(), now.at));
        }
        // New stations have no geographic coordinates. Supply the new
        // service and ids for marker/label ownership, but retain the original
        // graph: geographic crossing and bearing scores do not apply to it.
        let graph = graph::build(network).unwrap();
        let mut expected = network.clone();
        let path = line
            .stops
            .iter()
            .map(|stop| match stop {
                Stop::Existing(id) => id.clone(),
                Stop::New { id, name } => {
                    expected.stations.push(crate::model::Station { id: id.clone(), name: name.clone(), ..Default::default() });
                    id.clone()
                }
            })
            .collect();
        expected.lines.push(crate::model::Line { id: line.id.clone(), paths: vec![path], ..Default::default() });
        let r = quality::measure_network(&expected, &graph, &grown);
        let headings: Vec<_> =
            grown.tracks[map.tracks.len()..].iter().flat_map(|t| t.points.array_windows().map(|&[a, b]| sub(b, a))).collect();
        let bends = headings.array_windows().filter(|&&[a, b]| turn(a, b) > 0.).count();
        let hits = [
            r.station_hits,
            r.track_overlaps,
            r.label_track_overlaps,
            r.label_marker_overlaps,
            r.label_label_overlaps,
            r.ambiguous_labels,
            r.off_axis_segments,
            r.acute_angles,
        ];
        println!(
            "{city} {kind} bends={bends} hits={hits:?} moved={} ms={:.3}",
            moved_labels.len(),
            elapsed.as_secs_f64() * 1000.
        );
        if !cfg!(debug_assertions) && line.stops.len() == 20 {
            assert!(elapsed < Duration::from_millis(50), "{city} {kind} took {elapsed:?}");
        }
        hits == [0; 8]
    }

    #[test]
    fn checks_all_real_examples() {
        let mut ok = true;
        // Original ids near west, centre and east, then along the northern
        // rim, then a degree-one terminus. Targets were taken relative to
        // median longitude and latitude, at the 80th percentile of radii.
        for (city, center, arc, end) in [
            ("berlin", "s52 s39 s15", "s52 s170 s27 s13", "s26"),
            ("chengdu", "s338 s16 s84", "s338 s183 s318 s258", "a365"),
            ("guangzhou", "s325 s351 s86", "s327 s218 s239 s253", "s246"),
            ("london", "a282 s69 a344", "s54 s157 s171 s211", "a292"),
            ("paris", "s179 s114 s199", "s181 s323 s149 s74", "s105"),
            ("tokyo", "s63 s17 s7", "s63 a195 a215 s42", "s181"),
            ("vienna", "s64 s11 s57", "s1 s94 s99 s40", "s62"),
        ] {
            let source = match std::fs::read_to_string(format!("../../examples/{city}.json")) {
                Ok(source) => source,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => panic!("could not read {city}: {e}"),
            };
            let network: Network = serde_json::from_str(&source).unwrap();
            let map = lay_out(&network, &Options::default()).unwrap();
            if city == "paris" {
                // All eight rays at the nearest central station are occupied.
                // Entering it would require moving an existing lane.
                assert!(matches!(add_line(&map, &route(&map, "s179 s57 s199"), &Options::default()), Err(Error::NoLayout)));
            }
            let neighbours: std::collections::BTreeSet<_> = network
                .lines
                .iter()
                .flat_map(|l| &l.paths)
                .flat_map(|p| p.array_windows())
                .filter_map(|[a, b]| {
                    if a == end {
                        Some(b)
                    } else if b == end {
                        Some(a)
                    } else {
                        None
                    }
                })
                .collect();
            assert_eq!(neighbours.len(), 1, "{city} extension must start at a terminus");
            for (kind, ids) in [("cross", center), ("rim", arc), ("extend", end)] {
                ok &= check(city, kind, &network, &map, &route(&map, ids));
            }
            // Retain the original regression, including the London failure.
            let picks: Vec<_> = map.stations.iter().step_by((map.stations.len() / 4).max(1)).take(4).collect();
            if picks.len() < 2 {
                continue;
            }
            let line = NewLine {
                id: format!("grow-{city}"),
                name: format!("{city} test"),
                short: "G".into(),
                color: "#555555".into(),
                stops: picks
                    .iter()
                    .enumerate()
                    .map(|(index, station)| {
                        if index % 2 == 1 {
                            Stop::New { id: format!("{city}-new-{index}"), name: format!("{city} new {index}") }
                        } else {
                            Stop::Existing(station.id.clone())
                        }
                    })
                    .chain(std::iter::once(Stop::Existing(picks.last().unwrap().id.clone())))
                    .collect(),
            };
            ok &= check(city, "original", &network, &map, &line);
        }
        assert!(ok);
    }

    fn octilinear(a: Point, b: Point) -> bool {
        let dx = (a[0] - b[0]).abs();
        let dy = (a[1] - b[1]).abs();
        (dx > EPS || dy > EPS) && (dx <= EPS || dy <= EPS || (dx - dy).abs() < 1e-6)
    }
}
