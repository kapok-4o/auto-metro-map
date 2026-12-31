//! Select a through course before spending any work on the routing grid.
use super::*;
use channel::{gates, Gate, Router};
use std::collections::BTreeSet;

struct Survey {
    index: usize,
    name: String,
    source: Vec<Point>,
    gates: Vec<Gate>,
    banks: Vec<(Point, bool)>,
    services: usize,
    minority: usize,
    metres: f64,
}

fn ends(line: &[Point]) -> [Point; 2] {
    [line[0], line[line.len() - 1]]
}

impl Survey {
    fn read(frame: &Frame, index: usize, feature: &Water) -> Option<Self> {
        let Geometry::Channel { points, .. } = &feature.geometry else { return None };
        if !(2..=16384).contains(&points.len()) {
            return None;
        }
        let mut source = points.iter().map(|&p| frame.project(p)).collect::<Option<Vec<_>>>()?;
        source.dedup();
        if source.len() < 2 {
            return None;
        }
        let gates = gates(frame, &source);
        let services = gates
            .iter()
            .flat_map(|g| &frame.graph.edges[g.code.unsigned_abs() as usize - 1].lines)
            .collect::<BTreeSet<_>>()
            .len();
        let mut banks = Vec::new();
        let mut count = [0usize; 2];
        for (node, &at) in frame.graph.nodes.iter().zip(&frame.at) {
            if node.station.is_none() {
                continue;
            }
            let (q, v) = foot(node.at, &source)?;
            if distance(q, node.at) <= 3000. {
                let side = cross(v, sub(node.at, q)) > 0.;
                count[usize::from(side)] += 1;
                banks.push((at, side));
            }
        }
        let metres = length(&source);
        Some(Self { index, name: feature.name.clone(), source, gates, banks, services, minority: count[0].min(count[1]), metres })
    }

    fn touches(&self, p: Point, tolerance: f64) -> bool {
        self.source.array_windows().any(|&[a, b]| distance(p, nearest(p, a, b)) <= tolerance)
    }

    fn rank(&self) -> (usize, usize, usize, usize) {
        (self.services, self.minority, self.banks.len(), self.metres as usize)
    }
}

#[derive(Clone, Copy, Debug)]
enum End {
    Open,
    Tip(usize, usize),
    Side(usize),
}

struct Course<'a> {
    river: &'a Survey,
    width: Width,
    ends: [End; 2],
    path: Vec<Point>,
}

impl<'a> Course<'a> {
    fn new(river: &'a Survey, width: Width, ends: [End; 2]) -> Self {
        Self { river, width, ends, path: vec![] }
    }
}

