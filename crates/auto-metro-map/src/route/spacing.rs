use super::*;
use std::collections::BTreeSet;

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
            let bearing = |a, b| ((angle(a, b) / std::f64::consts::FRAC_PI_4).round() as i32).rem_euclid(8);
            if bearing(path[2 - 2 * side], path[1]) == bearing(crossing, q) {
                turns.push((i, side));
                break;
            }
        }
    }
    turns
}

// Project displacements rather than absolute positions. Every surviving
// segment retains its bearing. Keep the ring fixed during routing and preserve walk vectors.
// Before spacing a fold can disappear. Afterwards the spacing contract
// fixes the ports, so lengthen the middle run instead.
pub(super) fn repair_folds(g: &Graph, r: &Routed, collapse: bool, fix_rings: bool) -> Option<Routed> {
    let turns = folds(g, |i| &r.paths[i]);
    if turns.is_empty() {
        return None;
    }
    // Rigid loops can couple distant folds. Bound the extra solves and
    // keep independent repairs when their combined constraints conflict.
    if let Some(fixed) = move_turns(g, r, &turns, collapse, fix_rings) {
        return Some(fixed);
    }
    if turns.len() == 1 {
        return None;
    }
    let mut fixed = None;
    for turn in turns.into_iter().take(4) {
        if let Some(next) = move_turns(g, fixed.as_ref().unwrap_or(r), &[turn], collapse, fix_rings) {
            fixed = Some(next);
        }
    }
    fixed
}

fn move_turns(g: &Graph, r: &Routed, turns: &[(usize, usize)], collapse: bool, fix_rings: bool) -> Option<Routed> {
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
        for (side, pair) in ids.windows(2).enumerate() {
            let (a, b) = (pair[0], pair[1]);
            let len = crate::shape::distance(p[a], p[b]);
            let [x, y] = std::array::from_fn(|k| (p[b][k] - p[a][k]) / len);
            equations.push(Equation { terms: vec![(a, [y, -x]), (b, [-y, x])], rhs: 0. });
            let terms = vec![(a, [-x, -y]), (b, [x, y])];
            if turns.contains(&(i, side)) {
                equations.push(Equation { terms, rhs: if collapse { -len } else { 1.001 - len } });
            } else {
                bounds.push(Equation { terms, rhs: len.min(0.25) - len });
            }
        }
        edges.push(ids);
    }
    if collapse {
        for v in circuits(g).into_iter().flatten() {
            for axis in [[1., 0.], [0., 1.]] {
                equations.push(Equation { terms: vec![(v, axis)], rhs: 0. });
            }
        }
    } else if fix_rings {
        let stops: BTreeSet<_> = circuits(g).into_iter().flatten().collect();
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
    for [a, b] in walks(g) {
        for [x, y] in [[1., 0.], [0., 1.]] {
            equations.push(Equation { terms: vec![(a, [x, y]), (b, [-x, -y])], rhs: 0. });
        }
    }
    let mut shifts = vec![[0.; 2]; p.len()];
    // Activate one violated bound at a time. A nearby segment that
    // was already shorter than a quarter cell must not get shorter.
    for _ in 0..24 {
        if !project(&equations, &mut shifts) {
            return None;
        }
        let Some(i) = bounds.iter().position(|b| b.value(&shifts) + 1e-8 < b.rhs) else { break };
        equations.push(bounds.swap_remove(i));
    }
    if equations.iter().any(|e| (e.value(&shifts) - e.rhs).abs() > 1e-8) || bounds.iter().any(|b| b.value(&shifts) + 1e-8 < b.rhs)
    {
        return None;
    }
    for (point, shift) in p.iter_mut().zip(shifts) {
        *point = std::array::from_fn(|k| point[k] + shift[k]);
    }
    let adj = rotation(g, &r.at).ok()?;
    if collapse {
        for &(i, side) in turns {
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
