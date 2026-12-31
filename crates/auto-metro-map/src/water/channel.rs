//! Route through the ordered, oriented intersections of the geographic
//! centre line with track. The grid and all its obstacles are shared by
//! the channels, and are never part of the foreground map.
use super::*;
use std::{cmp::Reverse, collections::BinaryHeap};

const BLOCKED: i32 = i32::MAX;
pub(super) const DIRECTIONS: [[i32; 2]; 8] = [[1, 0], [1, 1], [0, 1], [-1, 1], [-1, 0], [-1, -1], [0, -1], [1, -1]];

pub(super) struct Router {
    step: f64,
    mesh: Option<Mesh>,
    previous: Vec<Reach>,
}

#[derive(Clone, Copy)]
pub(super) struct Gate {
    pub(super) code: i32,
    at: Point,
}

pub(super) fn gates(frame: &Frame, source: &[Point]) -> Vec<Gate> {
    let mut hits = Vec::new();
    for (index, edge) in frame.graph.edges.iter().enumerate() {
        let [a, b] = edge.ends.map(|i| frame.graph.nodes[i].at);
        let v = sub(b, a);
        let mut prev = cross(v, sub(source[0], a));
        for (i, &[c, d]) in source.array_windows().enumerate() {
            let next = cross(v, sub(d, a));
            if (prev > 0.) != (next > 0.) {
                let t = prev / (prev - next);
                let p = add(c, mul(sub(d, c), t));
                let k = dot(sub(p, a), v) / norm2(v);
                if (0.0..1.0).contains(&k) {
                    let code = (index as i32 + 1) * if next > prev { 1 } else { -1 };
                    let track = &frame.map.tracks[index].points;
                    let mut left = length(track) * k;
                    let mut at = track[0];
                    for &[x, y] in track.array_windows() {
                        let len = distance(x, y);
                        at = add(x, mul(sub(y, x), (left / len.max(1e-10)).min(1.)));
                        left -= len;
                        if left <= 0. {
                            break;
                        }
                    }
                    hits.push((i as f64 + t, Gate { code, at }));
                }
            }
            prev = next;
        }
    }
    hits.sort_by(|a, b| a.0.total_cmp(&b.0));
    hits.into_iter().map(|(_, g)| g).collect()
}

// Interpolate the displacement of the closest station on each bank.
// Beyond the last stations the median edge scale controls extrapolation.
fn guide(frame: &Frame, source: &[Point]) -> Vec<Point> {
    let mut out = Vec::new();
    for &[a, b] in source.array_windows() {
        let v = sub(b, a);
        let mut banks = [(f64::INFINITY, 0); 2];
        for (i, n) in frame.graph.nodes.iter().enumerate() {
            if n.station.is_none() {
                continue;
            }
            let side = usize::from(cross(v, sub(n.at, a)) > 0.);
            let d = norm2(sub(n.at, nearest(n.at, a, b)));
            if d < banks[side].0 {
                banks[side] = (d, i);
            }
        }
        let n = (distance(a, b) / 900.).ceil().clamp(1., 64.) as usize;
        for j in 0..=n {
            let p = add(a, mul(v, j as f64 / n as f64));
            let mut sum = [0.; 2];
            let mut total = 0.;
            for (d, i) in banks {
                if !d.is_finite() {
                    continue;
                }
                let offset = sub(p, frame.graph.nodes[i].at);
                let w = 1. / (norm2(offset) + 400_000.);
                sum = add(sum, mul(add(frame.at[i], mul(offset, frame.scale)), w));
                total += w;
            }
            let at = mul(sum, 1. / total);
            if out.last().is_none_or(|&q| distance(q, at) > 0.55) || p == *source.last().unwrap() {
                out.push(at);
            }
        }
    }
    out
}

struct Mesh {
    origin: Point,
    stride: usize,
    rows: usize,
    step: f64,
    moves: Vec<[i32; 8]>,
    delta: [isize; 8],
    costs: Vec<[u32; 8]>,
    parents: Vec<[u16; 8]>,
    touched: Vec<usize>,
}

