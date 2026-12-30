use super::*;
mod local;
pub(crate) use local::refine_hops;
use std::collections::{BTreeMap, BTreeSet};

// Equal arc lengths and fixed segment bearings are linear constraints
// on the positions of the stops and bends. Solve them together.
// A crossing subdivides an arc but does not start a new stop interval.
struct Equation {
    terms: Vec<(usize, Point)>,
    rhs: f64,
}

impl Equation {
    fn value(&self, p: &[Point]) -> f64 {
        self.terms.iter().map(|&(i, [x, y])| p[i][0] * x + p[i][1] * y).sum()
    }
}

// Solve A A^T u = b - A p for the minimum displacement A^T u. Each row
// touches only the endpoints of one segment or the pieces of one hop.
fn project(eqs: &[Equation], p: &mut [Point]) -> bool {
    let mut residual: Vec<_> = eqs.iter().map(|eq| eq.rhs - eq.value(p)).collect();
    let mut d = residual.clone();
    let mut shift = vec![[0.; 2]; p.len()];
    let mut ad = vec![0.; eqs.len()];
    let mut norm = residual.iter().map(|x| x * x).sum::<f64>();
    for _ in 0..500 {
        // Bearing errors on short runs can make a right angle appear
        // acute after the equal-spacing projection.
        if norm < 1e-27 {
            return true;
        }
        shift.fill([0.; 2]);
        for (eq, &step) in eqs.iter().zip(&d) {
            for &(i, [x, y]) in &eq.terms {
                shift[i][0] += x * step;
                shift[i][1] += y * step;
            }
        }
        let mut denom = 0.;
        for ((eq, a), &b) in eqs.iter().zip(&mut ad).zip(&d) {
            *a = eq.value(&shift);
            denom += *a * b;
        }
        if denom <= 0. || !denom.is_finite() {
            return false;
        }
        let alpha = norm / denom;
        for (q, s) in p.iter_mut().zip(&shift) {
            q[0] += alpha * s[0];
            q[1] += alpha * s[1];
        }
        let mut next = 0.;
        for (r, &a) in residual.iter_mut().zip(&ad) {
            *r -= alpha * a;
            next += *r * *r;
        }
        for (s, &r) in d.iter_mut().zip(&residual) {
            *s = r + *s * (next / norm);
        }
        norm = next;
    }
    false
}

// The four separating axes suffice for octilinear segments. Test the
// refined coordinates before replacing the collision-free lattice drawing.
// Incident segments already have distinct fixed bearings.
fn clear(p: &[Point], edges: &[Vec<usize>], adj: &[Vec<usize>]) -> bool {
    let mut bounds: Vec<(usize, usize, [f64; 4], [f64; 4])> = Vec::new();
    let axes = |[x, y]: Point| [x, y, x + y, x - y];
    let mut insert = |a: usize, b: usize| {
        let x = axes(p[a]);
        let y = axes(p[b]);
        let lo: [f64; 4] = std::array::from_fn(|k| x[k].min(y[k]));
        let hi: [f64; 4] = std::array::from_fn(|k| x[k].max(y[k]));
        for &(u, v, l, h) in &bounds {
            if a != u && a != v && b != u && b != v && !(0..4).any(|k| hi[k] + 1e-7 < l[k] || h[k] + 1e-7 < lo[k]) {
                return false;
            }
        }
        bounds.push((a, b, lo, hi));
        true
    };
    for path in edges {
        for s in path.windows(2) {
            if !insert(s[0], s[1]) {
                return false;
            }
        }
    }
    adj.iter().enumerate().all(|(i, es)| !es.is_empty() || insert(i, i))
}

// A crossing divides one station interval into independent shortest
// paths. Their concatenation can take a long way around the corner.
// Bound its length against the octilinear distance of the whole hop.
fn limit_detours(g: &Graph, adj: &[Vec<usize>], edges: &[Vec<usize>], p: &[Point], bounds: &mut Vec<Equation>) {
    const MAX_DETOUR: f64 = 1.2;
    for (start, row) in adj.iter().enumerate() {
        if g.nodes[start].station.is_none() {
            continue;
        }
        for &first in row {
            if g.nodes[other(g, first, start)].station.is_some() {
                continue;
            }
            let mut v = start;
            let mut e = first;
            let mut terms = Vec::new();
            for _ in 0..edges.len() {
                for s in edges[e].windows(2) {
                    let (a, b) = (s[0], s[1]);
                    let len = crate::shape::distance(p[a], p[b]);
                    let unit: Point = std::array::from_fn(|k| (p[b][k] - p[a][k]) / len);
                    terms.extend([(a, unit), (b, unit.map(|x| -x))]);
                }
                v = other(g, e, v);
                if g.nodes[v].station.is_some() {
                    if v > start {
                        // A supporting linear form for the distance at
                        // the current bearing stays a lower bound if the
                        // endpoints move into another octant.
                        let d: Point = std::array::from_fn(|k| p[v][k] - p[start][k]);
                        let mut axis = d.map(|x| x.signum() * MAX_DETOUR);
                        axis[usize::from(d[0].abs() >= d[1].abs())] *= SQRT_2 - 1.;
                        terms.extend([(start, axis.map(|x| -x)), (v, axis)]);
                        bounds.push(Equation { terms, rhs: 0. });
                    }
                    break;
                }
                let mut exits = adj[v].iter().filter(|&&f| f != e && g.edges[f].lines == g.edges[e].lines);
                let Some(&next) = exits.next() else {
                    break;
                };
                if exits.next().is_some() {
                    break;
                }
                e = next;
            }
        }
    }
}