fn select(rivers: &[Survey]) -> Vec<Course<'_>> {
    let Some(winner) = rivers.iter().filter(|r| r.services > 0 && (r.minority > 0 || r.gates.len() > 1)).max_by_key(|r| r.rank())
    else {
        return vec![];
    };
    // A heavily crossed arm may be embedded in a longer through course.
    // Use its two confluences to recover the upstream and downstream tails.
    let spine = rivers
        .iter()
        .filter(|r| r.metres > winner.metres && ends(&winner.source).iter().all(|&p| r.touches(p, 1.)))
        .max_by_key(|r| r.rank())
        .unwrap_or(winner);
    let mut plan = vec![Course::new(spine, Width::Wide, [End::Open; 2])];
    // Grow only at free ends. A tributary meeting the interior of a run
    // cannot take the place of its downstream continuation.
    let mut current = 0;
    while current < plan.len() {
        for (side, p) in ends(&plan[current].river.source).into_iter().enumerate() {
            if !matches!(plan[current].ends[side], End::Open) {
                continue;
            }
            let next = rivers
                .iter()
                .filter(|r| !plan.iter().any(|c| c.river.index == r.index))
                .filter_map(|r| {
                    let [a, b] = ends(&r.source);
                    let k = usize::from(distance(b, p) < distance(a, p));
                    let same = !r.name.is_empty() && r.name == plan[current].river.name;
                    if distance([a, b][k], p) > if same { 100. } else { 1. }
                        || plan.iter().any(|c| c.river.touches([b, a][k], 1.))
                    {
                        return None;
                    }
                    if r.services == 0 && !same && r.metres < winner.metres {
                        return None;
                    }
                    Some(((same, r.rank()), r, k))
                })
                .max_by_key(|x| x.0);
            if let Some((_, r, k)) = next {
                let mut join = [End::Open; 2];
                join[k] = End::Tip(current, side);
                plan[current].ends[side] = End::Tip(plan.len(), k);
                plan.push(Course::new(r, Width::Wide, join));
            }
        }
        current += 1;
    }
    let trunk = plan.len();
    for r in rivers {
        if plan.iter().any(|c| c.river.index == r.index) || r.services == 0 || r.minority == 0 {
            continue;
        }
        let mut joins = ends(&r.source).map(|p| plan[..trunk].iter().position(|c| c.river.touches(p, 1.)));
        // Allow a surveyed mouth short of a *different* bank of the same
        // system only if the other end is exact. Routing still has to prove
        // that the missing tail crosses no tracks and changes no banks.
        for i in 0..2 {
            if let (None, Some(j)) = (joins[i], joins[1 - i]) {
                joins[i] = plan[..trunk]
                    .iter()
                    .enumerate()
                    .find_map(|(k, c)| (k != j && c.river.touches(ends(&r.source)[i], (r.metres * 0.2).min(2500.))).then_some(k));
            }
        }
        if let [Some(a), Some(b)] = joins {
            if r.index != winner.index && r.services * 3 + 1 < winner.services {
                continue;
            }
            let width = if r.index == winner.index && ends(&r.source).iter().any(|&p| ends(&spine.source).contains(&p)) {
                plan[0].width = Width::Narrow;
                Width::Wide
            } else {
                Width::Narrow
            };
            plan.push(Course::new(r, width, [End::Side(a), End::Side(b)]));
        } else if r.services * 5 >= winner.services * 4
            && joins.iter().any(Option::is_some)
            && ends(&r.source)
                .iter()
                .enumerate()
                .any(|(i, &p)| joins[i].is_none() && rivers.iter().any(|s| s.index != r.index && s.touches(p, 1.)))
        {
            plan.push(Course::new(r, Width::Narrow, joins.map(|j| j.map_or(End::Open, End::Side))));
        }
    }
    plan
}

pub(super) fn route(frame: &Frame, water: &[Water], pen: f64) -> BTreeMap<usize, Geometry> {
    let rivers: Vec<_> = water.iter().take(32).enumerate().filter_map(|(i, w)| Survey::read(frame, i, w)).collect();
    let mut plan = select(&rivers);
    // A grid path can clear the railway yet fail at the sheet edge or
    // lose a crossing when rounded. Rebuild the whole connected system
    // on a different lattice before giving up its main stem.
    for step in [0.43, 0.40, 0.48, 0.36] {
        let mut router = Router::new(step);
        for i in 0..plan.len() {
            let (prev, rest) = plan.split_at_mut(i);
            let course = &mut rest[0];
            let r = course.river;
            // Reuse the parent search as the seed when the crossing order is
            // identical. An offset still has to pass the arm's own bank tests.
            if let [End::Side(a), End::Side(b)] = course.ends {
                let parent = &prev[a];
                if a == b
                    && parent.path.len() >= 4
                    && matches!(parent.ends, [End::Open, End::Open])
                    && r.gates.iter().map(|g| g.code).eq(parent.river.gates.iter().map(|g| g.code))
                {
                    course.path = parent.path.clone();
                    continue;
                }
            }
            course.path = router.route(frame, &r.source, &r.gates, &r.banks).unwrap_or_default();
        }
        join(frame, &mut plan, pen);
        if plan.first().is_none_or(|c| !c.path.is_empty()) {
            break;
        }
        plan = select(&rivers);
    }
    plan.into_iter()
        .filter(|c| !c.path.is_empty())
        .map(|c| {
            let i = c.river.index;
            (i, Geometry::Channel { points: c.path, width: c.width, source_index: Some(i), trim: None })
        })
        .collect()
}