impl Mesh {
    fn build(frame: &Frame, step: f64) -> Option<Self> {
        let mut lo = frame.at[0];
        let mut hi = lo;
        for &p in &frame.at {
            for k in 0..2 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        let origin = sub(lo, [6.137, 6.243]);
        let [stride, rows] = sub(hi, origin).map(|x| ((x + 6.) / step).ceil() as usize);
        let n = stride.checked_mul(rows)?;
        if n > 1_500_000 {
            return None;
        }
        let mut mesh = Self {
            origin,
            stride,
            rows,
            step,
            moves: vec![[0; 8]; n],
            delta: DIRECTIONS.map(|[x, y]| x as isize + y as isize * stride as isize),
            costs: vec![[u32::MAX; 8]; n],
            parents: vec![[0; 8]; n],
            touched: Vec::new(),
        };
        for (i, moves) in mesh.moves.iter_mut().enumerate() {
            if i < stride || i >= n - stride || i % stride == 0 || i % stride == stride - 1 {
                *moves = [BLOCKED; 8];
            }
        }
        for (i, t) in frame.map.tracks.iter().enumerate() {
            for &[a, b] in t.points.array_windows() {
                mesh.fence(a, b, i as i32 + 1);
            }
        }
        for &p in &frame.at {
            mesh.fence(p, p, 0);
        }
        Some(mesh)
    }

    fn point(&self, i: usize) -> Point {
        add(self.origin, mul([(i % self.stride) as f64, (i / self.stride) as f64], self.step))
    }

    fn cell(&self, p: Point) -> [usize; 2] {
        let [x, y] = mul(sub(p, self.origin), 1. / self.step);
        [x.round().clamp(1., (self.stride - 2) as f64) as usize, y.round().clamp(1., (self.rows - 2) as f64) as usize]
    }

    // Each grid move is free, blocked or crosses one signed track.
    // Parallel separation is tested only where the projections overlap.
    fn fence(&mut self, a: Point, b: Point, code: i32) {
        let [x, y] = self.cell(a);
        let [u, v] = self.cell(b);
        let r = 1 + (0.25 / self.step).ceil() as usize;
        let axis = sub(b, a);
        for j in y.min(v).saturating_sub(r).max(1)..=(y.max(v) + r).min(self.rows - 2) {
            for i in x.min(u).saturating_sub(r).max(1)..=(x.max(u) + r).min(self.stride - 2) {
                let k = j * self.stride + i;
                let c = self.point(k);
                for d in 0..4 {
                    let h = k.wrapping_add_signed(self.delta[d]);
                    let e = self.point(h);
                    let dir = sub(e, c);
                    let mark = if code == 0 {
                        if norm2(sub(a, nearest(a, c, e))) >= 0.21 * 0.21 {
                            continue;
                        }
                        BLOCKED
                    } else if cross(axis, dir).abs() < 1e-8 {
                        let [s, t] = [c, e].map(|p| dot(sub(p, a), axis));
                        if s.min(t) >= norm2(axis)
                            || s.max(t) <= 0.
                            || crate::math::square(cross(axis, sub(c, a))) >= 0.0625 * norm2(axis)
                        {
                            continue;
                        }
                        BLOCKED
                    } else {
                        let [s, t] = [c, e].map(|p| cross(axis, sub(p, a)));
                        if (s > 0.) == (t > 0.) || (cross(dir, sub(a, c)) > 0.) == (cross(dir, sub(b, c)) > 0.) {
                            continue;
                        }
                        if t > s {
                            code
                        } else {
                            -code
                        }
                    };
                    let mark = if self.moves[k][d] != 0 || self.moves[h][d + 4] != 0 { BLOCKED } else { mark };
                    self.moves[k][d] = mark;
                    self.moves[h][d + 4] = if mark == BLOCKED { BLOCKED } else { -mark };
                }
            }
        }
    }
}

struct Path {
    cost: u32,
    points: Vec<Point>,
    end: usize,
    dir: usize,
}

impl Mesh {
    // Carry the cheapest approaches to each crossing into the next
    // search. Direction is part of the state so a bend is paid only once.
    fn route(&mut self, line: &[Point], hits: &[Gate], weight: f64) -> Option<Vec<Point>> {
        let ends = [line[0], *line.last()?].map(|p| {
            let [x, y] = self.cell(p);
            self.point(y * self.stride + x)
        });
        let mut paths = Vec::new();
        let [x, y] = self.cell(ends[0]);
        let r = (2.5 / self.step).ceil() as usize;
        for j in y.saturating_sub(r).max(1)..=(y + r).min(self.rows - 2) {
            for i in x.saturating_sub(r).max(1)..=(x + r).min(self.stride - 2) {
                let k = j * self.stride + i;
                let p = self.point(k);
                paths.push(Path { cost: (norm2(sub(p, ends[0])) * 350.) as u32, points: vec![p], end: k, dir: 8 });
            }
        }
        let mut heap = BinaryHeap::new();
        let mut field = vec![(16. * self.step * 10.) as u16; self.moves.len()];
        let pad = (4. / self.step).ceil() as usize;
        for &p in line {
            let [x, y] = self.cell(p);
            for j in y.saturating_sub(pad)..=(y + pad).min(self.rows - 1) {
                for i in x.saturating_sub(pad)..=(x + pad).min(self.stride - 1) {
                    let h = j * self.stride + i;
                    field[h] = field[h].min((norm2(sub(self.point(h), p)) * self.step * 10.) as u16);
                }
            }
        }
        let goal = Gate { code: 0, at: ends[1] };
        for gate in hits.iter().chain([&goal]) {
            for k in self.touched.drain(..) {
                self.costs[k] = [u32::MAX; 8];
            }
            heap.clear();
            let target = gate.at;
            let heuristic = |p| (distance(p, target) * weight) as u32;
            for (i, path) in paths.iter().enumerate() {
                let k = path.end;
                let start = if path.dir == 8 { 0..8 } else { path.dir..path.dir + 1 };
                for d in start {
                    if path.cost < self.costs[k][d] {
                        self.touched.push(k);
                        self.costs[k][d] = path.cost;
                        self.parents[k][d] = 8 + i as u16;
                        heap.push(Reverse((path.cost + heuristic(self.point(k)), path.cost, k, d)));
                    }
                }
            }
            let mut finish = Vec::new();
            let mut best = u32::MAX;
            let mut visits = 0;
            while let Some(Reverse((score, cost, k, d))) = heap.pop() {
                if score > best.saturating_add(if weight == 110. { 650 } else { 270 }) || visits > 40000 {
                    break;
                }
                if cost > self.costs[k][d] {
                    continue;
                }
                visits += 1;
                if gate.code == 0 {
                    let dist = norm2(sub(self.point(k), target));
                    if dist <= 6.25 {
                        let total = cost + (dist * 350.) as u32;
                        if total < best {
                            best = total;
                            finish.clear();
                            finish.push((total, k, d, d));
                        }
                    }
                }
                for turn in [0, 1, 7, 2, 6, 3, 5] {
                    let next = (d + turn) % 8;
                    let mark = self.moves[k][next];
                    if mark != 0 && mark != gate.code {
                        continue;
                    }
                    let h = k.wrapping_add_signed(self.delta[next]);
                    let bend = match turn {
                        0 => 0,
                        1 | 7 => 470,
                        2 | 6 => 540,
                        _ if weight == 110. => 675,
                        _ => 3200,
                    };
                    let mut value = cost + bend + (self.step * if next % 2 == 0 { 100. } else { 141.42 }) as u32;
                    if mark == 0 && value >= self.costs[h][next] {
                        continue;
                    }
                    let p = self.point(h);

                    value += u32::from(field[h]);
                    if mark != 0 {
                        value += (norm2(sub(p, target)) * 20.) as u32;
                        best = best.min(value);
                        finish.push((value, k, d, next));
                    } else if value < self.costs[h][next] {
                        self.touched.push(h);
                        self.costs[h][next] = value;
                        self.parents[h][next] = d as u16;
                        heap.push(Reverse((value + heuristic(p), value, h, next)));
                    }
                }
            }
            if finish.is_empty() {
                return None;
            }
            finish.sort_unstable();
            let mut new = Vec::new();
            for (cost, mut k, mut d, dir) in finish {
                let end = if gate.code == 0 { k } else { k.wrapping_add_signed(self.delta[dir]) };
                if new.iter().any(|p: &Path| p.end == end && p.dir == dir) {
                    continue;
                }
                let mut trail = vec![self.point(end)];
                if d != dir {
                    trail.push(self.point(k));
                }
                let start = loop {
                    let prev = self.parents[k][d] as usize;
                    if prev >= 8 {
                        break &paths[prev - 8];
                    }
                    k = k.wrapping_add_signed(-self.delta[d]);
                    if prev != d {
                        trail.push(self.point(k));
                    }
                    d = prev;
                };
                let mut points = start.points.clone();
                if start.dir == d && points.len() > 1 {
                    points.pop();
                }
                points.extend(trail.into_iter().rev());
                points.dedup();
                new.push(Path { cost, points, end, dir });
                if new.len() >= 30 {
                    break;
                }
            }
            paths = new;
        }
        paths.into_iter().next().map(|p| p.points)
    }
}

impl Router {
    pub(super) fn new(step: f64) -> Self {
        Self { step, mesh: None, previous: Vec::new() }
    }