// At an unmarked crossing a train may leave a bend only to recover
// its original heading immediately. Look through the crossing, even
// if the edge on the far side was stored in reverse.
pub(super) fn folds<'a>(g: &Graph, path_at: impl Fn(usize) -> &'a [Point]) -> Vec<(usize, usize)> {
    let mut turns = Vec::new();
    for (i, edge) in g.edges.iter().enumerate() {
        let path = path_at(i);
        if path.len() != 3 {
            continue;
        }
        for (side, &v) in edge.ends.iter().enumerate() {
            let crossing = path[side * 2];
            if g.nodes[v].station.is_some() || crate::shape::distance(path[1], crossing) >= 1. - 1e-8 {
                continue;
            }
            let Some(j) = edge.lines.first().and_then(|&line| g.straight_on(v, i, line)) else { continue };
            let next = path_at(j);
            let q = if g.edges[j].ends[0] == v { next[1] } else { next[next.len() - 2] };
            if bearing(path[2 - 2 * side], path[1]) == bearing(crossing, q) {
                turns.push((i, side));
                break;
            }
        }
    }
    turns
}

// A crossing splits a hop into several edges. Count the complete course
// once, regardless of how many services share it.
fn hop_pitch(g: &Graph, r: &Routed, adj: &[Vec<usize>]) -> Option<f64> {
    let mut hops = Vec::new();
    for (start, row) in adj.iter().enumerate() {
        if g.nodes[start].station.is_none() {
            continue;
        }
        for &first in row {
            let (mut v, mut e, mut length) = (start, first, 0.);
            for _ in 0..g.edges.len() {
                length += r.paths[e].array_windows().map(|&[a, b]| crate::shape::distance(a, b)).sum::<f64>();
                v = other(g, e, v);
                if g.nodes[v].station.is_some() {
                    if start < v {
                        hops.push(length);
                    }
                    break;
                }
                let Some(next) = g.edges[e].lines.first().and_then(|&line| g.straight_on(v, e, line)) else { break };
                e = next;
            }
        }
    }
    hops.sort_unstable_by(f64::total_cmp);
    crate::quality::median(&hops)
}

// Half a cell is the short-arm threshold. Leave room for rounding
// both ends to hundredths of an SVG pixel.
const ARM: f64 = 0.5;
const PAD: f64 = 0.001;

fn bearing(a: Point, b: Point) -> u8 {
    ((angle(a, b) / std::f64::consts::FRAC_PI_4).round() as i32).rem_euclid(8) as u8
}

fn next_point(g: &Graph, r: &Routed, v: usize, e: usize) -> Point {
    let path = &r.paths[e];
    if g.edges[e].ends[0] == v {
        path[1]
    } else {
        path[path.len() - 2]
    }
}

fn exit(g: &Graph, r: &Routed, v: usize, e: usize) -> u8 {
    bearing(r.at[v], next_point(g, r, v, e))
}

// Moving one octant into an unused port preserves cyclic order. Keep
// straight services straight and never turn through more than 90 degrees.
fn free_port(g: &Graph, r: &Routed, adj: &[Vec<usize>], i: usize, v: usize, new: u8) -> bool {
    let old = exit(g, r, v, i);
    gap(old, new) == 1
        && adj[v].iter().all(|&j| {
            let dir = exit(g, r, v, j);
            j == i
                || dir != new
                    && (g.edges[i].lines.iter().all(|l| !g.edges[j].lines.contains(l))
                        || gap(old, dir) != 4 && gap(new, dir) >= 2)
        })
}

fn turning_exits<'a>(
    g: &'a Graph,
    r: &'a Routed,
    adj: &'a [Vec<usize>],
    v: usize,
    i: usize,
    line: usize,
) -> impl Iterator<Item = usize> + 'a {
    let old = exit(g, r, v, i);
    adj[v].iter().copied().filter(move |&j| j != i && g.edges[j].lines.contains(&line) && gap(old, exit(g, r, v, j)) != 4)
}

// In the middle of an uninterrupted chain, sliding one stop takes
// space from its equally spaced neighbours. Only adjust isolated short
// arms when a terminal, crossing or junction constrains the local run.
fn near_junction(g: &Graph, adj: &[Vec<usize>], ends: [usize; 2]) -> bool {
    let junction = |v: usize| {
        adj[v].len() != 2
            || g.nodes[v].station.is_none()
            || g.nodes[v].lines.len() > 1
            || g.links.iter().any(|link| link.contains(&v))
    };
    ends.into_iter().any(|v| junction(v) || adj[v].iter().any(|&e| junction(other(g, e, v))))
}