use ribbon::{sample, unit};

fn parallel(a: Point, b: Point, c: Point, d: Point, gap: f64) -> bool {
    let u = unit(sub(b, a));
    if cross(u, sub(d, c)).abs() > 1e-8 {
        return false;
    }
    let [x, y] = [c, d].map(|p| dot(u, sub(p, a)));
    x.min(y) < distance(a, b) - 1e-8 && x.max(y) > 1e-8 && cross(u, sub(c, a)).abs() < gap - 1e-8
}

fn separate(line: &[Point], other: &[Point], gap: f64) -> bool {
    for &[a, b] in line.array_windows() {
        for &[c, d] in other.array_windows() {
            if parallel(a, b, c, d, gap)
                || (cross(sub(b, a), sub(c, a)) * cross(sub(b, a), sub(d, a)) < -1e-8
                    && cross(sub(d, c), sub(a, c)) * cross(sub(d, c), sub(b, c)) < -1e-8)
            {
                return false;
            }
        }
    }
    true
}

impl Survey {
    // Recheck the actual geometry, including off-mesh links and fillets.
    fn valid(&self, frame: &Frame, line: &[Point]) -> bool {
        if line.len() < 2
            || self.banks.iter().any(|&(p, side)| {
                let (q, v) = foot(p, line).unwrap();
                (cross(v, sub(p, q)) > 0.) != side
            })
        {
            return false;
        }
        let mut hits = Vec::new();
        for (i, &[a, b]) in line.array_windows().enumerate() {
            let v = sub(b, a);
            for (k, t) in frame.map.tracks.iter().enumerate() {
                for &[c, d] in t.points.array_windows() {
                    if (0..2).any(|j| a[j].max(b[j]) + 0.25 < c[j].min(d[j]) || c[j].max(d[j]) + 0.25 < a[j].min(b[j])) {
                        continue;
                    }
                    if parallel(a, b, c, d, 0.25) {
                        return false;
                    }
                    let u = sub(d, c);
                    let [s, t] = [a, b].map(|p| cross(u, sub(p, c)));
                    if (s > 0.) != (t > 0.) && (cross(v, sub(c, a)) > 0.) != (cross(v, sub(d, a)) > 0.) {
                        hits.push((i as f64 + s / (s - t), (k as i32 + 1) * if t > s { 1 } else { -1 }));
                    }
                }
            }
        }
        hits.sort_by(|a, b| a.0.total_cmp(&b.0));
        hits.iter().map(|p| p.1).eq(self.gates.iter().map(|g| g.code))
    }
}

fn tidy(line: &mut Vec<Point>) {
    let mut n = 0;
    for i in 0..line.len() {
        let p = line[i];
        if n > 0 && distance(p, line[n - 1]) < 1e-7 {
            continue;
        }
        if n >= 2 && turn(sub(line[n - 1], line[n - 2]), sub(p, line[n - 1])) == 0. {
            n -= 1
        }
        line[n] = p;
        n += 1;
    }
    line.truncate(n);
}

fn boundary(frame: &Frame) -> [Point; 2] {
    let mut lo = frame.at[0];
    let mut hi = lo;
    for &p in frame.map.tracks.iter().flat_map(|t| &t.points) {
        for j in 0..2 {
            lo[j] = lo[j].min(p[j]);
            hi[j] = hi[j].max(p[j]);
        }
    }
    [sub(lo, [2.; 2]), add(hi, [2.; 2])]
}

fn margin(p: Point, [lo, hi]: [Point; 2]) -> f64 {
    (0..2).map(|j| (p[j] - lo[j]).min(hi[j] - p[j])).fold(f64::INFINITY, f64::min)
}