    pub(super) fn route(
        &mut self,
        frame: &Frame,
        source: &[Point],
        hits: &[Gate],
        stations: &[(Point, bool)],
    ) -> Option<Vec<Point>> {
        if self.mesh.is_none() {
            self.mesh = Mesh::build(frame, self.step);
        }
        let mut line = guide(frame, source);
        for item in &self.previous {
            for i in [0, line.len() - 1] {
                let p = if i == 0 { source[0] } else { *source.last()? };
                if p == item.source[0] {
                    line[i] = item.drawn[0];
                }
                if p == *item.source.last()? {
                    line[i] = *item.drawn.last()?;
                }
            }
        }
        for step in [self.step, 0.32, 0.25] {
            let mut fine;
            let mesh = if step == self.step {
                self.mesh.as_mut()?
            } else {
                fine = Mesh::build(frame, step)?;
                &mut fine
            };
            // Try the normal cost, a wider beam with cheaper hairpins,
            // a lower heuristic, then the reverse traversal and shifted ends.
            let trials = if step == self.step { 20 } else { 4 };
            for trial in 0..trials {
                let weight = [170., 110., 105.][trial % 3];
                let mut shifted = line.clone();
                if trial >= 4 {
                    let end = shifted.last_mut()?;
                    *end = add(*end, mul(DIRECTIONS[(trial - 4) % 8].map(f64::from), if trial < 12 { 3. } else { 5. }));
                }
                let mut path = if trial == 3 {
                    shifted.reverse();
                    let back: Vec<_> = hits.iter().rev().map(|g| Gate { code: -g.code, at: g.at }).collect();
                    let Some(mut path) = mesh.route(&shifted, &back, weight) else { continue };
                    path.reverse();
                    path
                } else {
                    let Some(path) = mesh.route(&shifted, hits, weight) else { continue };
                    path
                };
                if path.len() < 2 {
                    continue;
                }
                for reverse in [false, true] {
                    if reverse {
                        path.reverse();
                    }
                    mesh.adjust(&mut path, stations, reverse);
                    if reverse {
                        path.reverse();
                    }
                }
                if errors(&path, stations, false) > 0 {
                    mesh.meander(&mut path, stations);
                }
                if trial == 0 && errors(&path, stations, false) == 1 {
                    mesh.offset_end(&mut path, stations, hits);
                }
                if errors(&path, stations, false) != 0 || !simple(&path) || !mesh.matches(&path, hits) {
                    continue;
                }
                if step == self.step {
                    for &[a, b] in path.array_windows() {
                        for (k, d) in mesh.steps(a, b) {
                            let h = k.wrapping_add_signed(mesh.delta[d]);
                            mesh.moves[k][d] = BLOCKED;
                            mesh.moves[h][(d + 4) % 8] = BLOCKED;
                        }
                    }
                }
                self.previous.push(Reach { source: source.to_vec(), drawn: path.clone() });
                return Some(path);
            }
        }
        None
    }
}

impl Mesh {
    fn steps(&self, a: Point, b: Point) -> impl Iterator<Item = (usize, usize)> {
        let [x, y] = self.cell(a);
        let [u, v] = self.cell(b);
        let n = x.abs_diff(u).max(y.abs_diff(v));
        let dir = [(u as i32 - x as i32).signum(), (v as i32 - y as i32).signum()];
        let d = DIRECTIONS.iter().position(|&e| e == dir).unwrap_or(0);
        let delta = self.delta[d];
        let k = y * self.stride + x;
        (0..n).map(move |i| (k.wrapping_add_signed(delta * i as isize), d))
    }