// After fitting names, a bend inside a hop can be very close to a
// second turn at the stop. Move the bend onto the stop if the new ray
// is free and every through service can still make the turn.
fn station_folds(g: &Graph, r: &Routed) -> Option<Routed> {
    let adj = rotation(g, &r.at).ok()?;
    let pitch = hop_pitch(g, r, &adj)?;
    let rings: BTreeSet<_> = circuits(g).into_iter().flatten().collect();
    let target = pitch.max(ARM) + PAD;
    let mut arms = BTreeMap::new();
    let mut pairs = BTreeMap::new();
    let mut merge = Vec::new();
    for (i, edge) in g.edges.iter().enumerate() {
        let ring = edge.ends.iter().all(|v| rings.contains(v));
        // A real crossing cannot be merged into a stop. If the service
        // turns at both ends of the edge, give that edge a full pitch.
        if let [a, b] = r.paths[i].as_slice() {
            if !ring && crate::shape::distance(*a, *b) < pitch - 1e-8 && edge.ends.iter().any(|&v| g.nodes[v].station.is_none()) {
                let turns = |v, line| turning_exits(g, r, &adj, v, i, line).next().is_some();
                if edge.lines.iter().any(|&line| edge.ends.iter().all(|&v| turns(v, line))) {
                    pairs.insert((i, 0), target);
                }
            }
            continue;
        }
        let [_, bend, _] = r.paths[i].as_slice() else { continue };
        let mut best = None;
        for (side, &v) in edge.ends.iter().enumerate() {
            let len = crate::shape::distance(r.at[v], *bend);
            if len < ARM && g.nodes[v].station.is_some() && (ring || near_junction(g, &adj, edge.ends)) {
                arms.insert((i, side), ARM + PAD);
            }
            // A ring side can be deliberately shorter than a hop. Leave
            // its corners alone and only give the markers clearance.
            if ring || len >= pitch - 1e-8 {
                continue;
            }
            let new = bearing(*bend, r.at[edge.ends[1 - side]]);
            let free = g.nodes[v].station.is_some() && free_port(g, r, &adj, i, v, new);
            let turns = edge.lines.iter().any(|&line| turning_exits(g, r, &adj, v, i, line).next().is_some());
            if turns {
                pairs.insert((i, side), target);
                if free && best.is_none_or(|(_, d)| len < d) {
                    best = Some((side, len));
                }
            }
        }
        if let Some((side, _)) = best {
            merge.push((i, side));
        }
    }
    let adjust = |lengths: &BTreeMap<_, _>| move_turns(g, r, lengths, Scope::Local(pitch, &rings));
    if !pairs.is_empty() {
        let mut open = arms.clone();
        open.extend(pairs);
        if !merge.is_empty() {
            let mut merged = open.clone();
            for (i, side) in merge {
                merged.remove(&(i, 1 - side));
                merged.insert((i, side), 0.);
            }
            if let Some(fixed) = adjust(&merged) {
                return Some(fixed);
            }
        }
        if let Some(fixed) = adjust(&open) {
            return Some(fixed);
        }
    }
    if arms.is_empty() {
        return None;
    }
    adjust(&arms)
}

// Distance normal to the first run, signed by the side of the second.
// A shared endpoint or an overlap of the bounding boxes alone is not
// enough: both runs must occupy a common interval along the track.
pub(super) fn parallel_gap([a, b]: [Point; 2], [c, d]: [Point; 2]) -> Option<(Point, f64)> {
    let len = crate::shape::distance(a, b);
    let [x, y] = std::array::from_fn(|k| (b[k] - a[k]) / len);
    let normal = |p: Point| x * (p[1] - a[1]) - y * (p[0] - a[0]);
    let gap = normal(c);
    if gap.abs() >= 1. - 1e-8 || gap.abs() <= 1e-8 || (normal(d) - gap).abs() > 1e-8 {
        return None;
    }
    let along = |p: Point| x * (p[0] - a[0]) + y * (p[1] - a[1]);
    let (u, v) = (along(c), along(d));
    (len.min(u.max(v)) - 0f64.max(u.min(v)) > 1e-8).then_some(([-y, x], gap))
}