fn landings(bound: [Point; 2], end: End, previous: &[Course], p: Point, pen: f64) -> Vec<Point> {
    match end {
        End::Open => vec![],
        End::Tip(i, k) => vec![ends(&previous[i].path)[k]],
        End::Side(i) => {
            let other = &previous[i];
            if let Some(j) = ends(&other.river.source).iter().position(|&q| distance(p, q) < 1.) {
                return vec![ends(&other.path)[j]];
            }
            let mut sites = Vec::new();
            if let Some(bends) = ribbon::bends(&other.path, pen * other.width.factor()) {
                for &[a, b] in bends.array_windows() {
                    let n = (distance(a.exit, b.enter) / 0.25).ceil().max(1.) as usize;
                    for j in 0..=n.min(1500) {
                        let q = add(a.exit, mul(sub(b.enter, a.exit), j as f64 / n as f64));
                        if margin(q, bound) > 1.4 {
                            sites.push(q)
                        }
                    }
                }
            }
            sites
        }
    }
}

fn costs(path: &[Point]) -> f64 {
    length(path) + path.array_windows().map(|&[a, b, c]| turn(sub(b, a), sub(c, b))).sum::<f64>() * 1.5
}

fn finish(frame: &Frame, course: &Course, side: usize, previous: &[Course], pen: f64) -> Option<Vec<Point>> {
    // Try the nearest landing sites first. Exact tip-to-tip joins have
    // only one destination and need no second pass.
    let quick = matches!(course.ends[side], End::Side(_)) && previous.len() > 1;
    search_end(frame, course, side, previous, pen, quick).or_else(|| {
        if quick {
            search_end(frame, course, side, previous, pen, false)
        } else {
            None
        }
    })
}

fn search_end(frame: &Frame, course: &Course, side: usize, previous: &[Course], pen: f64, quick: bool) -> Option<Vec<Point>> {
    let end = course.ends[side];
    let mut path = course.path.clone();
    if side == 0 {
        path.reverse()
    }
    let bound = boundary(frame);
    let tip = *path.last()?;
    let mut sites = landings(bound, end, previous, ends(&course.river.source)[side], pen);
    sites.sort_by(|&a, &b| distance(tip, a).total_cmp(&distance(tip, b)));
    let local = quick && sites.len() > 1;
    sites.truncate(if local { 8 } else { 80 });
    let mut candidates = vec![];

    if !matches!(end, End::Open) {
        let mut pivots = vec![];
        for &[a, b] in path.array_windows().rev().take(3) {
            let v = unit(sub(a, b));
            for j in if local { -1..=2 } else { -4..=8 } {
                let t = j as f64 * 0.45;
                if t < distance(a, b) && j != 0 {
                    pivots.push((b, add(b, mul(v, t))))
                }
            }
        }
        for (b, a) in pivots {
            let j = path.iter().position(|&p| p == b)?;
            for &q in sites.iter().take(18) {
                for corner in elbows(a, q) {
                    let mut line = path[..j].to_vec();
                    line.extend([a, corner, q]);
                    tidy(&mut line);
                    if line.len() < 2 {
                        continue;
                    }
                    let cost = costs(&line) + distance(tip, q) * 1.7;
                    if side == 0 {
                        line.reverse()
                    }
                    candidates.push((cost, line));
                }
            }
        }
    }
    for j in (0..path.len()).rev().take(5) {
        let a = path[j];
        if margin(a, bound) < -1e-7 && j != 0 {
            continue;
        }
        let mut push = |b: Point, q: Point| {
            let mut line = path[..=j].to_vec();
            line.extend([b, q]);
            tidy(&mut line);
            if line.len() < 2 || line.array_windows().any(|&[x, y, z]| dot(unit(sub(y, x)), unit(sub(z, y))) < -0.999) {
                return;
            }
            let cost = costs(&line) + distance(tip, q) * if matches!(end, End::Open) { 1.2 } else { 1.7 };
            if side == 0 {
                line.reverse()
            }
            candidates.push((cost, line));
        };
        if matches!(end, End::Open) {
            for dir in channel::DIRECTIONS {
                let v = dir.map(f64::from);
                let t = (0..2)
                    .filter(|&k| dir[k] != 0)
                    .map(|k| (bound[usize::from(dir[k] > 0)][k] - a[k]) / v[k])
                    .fold(f64::INFINITY, f64::min);
                if t >= 0. {
                    push(a, add(a, mul(v, t)))
                }
            }
        } else {
            for &q in &sites {
                for b in elbows(a, q) {
                    push(b, q)
                }
            }
        }
    }
    candidates.sort_by(|a, b| a.0.total_cmp(&b.0));
    candidates.dedup_by(|a, b| a.1 == b.1);
    let radius = pen * course.width.factor();
    for (_, line) in candidates {
        let from = if side == 0 { 0 } else { line.len().saturating_sub(3) };
        let tail = &line[from..if side == 0 { line.len().min(3) } else { line.len() }];
        if ribbon::bends(tail, radius).is_none() || !channel::simple(&line) {
            continue;
        }
        if previous.iter().any(|o| !separate(tail, &o.path, (radius + pen * o.width.factor()) / 2.)) {
            continue;
        }
        if course.river.valid(frame, &line) {
            return Some(line);
        }
    }
    None
}