    // The final tangent matters for stops beyond an open end. Rotate or
    // shift it, keeping the complete sequence of signed track crossings.
    fn adjust(&self, path: &mut Vec<Point>, stations: &[(Point, bool)], reverse: bool) {
        let mut bad = errors(path, stations, reverse);
        if bad == 0 {
            return;
        }
        let relevant = stations.iter().any(|&(p, bank)| {
            let (q, v) = foot(p, path).unwrap();
            ((cross(v, sub(p, q)) > 0.) ^ bank ^ reverse) && distance(q, path[0]) < 6.
        });
        if !relevant {
            return;
        }
        let start = path[0];
        let mut best = path.clone();
        let mut cost = (path.len() - 1) as f64 * 1.5;
        let mut required = Vec::new();
        for i in 0..(path.len() - 1).min(3) {
            let [a, b] = [path[i], path[i + 1]];
            let mut pivots = vec![a];
            pivots.extend(self.steps(a, b).map(|(k, d)| self.point(k.wrapping_add_signed(self.delta[d]))));
            for (j, &pivot) in pivots.iter().enumerate() {
                if j != 0 {
                    let (k, d) = self.steps(pivots[j - 1], pivot).next().unwrap();
                    let mark = self.moves[k][d];
                    if mark != 0 {
                        required.push(mark);
                    }
                }
                if distance(pivot, start) > 6. {
                    continue;
                }
                let tail = if j + 1 == pivots.len() { &path[i + 2..] } else { &path[i + 1..] };
                let [x, y] = self.cell(pivot);
                for (d, dir) in DIRECTIONS.iter().enumerate() {
                    let v = dir.map(f64::from);
                    if tail.first().is_some_and(|&q| turn(v, sub(q, pivot)) == 0.) {
                        continue;
                    }
                    let mut k = y * self.stride + x;
                    let mut left = required.len();
                    for _ in 0..(10. / self.step) as usize {
                        let mark = self.moves[k][d];
                        if mark != 0 {
                            if left == 0 || required[left - 1] != mark {
                                break;
                            }
                            left -= 1;
                        }
                        k = k.wrapping_add_signed(self.delta[d]);
                        let p = self.point(k);
                        let offset = norm2(sub(start, p));
                        if left != 0 || offset > 16. {
                            continue;
                        }
                        let straight = tail.first().is_some_and(|&q| turn(v, sub(pivot, q)) == 0.);
                        let turns = tail.len() + usize::from(!straight);
                        let score = offset + turns as f64 * 1.5;
                        if bad == 0 && score >= cost {
                            continue;
                        }
                        let mut candidate = vec![p];
                        if !straight {
                            candidate.push(pivot);
                        }
                        candidate.extend_from_slice(tail);
                        for tip in 0..=8 {
                            let mut score = score;
                            if tip != 0 {
                                if bad == 0 {
                                    break;
                                }
                                let t = tip - 1;
                                if self.moves[k][t] != 0 || t == d || t == (d + 4) % 8 {
                                    continue;
                                }
                                let q = self.point(k.wrapping_add_signed(self.delta[t]));
                                candidate.insert(0, q);
                                score = norm2(sub(q, start)) + (turns + 1) as f64 * 1.5;
                            }
                            let n = stations
                                .iter()
                                .filter(|&&(p, bank)| bank_side(p, &candidate) ^ bank ^ reverse)
                                .take(bad + 1)
                                .count();
                            if (n < bad || (n == bad && score < cost)) && simple(&candidate) {
                                bad = n;
                                cost = score;
                                best = candidate.clone();
                            }
                            if tip != 0 {
                                candidate.remove(0);
                            }
                        }
                    }
                }
            }
        }
        *path = best;
    }
}

fn errors(path: &[Point], stations: &[(Point, bool)], reverse: bool) -> usize {
    stations
        .iter()
        .filter(|&&(p, bank)| {
            let (q, v) = foot(p, path).unwrap();
            (cross(v, sub(p, q)) > 0.) ^ bank ^ reverse
        })
        .count()
}

pub(super) fn simple(path: &[Point]) -> bool {
    for (i, &[a, b]) in path.array_windows().enumerate() {
        for &[c, d] in path.array_windows().skip(i + 2) {
            if distance(nearest(a, c, d), a) < 1e-7
                || distance(nearest(b, c, d), b) < 1e-7
                || distance(nearest(c, a, b), c) < 1e-7
                || distance(nearest(d, a, b), d) < 1e-7
                || parity(&[a, b], &[c, d])
            {
                return false;
            }
        }
    }
    true
}

impl Mesh {
    fn matches(&self, path: &[Point], hits: &[Gate]) -> bool {
        path.array_windows()
            .flat_map(|&[a, b]| self.steps(a, b))
            .map(|(k, d)| self.moves[k][d])
            .filter(|&v| v != 0)
            .eq(hits.iter().map(|g| g.code))
    }