// At a 45 degree crossing a straight service can already be alongside
// the other approach a station earlier. Keep that station one cell off
// the approaching line if the two runs share a full cell of projection.
fn approach(g: &Graph, p: &[Point], [a, b]: [usize; 2], [c, d]: [usize; 2]) -> Option<Equation> {
    let station = |v: usize| g.nodes.get(v).is_some_and(|n| n.station.is_some());
    if !station(a) || !station(b) || [c, d].iter().all(|&v| g.nodes.get(v).is_none_or(|n| n.station.is_some())) {
        return None;
    }
    let len = crate::shape::distance(p[c], p[d]);
    let [x, y] = std::array::from_fn(|k| (p[d][k] - p[c][k]) / len);
    let along = |v: usize| x * (p[v][0] - p[c][0]) + y * (p[v][1] - p[c][1]);
    let normal = |v: usize| x * (p[v][1] - p[c][1]) - y * (p[v][0] - p[c][0]);
    let (u, v) = (normal(a), normal(b));
    if u * v <= 0. || ((u - v).abs() - (along(a) - along(b)).abs()).abs() > 1e-8 {
        return None;
    }
    let i = if u.abs() < v.abs() { a } else { b };
    let gap = normal(i);
    if gap.abs() >= 1. - 1e-8 || along(i) <= 0. || along(i) >= len {
        return None;
    }
    // Use the bisector to measure the length shared by both runs.
    let slope = (u - v) / (along(a) - along(b));
    let tangent = (SQRT_2 - 1.) * slope;
    let axis = |v| along(v) + tangent * normal(v);
    let shared = len.min(axis(a).max(axis(b))) - 0f64.max(axis(a).min(axis(b)));
    (shared >= (1. + tangent * tangent).sqrt())
        .then_some(Equation { terms: vec![(c, [y, -x]), (i, [-y, x])], rhs: 1.001 * gap.signum() - gap })
}

// Recheck the lattice bearings after fitting the names. Work on physical
// runs, so a bundle remains one track and a crossing can split either run.
fn corridor_bound(g: &Graph, p: &[Point], edges: &[Vec<usize>], check_angles: bool) -> Option<Equation> {
    let mut runs = Vec::new();
    for (i, ids) in edges.iter().enumerate() {
        for &[a, b] in ids.array_windows() {
            runs.push((p[a][0].min(p[b][0]), p[a][0].max(p[b][0]), i, [a, b]));
        }
    }
    runs.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    let mut gaps = Vec::new();
    let mut approaches = Vec::new();
    for (k, &(_, end, i, [a, b])) in runs.iter().enumerate() {
        for &(start, _, j, [c, d]) in &runs[k + 1..] {
            if start >= end + 1. {
                break;
            }
            if p[a][1].min(p[b][1]) >= p[c][1].max(p[d][1]) + 1.
                || p[c][1].min(p[d][1]) >= p[a][1].max(p[b][1]) + 1.
                || g.edges[i].lines.iter().any(|line| g.edges[j].lines.contains(line))
            {
                continue;
            }
            if let Some(([x, y], gap)) = parallel_gap([p[a], p[b]], [p[c], p[d]]) {
                gaps.push(Equation { terms: vec![(a, [-x, -y]), (c, [x, y])], rhs: 1.001 * gap.signum() - gap });
            } else if check_angles && gaps.is_empty() {
                approaches.extend(approach(g, p, [a, b], [c, d]).or_else(|| approach(g, p, [c, d], [a, b])));
            }
        }
    }
    let bounds = if gaps.is_empty() { approaches } else { gaps };
    bounds.into_iter().max_by(|a, b| a.rhs.abs().total_cmp(&b.rhs.abs()))
}

// Keep the crossing repair first. Compaction needs the original ports,
// so only reconsider station turns during the full layout pass.
pub(super) fn repair_folds(g: &Graph, r: &Routed, collapse: bool, fix_rings: bool) -> Option<Routed> {
    let turns = folds(g, |i| &r.paths[i]);
    if turns.is_empty() {
        if collapse || fix_rings {
            return None;
        }
        // Large maps still have a page projection to choose. Moving
        // those runs early can change the projection and its spacing.
        if !g.local_refinements() {
            return None;
        }
        return station_folds(g, r).or_else(|| move_turns(g, r, &BTreeMap::new(), Scope::Corridor { floor: 1. }));
    }
    // Rigid loops can couple distant folds. Bound the extra solves and
    // keep independent repairs when their combined constraints conflict.
    let target = if collapse { 0. } else { 1.001 };
    let lengths = turns.iter().map(|&turn| (turn, target)).collect();
    let scope = Scope::Crossing { fix_rings };
    if let Some(fixed) = move_turns(g, r, &lengths, scope) {
        return Some(fixed);
    }
    if turns.len() == 1 {
        return None;
    }
    let mut fixed = None;
    for turn in turns.into_iter().take(4) {
        let length = BTreeMap::from([(turn, target)]);
        if let Some(next) = move_turns(g, fixed.as_ref().unwrap_or(r), &length, scope) {
            fixed = Some(next);
        }
    }
    fixed
}