fn join(frame: &Frame, plan: &mut [Course], pen: f64) {
    if plan.is_empty() || plan[0].path.is_empty() {
        for c in plan {
            c.path.clear();
        }
        return;
    }
    fork(frame, plan, pen);
    for i in 0..plan.len() {
        let (previous, rest) = plan.split_at_mut(i);
        let c = &mut rest[0];
        if c.path.len() < 2 || c.ends.iter().any(|e| matches!(e,End::Side(k) if previous[*k].path.is_empty())) {
            c.path.clear();
            continue;
        }
        if let [End::Side(a), End::Side(b)] = c.ends {
            let p = &previous[a];
            if a == b
                && !p.path.is_empty()
                && c.river.gates.iter().map(|g| g.code).eq(p.river.gates.iter().map(|g| g.code))
                && pair(frame, &mut previous[a], c, pen)
            {
                continue;
            }
        }
        for side in 0..2 {
            match c.ends[side] {
                End::Tip(j, _) if j > i => continue,
                End::Tip(j, _) | End::Side(j) if previous[j].path.is_empty() => continue,
                _ => {}
            }
            if let Some(path) = finish(frame, c, side, previous, pen) {
                c.path = path
            } else {
                c.path.clear();
                break;
            }
        }
        let r = pen * c.width.factor();
        if c.path.is_empty()
            || !repair(frame, c, pen)
            || previous.iter().any(|o| !separate(&c.path, &o.path, (r + pen * o.width.factor()) * 0.5))
        {
            c.path.clear()
        }
    }
    // Never publish a dangling half of a failed system.
    for i in 0..plan.len() {
        if plan[i].path.is_empty() {
            continue;
        }
        for (j, p) in ends(&plan[i].path).into_iter().enumerate() {
            let ok = match plan[i].ends[j] {
                End::Open => margin(p, boundary(frame)) <= 1e-7,
                End::Tip(k, t) => !plan[k].path.is_empty() && distance(p, ends(&plan[k].path)[t]) < 1e-7,
                End::Side(k) => foot(p, &plan[k].path).is_some_and(|(q, _)| distance(p, q) < 1e-7),
            };
            if !ok {
                if plan[i].ends.iter().any(|e| matches!(e, End::Tip(..))) {
                    for c in plan {
                        c.path.clear()
                    }
                    return;
                }
                plan[i].path.clear();
                break;
            }
        }
    }
}