    // Two stations beyond the mouth can be on opposite banks even
    // though they lie on the same side of every feasible last straight.
    // Offset the mouth parallel to itself, then turn back towards the
    // original axis. The two nearest segments need no longer coincide.
    fn offset_end(&self, path: &mut Vec<Point>, stations: &[(Point, bool)], hits: &[Gate]) {
        let last = path.len() - 1;
        let (a, b) = (path[last - 1], path[last]);
        let Some(&(pin, _)) = stations.iter().find(|&&(p, side)| bank_side(p, path) != side) else { return };
        if distance(foot(pin, path).unwrap().0, b) > self.step {
            return;
        }
        let Some((_, dir)) = self.steps(a, b).next() else { return };
        let v = mul(DIRECTIONS[dir].map(f64::from), self.step);
        let mut candidate = path[..last].to_vec();
        for height in 2..=8 {
            for shift in -8..=8 {
                let p = add(b, mul(v, f64::from(shift)));
                if dot(sub(p, a), v) <= 0. {
                    continue;
                }
                for side in [-1., 1.] {
                    let n = mul([-v[1], v[0]], side);
                    let q = add(p, mul(n, f64::from(height)));
                    for advance in 1..=4 {
                        let end = add(q, mul(v, f64::from(advance)));
                        candidate.truncate(last);
                        for raw in [p, add(sub(p, v), n), add(sub(q, v), n), add(sub(end, v), n), end] {
                            let [x, y] = self.cell(raw);
                            let point = self.point(y * self.stride + x);
                            if distance(raw, point) > 1e-6 {
                                break;
                            }
                            candidate.push(point);
                        }
                        if candidate.len() == last + 5
                            && bank_side(pin, &candidate) != bank_side(pin, path)
                            && errors(&candidate, stations, false) == 0
                            && simple(&candidate)
                            && self.matches(&candidate, hits)
                        {
                            *path = candidate;
                            return;
                        }
                    }
                }
            }
        }
    }