// Once the spacing is settled, a return can span a complete edge, or
// start at a crossing more than a cell from the next corner. Try one
// pair at a time, letting the straight approaches slide together.
pub(crate) fn final_turns(g: &Graph, r: &Routed, mut accept: impl FnMut(&Routed) -> bool) {
    let Ok(adj) = rotation(g, &r.at) else { return };
    let Some(pitch) = hop_pitch(g, r, &adj) else { return };
    let rings: BTreeSet<_> = circuits(g).into_iter().flatten().collect();
    let mut straight = Vec::new();
    let mut open = BTreeSet::new();
    for (i, edge) in g.edges.iter().enumerate() {
        let [a, b] = edge.ends;
        let path = &r.paths[i];
        if rings.contains(&a) && rings.contains(&b) {
            continue;
        }
        let free = |v, dir| free_port(g, r, &adj, i, v, dir);
        let turns = |v, line| turning_exits(g, r, &adj, v, i, line);
        if let [p, q] = path.as_slice() {
            let len = crate::shape::distance(*p, *q);
            if len > pitch.max(3.) + 1e-8 {
                continue;
            }
            'lines: for &line in &edge.lines {
                for first in turns(a, line) {
                    for last in turns(b, line) {
                        if len < pitch - 1e-8 {
                            open.insert((i, 0));
                        }
                        let left = exit(g, r, a, first);
                        let right = exit(g, r, b, last);
                        if gap(left, right) == 4 && free(a, right) && free(b, left) {
                            let q = next_point(g, r, b, last);
                            let dir = std::array::from_fn(|k| q[k] - r.at[b][k]);
                            straight.push(((i, 0), len, Some((i, dir))));
                            break 'lines;
                        }
                    }
                }
            }
        } else if let [_, bend, _] = path.as_slice() {
            for (side, &v) in edge.ends.iter().enumerate() {
                let len = crate::shape::distance(r.at[v], *bend);
                let new = bearing(*bend, r.at[edge.ends[1 - side]]);
                if edge
                    .lines
                    .iter()
                    .any(|&line| turns(v, line).any(|j| len < pitch - 1e-8 || len <= 3. && gap(new, exit(g, r, v, j)) == 4))
                {
                    if free(v, new) {
                        straight.push(((i, side), 0., None));
                    }
                    if len < pitch - 1e-8 {
                        open.insert((i, side));
                    }
                }
            }
        }
    }
    let mut open: Vec<_> = open.into_iter().collect();
    let span = |&(i, side): &(usize, usize)| crate::shape::distance(r.paths[i][side], r.paths[i][side + 1]);
    open.sort_by(|a, b| span(a).total_cmp(&span(b)));
    // The edited interval can itself contribute to the new median.
    let targets = straight.into_iter().chain(open.into_iter().map(|key| (key, pitch + 2. * PAD, None)));
    for (key, target, align) in targets.take(6) {
        let lengths = BTreeMap::from([(key, target)]);
        let opening = target > 0. && align.is_none();
        // Protect neighbouring intervals first when opening a gap. A
        // rotation may need slack in several approaches to a busy stop.
        let floors = if opening { [pitch, ARM + PAD] } else { [ARM + PAD, pitch] };
        for floor in floors {
            let scope = Scope::Final { floor, align };
            let Some(fixed) = move_turns(g, r, &lengths, scope) else { continue };
            if opening && hop_pitch(g, &fixed, &adj).is_none_or(|p| p > target + 1e-8) {
                continue;
            }
            if accept(&fixed) {
                return;
            }
        }
    }
}

pub(crate) fn open_corridor(g: &Graph, r: &Routed) -> Option<Routed> {
    let try_gap = |floor| move_turns(g, r, &BTreeMap::new(), Scope::Corridor { floor });
    try_gap(1.).or_else(|| {
        // The initial projection can pin the ends of a short diagonal to
        // two incompatible lengths. Retry with the crossing arm minimum.
        if g.local_refinements() {
            try_gap(0.25)
        } else {
            None
        }
    })
}

#[derive(Clone, Copy)]
enum Scope<'a> {
    Corridor { floor: f64 },
    Crossing { fix_rings: bool },
    Local(f64, &'a BTreeSet<usize>),
    Final { floor: f64, align: Option<(usize, Point)> },
}