// Move an entire straight and intersect it with the adjacent straights.
// This leaves their bearings intact and gives a tight fillet more room.
fn slide(line: &[Point], k: usize, offset: f64) -> Option<Vec<Point>> {
    let mut out = line.to_vec();
    let axis = unit(sub(line[k + 1], line[k]));
    for (i, j) in [(k, k - 1), (k + 1, k + 2)] {
        let v = sub(line[j], line[i]);
        let t = offset / cross(axis, v);
        if !t.is_finite() || t >= 1. {
            return None;
        }
        out[i] = add(line[i], mul(v, t));
    }
    if dot(sub(out[k + 1], out[k]), axis) < 1e-6 {
        return None;
    }
    Some(out)
}

fn repair(frame: &Frame, c: &mut Course, pen: f64) -> bool {
    let radius = pen * c.width.factor();
    let good = |line: &[Point]| {
        ribbon::bends(line, radius).is_some()
            && channel::simple(line)
            && c.river.valid(frame, line)
            && sample(line, radius).is_some_and(|arc| c.river.valid(frame, &arc))
    };
    if good(&c.path) {
        return true;
    }
    let mut choices = Vec::new();
    for k in 1..c.path.len().saturating_sub(2) {
        for i in 1..=16 {
            for sign in [-1., 1.] {
                if let Some(line) = slide(&c.path, k, 0.10 * i as f64 * sign) {
                    choices.push((i as f64, line))
                }
            }
        }
        for j in k + 1..=(k + 3).min(c.path.len() - 1) {
            for q in elbows(c.path[k - 1], c.path[j]) {
                let mut line = c.path.clone();
                line.splice(k..j, [q]);
                tidy(&mut line);
                choices.push((0., line))
            }
        }
    }
    // A tight return can cross the same hop twice. Rounding its apex
    // can remove both crossings. Widen the return between its fixed ends.
    if c.river.gates.len() == 2 && c.river.gates[0].code == -c.river.gates[1].code {
        let [a, b] = ends(&c.path);
        let [x, y] = sub(b, a);
        if x.abs().min(y.abs()) < 1e-8 || (x.abs() - y.abs()).abs() < 1e-8 {
            let normal = unit([-y, x]);
            for i in 1..=16 {
                for sign in [-1., 1.] {
                    let by = mul(normal, i as f64 * sign * radius);
                    choices.push((i as f64, vec![a, add(a, by), add(b, by), b]));
                }
            }
        }
    }
    choices.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, line) in choices {
        if good(&line) {
            c.path = line;
            return true;
        }
    }
    false
}

// A pair of channels can run through exactly the same sequence of
// crossings. Start with an offset of the through course in that case.
fn offset(line: &[Point], d: f64) -> Vec<Point> {
    let normals: Vec<_> = line
        .array_windows()
        .map(|&[a, b]| {
            let [x, y] = unit(sub(b, a));
            [-y, x]
        })
        .collect();
    line.iter()
        .enumerate()
        .map(|(i, &p)| {
            let a = normals[i.saturating_sub(1)];
            let b = normals[i.min(normals.len() - 1)];
            add(p, mul(add(a, b), d / (1. + dot(a, b)).max(1e-8)))
        })
        .collect()
}

fn relocate(frame: &Frame, c: &mut Course, side: usize, target: Point, pen: f64) -> bool {
    let mut path = c.path.clone();
    if side == 0 {
        path.reverse()
    }
    let mut best = f64::INFINITY;
    for j in (0..path.len()).rev().take(4) {
        for bend in elbows(path[j], target) {
            let mut line = path[..=j].to_vec();
            line.extend([bend, target]);
            tidy(&mut line);
            if side == 0 {
                line.reverse()
            }
            let cost = costs(&line);
            if line.len() >= 2
                && cost < best
                && channel::simple(&line)
                && ribbon::bends(&line, pen * c.width.factor()).is_some()
                && c.river.valid(frame, &line)
            {
                best = cost;
                c.path = line;
            }
        }
    }
    best.is_finite()
}