    // A final straight extension can put stops beyond the mouth on
    // different banks. Try a short S bend to pass the nearer stop on
    // its own side, returning to the same axis before the farther stop.
    fn meander(&self, path: &mut Vec<Point>, stations: &[(Point, bool)]) {
        let last = path.len() - 1;
        let a = path[last - 1];
        let b = path[last];
        let Some(&(p, _)) = stations.iter().find(|&&(p, bank)| {
            let (q, v) = foot(p, path).unwrap();
            ((cross(v, sub(p, q)) > 0.) != bank) && distance(q, b) < 3.
        }) else {
            return;
        };
        let Some((_, d)) = self.steps(a, b).next() else { return };
        let v = mul(DIRECTIONS[d].map(f64::from), self.step);
        let n = [-v[1], v[0]];
        let centre = (dot(sub(p, a), v) / norm2(v)).round() as i32;
        let mut candidate = path[..last].to_vec();
        for offset in -5..=5 {
            let q = add(a, mul(v, (centre + offset) as f64));
            if distance(q, b) > 4. {
                continue;
            }
            for side in [-1., 1.] {
                for back in 1..=4 {
                    if centre + offset <= back {
                        continue;
                    }
                    for forward in 1..=5 {
                        for end in 1..=4 {
                            candidate.truncate(last);
                            candidate.extend([
                                sub(q, mul(v, back as f64)),
                                add(q, mul(n, side * back as f64)),
                                sub(q, mul(n, side * forward as f64)),
                                add(q, mul(v, forward as f64)),
                                add(q, mul(v, (forward + end) as f64)),
                            ]);
                            for point in &mut candidate[last..] {
                                let [x, y] = self.cell(*point);
                                *point = self.point(y * self.stride + x);
                            }
                            if bank_side(p, &candidate) != bank_side(p, path)
                                && errors(&candidate, stations, false) == 0
                                && simple(&candidate)
                                && candidate[last - 1..].array_windows().all(|&[x, y]| {
                                    let [u, w] = sub(x, y).map(f64::abs);
                                    u.max(w) > 1e-6 && (u.min(w) < 1e-7 || (u - w).abs() < 1e-7)
                                })
                            {
                                let unchanged = |line: &[Point]| {
                                    line.array_windows()
                                        .flat_map(|&[a, b]| self.steps(a, b))
                                        .map(|(k, d)| self.moves[k][d])
                                        .filter(|&v| v != 0)
                                        .collect::<Vec<_>>()
                                };
                                if unchanged(&candidate) == unchanged(path) {
                                    *path = candidate;
                                    return;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn bank_side(p: Point, path: &[Point]) -> bool {
    let (q, v) = foot(p, path).unwrap();
    cross(v, sub(p, q)) > 0.
}