// Project displacements rather than absolute positions. A zero target
// removes the adjacent bend. Only a complete return may rotate an edge.
fn move_turns(g: &Graph, r: &Routed, lengths: &BTreeMap<(usize, usize), f64>, scope: Scope<'_>) -> Option<Routed> {
    let opening = matches!(scope, Scope::Corridor { .. });
    let align = match scope {
        Scope::Final { align, .. } => align,
        _ => None,
    };
    let collapse = lengths.values().any(|&length| length == 0.);
    let mut p = r.at.clone();
    let mut edges = Vec::new();
    let mut equations = Vec::new();
    let mut bounds = Vec::new();
    for (i, (edge, path)) in g.edges.iter().zip(&r.paths).enumerate() {
        let mut ids = vec![edge.ends[0]];
        for &bend in &path[1..path.len() - 1] {
            ids.push(p.len());
            p.push(bend);
        }
        ids.push(edge.ends[1]);
        let mut hop = Vec::new();
        let mut total = 0.;
        for (side, pair) in ids.windows(2).enumerate() {
            let (a, b) = (pair[0], pair[1]);
            let len = crate::shape::distance(p[a], p[b]);
            let [dx, dy] = std::array::from_fn(|k| p[b][k] - p[a][k]);
            let ([x, y], offset, len) = if let Some((_, dir)) = align.filter(|&(e, _)| e == i) {
                let [x, y] = dir.map(|d| d / crate::math::hypot(dir[0], dir[1]));
                ([x, y], dx * y - dy * x, dx * x + dy * y)
            } else {
                ([dx / len, dy / len], 0., len)
            };
            equations.push(Equation { terms: vec![(a, [y, -x]), (b, [-y, x])], rhs: offset });
            let terms = vec![(a, [-x, -y]), (b, [x, y])];
            if matches!(scope, Scope::Local(..)) {
                hop.extend_from_slice(&terms);
                total += len;
            }
            if let Some(&target) = lengths.get(&(i, side)) {
                equations.push(Equation { terms, rhs: target - len });
            } else {
                let floor = match scope {
                    Scope::Corridor { floor } => floor,
                    Scope::Final { floor, .. } if path.len() == 2 && edge.ends.iter().all(|&v| g.nodes[v].station.is_some()) => {
                        floor
                    }
                    Scope::Final { .. } => ARM + PAD,
                    Scope::Local(..) if path.len() == 3 => ARM + PAD,
                    _ => 0.25,
                };
                bounds.push(Equation { terms, rhs: len.min(floor) - len });
            }
        }
        if let Scope::Local(pitch, rings) = scope {
            // Slide a lone short arm within its hop where possible.
            // Merging a pair must not squeeze out the neighbouring stops.
            let targets = [0, 1].map(|side| lengths.get(&(i, side)).copied());
            if targets.contains(&Some(ARM + PAD))
                && targets.contains(&None)
                && total >= 2. * (ARM + PAD)
                && !edge.ends.iter().all(|v| rings.contains(v))
            {
                equations.push(Equation { terms: hop, rhs: 0. });
            } else if edge.ends.iter().all(|&v| g.nodes[v].station.is_some()) {
                bounds.push(Equation { terms: hop, rhs: total.min(pitch * 0.5) - total });
            }
        }
        edges.push(ids);
    }
    if opening {
        // Clear the closest approach first. Making every lower bound
        // an equality can pin two overlapping runs to conflicting gaps.
        equations.push(corridor_bound(g, &p, &edges, true)?);
    }
    if collapse && matches!(scope, Scope::Crossing { fix_rings: false }) {
        for v in circuits(g).into_iter().flatten() {
            for axis in [[1., 0.], [0., 1.]] {
                equations.push(Equation { terms: vec![(v, axis)], rhs: 0. });
            }
        }
    } else if matches!(scope, Scope::Crossing { fix_rings: true } | Scope::Final { .. } | Scope::Corridor { .. }) {
        // Only circuits with eight actual stops can have a fitted octagon.
        let stops: BTreeSet<_> = circuits(g)
            .into_iter()
            .filter(|ring| !opening || ring.iter().filter(|&&v| g.nodes[v].station.is_some()).count() >= 8)
            .flatten()
            .collect();
        let mut fixed = stops.clone();
        for (edge, points) in g.edges.iter().zip(&edges) {
            if edge.ends.iter().all(|v| stops.contains(v)) {
                fixed.extend(points.iter().copied());
            }
        }
        for v in fixed {
            for axis in [[1., 0.], [0., 1.]] {
                equations.push(Equation { terms: vec![(v, axis)], rhs: 0. });
            }
        }
    }
    for [a, b] in walks(g).filter(|_| !opening) {
        if matches!(scope, Scope::Final { .. })
            && lengths.keys().any(|&(e, _)| g.edges[e].ends.contains(&a) || g.edges[e].ends.contains(&b))
        {
            // A rigid walk can pin the short arm. Keep the walking
            // direction and its usable length range, then check clearance
            // again with the labels in place.
            let len = crate::shape::distance(p[a], p[b]);
            let [x, y] = std::array::from_fn(|k| (p[b][k] - p[a][k]) / len);
            equations.push(Equation { terms: vec![(a, [y, -x]), (b, [-y, x])], rhs: 0. });
            bounds.push(Equation { terms: vec![(a, [-x, -y]), (b, [x, y])], rhs: len.min(1.) - len });
            bounds.push(Equation { terms: vec![(a, [x, y]), (b, [-x, -y])], rhs: len - len.max(2.) });
            continue;
        }
        for [x, y] in [[1., 0.], [0., 1.]] {
            equations.push(Equation { terms: vec![(a, [x, y]), (b, [-x, -y])], rhs: 0. });
        }
    }
    if let Scope::Local(_, rings) = scope {
        // A repair can slide the neighbouring stops, but must not pull
        // a distant trunk sideways or move the corners of a fitted ring.
        let mut touched = vec![false; g.nodes.len()];
        for &(i, _) in lengths.keys() {
            for v in g.edges[i].ends {
                touched[v] = true;
            }
        }
        let mut mobile = vec![false; p.len()];
        for (edge, ids) in g.edges.iter().zip(&edges) {
            if edge.ends.iter().any(|&v| touched[v]) {
                for &i in ids {
                    mobile[i] = i < g.nodes.len() || !edge.ends.iter().all(|v| rings.contains(v));
                }
            }
        }
        for eq in equations.iter_mut().chain(&mut bounds) {
            eq.terms.retain(|&(v, _)| mobile[v]);
        }
        equations.retain(|eq| !eq.terms.is_empty() || eq.rhs != 0.);
    }
    let mut shifts = vec![[0.; 2]; p.len()];
    // Activate one violated bound at a time. A nearby segment already
    // shorter than its minimum must not get shorter.
    for _ in 0..24 {
        if !project(&equations, &mut shifts) {
            return None;
        }
        if let Some(i) = bounds.iter().position(|b| b.value(&shifts) + 1e-8 < b.rhs) {
            equations.push(bounds.swap_remove(i));
            continue;
        }
        if opening {
            // An opened gap can bring previously disjoint runs abreast.
            let next: Vec<Point> = p.iter().zip(&shifts).map(|(a, b)| [a[0] + b[0], a[1] + b[1]]).collect();
            if let Some(mut eq) = corridor_bound(g, &next, &edges, false) {
                eq.rhs += eq.value(&shifts);
                equations.push(eq);
                continue;
            }
        }
        break;
    }
    if equations.iter().any(|e| (e.value(&shifts) - e.rhs).abs() > 1e-8) || bounds.iter().any(|b| b.value(&shifts) + 1e-8 < b.rhs)
    {
        return None;
    }
    for (point, shift) in p.iter_mut().zip(shifts) {
        *point = std::array::from_fn(|k| point[k] + shift[k]);
    }
    let adj = rotation(g, &r.at).ok()?;
    // Use the same long-walk threshold as choose_spacing. A short walk
    // across a corridor may turn, but must not become a long transfer.
    if opening
        && walks(g).any(|[a, b]| crate::shape::distance(p[a], p[b]) > crate::shape::distance(r.at[a], r.at[b]).max(2.5) + 1e-8)
    {
        return None;
    }
    if collapse {
        for (&(i, side), &length) in lengths {
            if length != 0. {
                continue;
            }
            let v = g.edges[i].ends[side];
            let target = angle(p[v], p[other(g, i, v)]);
            for &j in &adj[v] {
                if i == j {
                    continue;
                }
                let path = &edges[j];
                let q = if path[0] == v { path[1] } else { path[path.len() - 2] };
                if crate::math::cos(target - angle(p[v], p[q])) > 0.999 {
                    return None;
                }
            }
            edges[i].remove(1);
        }
    }
    // The lattice clearance check treats a stop as a point. Collapsing
    // a bend must also leave space for its marker before fitting labels.
    if collapse {
        for (edge, ids) in g.edges.iter().zip(&edges) {
            let minimum = 0.2 + 0.08 * edge.lines.len() as f64;
            for pair in ids.windows(2) {
                let [x, y] = p[pair[0]];
                let dx = p[pair[1]][0] - x;
                let dy = p[pair[1]][1] - y;
                for (v, node) in g.nodes.iter().enumerate() {
                    if node.station.is_none() || edge.ends.contains(&v) {
                        continue;
                    }
                    let (a, b) = (p[v][0] - x, p[v][1] - y);
                    let t = ((a * dx + b * dy) / (dx * dx + dy * dy)).clamp(0., 1.);
                    if crate::math::hypot(a - t * dx, b - t * dy) <= minimum + 1e-8 {
                        return None;
                    }
                }
            }
        }
    }
    if !clear(&p, &edges, &adj) {
        return None;
    }
    let paths = edges.iter().map(|ids| ids.iter().map(|&i| p[i]).collect()).collect();
    p.truncate(g.nodes.len());
    Some(Routed { at: p, paths })
}