fn fork(frame: &Frame, plan: &mut [Course], pen: f64) {
    for side in 0..2 {
        let End::Tip(index, k) = plan[0].ends[side] else { continue };
        if plan[index].path.is_empty() {
            continue;
        }
        let [a, b] = [ends(&plan[0].path)[side], ends(&plan[index].path)[k]];
        if a == b {
            continue;
        }
        let mut targets = vec![a, b];
        for row in -5..=5 {
            for col in -5..=5 {
                targets.push(add(mul(add(a, b), 0.5), [0.22 * col as f64, 0.22 * row as f64]));
            }
        }
        targets.sort_by(|&p, &q| (distance(a, p) + distance(p, b)).total_cmp(&(distance(a, q) + distance(q, b))));
        let original = plan[0].path.clone();
        let source = ends(&plan[0].river.source)[side];
        for q in targets {
            plan[0].path.clone_from(&original);
            if !relocate(frame, &mut plan[0], side, q, pen) {
                continue;
            }
            if let Some(path) = finish(frame, &plan[index], k, &plan[..index], pen) {
                let mut success = true;
                for j in index + 1..plan.len() {
                    if let Some(which) = ends(&plan[j].river.source).iter().position(|&p| distance(source, p) < 1.) {
                        if finish(frame, &plan[j], which, &plan[..index], pen).is_none() {
                            success = false;
                            break;
                        }
                    }
                }
                if success {
                    plan[index].path = path;
                    break;
                }
            }
            plan[0].path.clone_from(&original);
        }
    }
}
// When two surveys cross the same tracks in order, reserve both banks
// together. Slide the first run inwards if the shared corridor is tight.
fn pair(frame: &Frame, main: &mut Course, arm: &mut Course, pen: f64) -> bool {
    let path = &main.path;
    let n = path.len();
    if n < 4 || !matches!(main.ends, [End::Open, End::Open]) {
        return false;
    }
    let bound = boundary(frame);
    let r = main.width.factor() * pen;
    let s = arm.width.factor() * pen;
    for shift in [0., -0.8, 0.8, -1.2, 1.2, -0.4, 0.4] {
        let mut p = path.clone();
        let k = if margin([p[0][0], p[1][1]], bound).abs() < 1e-7 { 1 } else { 0 };
        let [u, v] = [sub(path[1], path[0]), sub(path[2], path[1])];
        if cross(v, u).abs() < 1e-8 {
            continue;
        }
        p[0][k] += shift;
        p[1] = add(path[1], mul(v, cross(sub(p[0], path[0]), u) / cross(v, u)));
        if !main.river.valid(frame, &p) || !sample(&p, r).is_some_and(|arc| main.river.valid(frame, &arc)) {
            continue;
        }
        for d in [-0.50_f64, 0.50, -0.45, 0.45, -0.65, 0.65] {
            if d.abs() < (r + s) * 0.5 {
                continue;
            }
            let q = offset(&p, d);
            if !arm.river.valid(frame, &q) {
                continue;
            }
            for cut in [2.2, 2.6, 3., 3.5, 4.] {
                let mut line = q.clone();
                let mut tips = vec![];
                for (a, b) in [(0, 1), (n - 1, n - 2)] {
                    let axis = unit(sub(p[b], p[a]));
                    let tip = add(p[a], mul(axis, cut));
                    line[a] = add(q[a], mul(axis, cut + d.abs()));
                    tips.push(tip);
                }
                line.insert(0, tips[0]);
                line.push(tips[1]);
                if tips.iter().all(|&t| margin(t, bound) > 1.)
                    && channel::simple(&line)
                    && separate(&line, &p, (r + s) * 0.5)
                    && arm.river.valid(frame, &line)
                    && sample(&line, s).is_some_and(|arc| arm.river.valid(frame, &arc))
                {
                    main.path = p;
                    arm.path = line;
                    return true;
                }
            }
        }
    }
    false
}