pub(super) fn equalize(
    g: &Graph,
    adj: &[Vec<usize>],
    rings: &[Vec<usize>],
    r: &mut Routed,
    keep_crosses: bool,
    symmetric: bool,
) -> bool {
    let mut p = r.at.clone();
    let mut equations = Vec::new();
    let mut short = Vec::new();
    let mut edges = Vec::new();
    for (e, path) in g.edges.iter().zip(&r.paths) {
        let [a, b] = e.ends;
        let mut nodes = vec![a];
        for &bend in &path[1..path.len() - 1] {
            nodes.push(p.len());
            p.push(bend);
        }
        nodes.push(b);
        for s in nodes.windows(2) {
            let [u, v] = [s[0], s[1]];
            let len = crate::shape::distance(p[u], p[v]);
            let [x, y] = std::array::from_fn(|k| (p[v][k] - p[u][k]) / len);
            equations.push(Equation { terms: vec![(u, [y, -x]), (v, [-y, x])], rhs: 0. });
            short.push(Equation { terms: vec![(u, [-x, -y]), (v, [x, y])], rhs: len.min(0.45) });
        }
        edges.push(nodes);
    }
    // A station with all four axial arms has no horizontal or vertical
    // access to a nearby grid cell. Keep it directly on the lattice so
    // a later extension can use a vacant diagonal direction.
    if keep_crosses {
        for (i, es) in adj.iter().enumerate() {
            if es.len() < 4 || g.nodes[i].station.is_none() || rings.iter().any(|ring| ring.contains(&i)) {
                continue;
            }
            let mut axes = 0;
            for &e in es {
                let path = &r.paths[e];
                let q = path[if g.edges[e].ends[0] == i { 1 } else { path.len() - 2 }];
                let d = ((angle(p[i], q) / std::f64::consts::FRAC_PI_4).round() as i32).rem_euclid(8);
                axes |= 1 << d;
            }
            if axes & 0x55 == 0x55 {
                equations.push(Equation { terms: vec![(i, [1., 0.])], rhs: p[i][0] });
                equations.push(Equation { terms: vec![(i, [0., 1.])], rhs: p[i][1] });
            }
        }
    }
    let mut trims = Vec::new();
    let mut intervals = Vec::new();
    for ring in rings {
        let mut outline = Vec::new();
        let mut terms = Vec::new();
        let mut perimeter = 0.;
        let start = intervals.len();
        for (i, &v) in ring.iter().enumerate() {
            let w = ring[(i + 1) % ring.len()];
            let Some(e) = adj[v].iter().copied().find(|&e| other(g, e, v) == w) else {
                return false;
            };
            let ids = &edges[e];
            if ids[0] == v {
                outline.extend_from_slice(&ids[..ids.len() - 1]);
            } else {
                outline.extend(ids[1..].iter().rev().copied());
            }
            for s in edges[e].windows(2) {
                let [a, b] = [s[0], s[1]];
                let len = crate::shape::distance(p[a], p[b]);
                let [x, y] = std::array::from_fn(|k| (p[b][k] - p[a][k]) / len);
                terms.push((a, [-x, -y]));
                terms.push((b, [x, y]));
                perimeter += len;
            }
            if g.nodes[w].station.is_some() {
                intervals.push(Equation { terms: std::mem::take(&mut terms), rhs: 0. });
            }
        }
        // Each diagonal cuts the same distance off its two adjacent
        // sides. A crossing in the middle of a cut is not a corner.
        let n = outline.len();
        let diagonal = |i: usize| {
            let a = p[outline[i % n]];
            let b = p[outline[(i + 1) % n]];
            (a[0] - b[0]).abs() > 1e-8 && (a[1] - b[1]).abs() > 1e-8
        };
        let mut cuts = Vec::new();
        for i in 0..n {
            if diagonal(i) && !diagonal(i + n - 1) {
                let j = (i + 1..i + n).find(|&j| !diagonal(j)).unwrap_or(i);
                let (a, b) = (outline[i], outline[j % n]);
                let sign = (p[b][0] - p[a][0]).signum();
                cuts.push([(a, [-sign, 0.]), (b, [sign, 0.])]);
            }
        }
        if cuts.len() == 4 {
            for pair in cuts.windows(2) {
                let mut terms = pair[0].to_vec();
                terms.extend(pair[1].map(|(i, [x, y])| (i, [-x, -y])));
                trims.push(Equation { terms, rhs: 0. });
            }
        }
        let mean = perimeter / (intervals.len() - start) as f64;
        for eq in &mut intervals[start..] {
            eq.rhs = mean;
        }
    }
    equations.extend(intervals);
    // If this leaves no feasible projection, the relaxed pass
    // still retains equal stop intervals and all segment bearings.
    if symmetric {
        limit_detours(g, adj, &edges, &p, &mut short);
        equations.extend(trims);
    }
    // Activate lower bounds only where the projection would
    // collapse a segment or reverse its direction.
    for _ in 0..8 {
        if !project(&equations, &mut p) {
            return false;
        }
        let before = equations.len();
        let mut remaining = Vec::new();
        for constraint in short {
            if constraint.value(&p) + 1e-8 < constraint.rhs {
                equations.push(constraint);
            } else {
                remaining.push(constraint);
            }
        }
        if before == equations.len() {
            if equations.iter().any(|eq| !(0.0..1e-9).contains(&(eq.value(&p) - eq.rhs).abs())) || !clear(&p, &edges, adj) {
                return false;
            }
            r.at.copy_from_slice(&p[..g.nodes.len()]);
            for (path, nodes) in r.paths.iter_mut().zip(edges) {
                for (q, v) in path.iter_mut().zip(nodes) {
                    *q = p[v];
                }
            }
            return true;
        }
        short = remaining;
    }
    false
}

#[test]
fn detour_limit_spans_a_crossing_with_reversed_edges() {
    use crate::graph::{Edge, Node};
    let mut g = Graph::default();
    let at = vec![[0., 0.], [2., 2.], [1., 1.], [3., -1.], [2., 0.]];
    for (v, &p) in at.iter().enumerate() {
        g.nodes.push(Node { station: (v < 4).then_some(v), at: p, lines: vec![v / 2] });
    }
    for v in 0..4 {
        g.edges.push(Edge { ends: [4, v], lines: vec![v / 2] });
    }
    let adj = rotation(&g, &at).unwrap();
    let paths = (0..4).map(|v| vec![at[4], at[v]]).collect();
    let mut r = Routed { at, paths };
    assert!(equalize(&g, &adj, &[], &mut r, false, true));
    let [x, y] = std::array::from_fn(|k| (r.at[0][k] - r.at[1][k]).abs());
    let shortest = x.max(y) + (SQRT_2 - 1.) * x.min(y);
    let length = crate::shape::distance(r.at[0], r.at[4]) + crate::shape::distance(r.at[4], r.at[1]);
    assert!(length <= 1.2 * shortest + 1e-8);
}
