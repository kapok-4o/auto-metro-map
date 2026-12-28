//! Place junctions on a lattice, then interpolate the stops between them.
//! Ring stops can move by fractions of a cell to equalize arc lengths.
//! Their incident segments keep the bearings chosen on the lattice.
//!
//! A shortest octilinear path consists of an axial and a diagonal run, in
//! either order. Keeping both choices local to a move lets a junction change
//! its outgoing directions even when its neighbours stay put.

use crate::{
    graph::Graph,
    model::{Error, Options, Point},
};
use std::f64::consts::SQRT_2;

#[derive(Clone, Debug, Default)]
pub struct Routed {
    /// Position of every node, in grid cells.
    pub at: Vec<Point>,
    /// Course of every edge, from `ends[0]` to `ends[1]`.
    pub paths: Vec<Vec<Point>>,
}

/// Keep the geographical rotation system, even when targets coincide.
/// Crossings must already be nodes. A denser lattice can resolve a
/// positioning conflict, but cannot change a nonplanar rotation system.
pub fn lay_out(graph: &Graph, targets: &[Point], options: &Options) -> Result<Routed, Error> {
    let rotation = rotation(graph, targets)?;
    let mut rings = Vec::new();
    for mut ring in circuits(graph) {
        if ring.iter().all(|&v| rotation[v].len() == 2) {
            continue;
        }
        let n = ring.len();
        let area: f64 = (0..n)
            .map(|i| {
                let [x, y] = graph.nodes[ring[i]].at;
                let [a, b] = graph.nodes[ring[(i + 1) % n]].at;
                x * b - a * y
            })
            .sum();
        if area < 0. {
            ring.reverse();
        }
        if let Some(first) = ring.iter().position(|&v| graph.nodes[v].station.is_some()) {
            ring.rotate_left(first);
            rings.push(ring);
        }
    }
    let mut rng = Random(0x94d0_49bb_1331_11eb);
    if !rings.is_empty() {
        let mut regular = None;
        // With two forced corners a coarse grid has little freedom to
        // repair conflicts. Try another move order before changing scale.
        let crowded = rings.iter().any(|ring| corner_modes(graph, &rotation, ring).iter().filter(|m| !m[0]).count() >= 2);
        let scales = if crowded { [2.5, 2.5, 3., 2., 1.75, 1.5] } else { [2.5, 2., 1.5, 1.75, 3., 2.75] };
        for scale in scales {
            let mesh = Mesh::new(graph, targets, &rotation, &rings, scale);
            let mut drawing = Drawing::new(&mesh, scale);
            if crowded {
                // Trains and walks on a ring with forced corners have
                // fewer free directions. Allow larger uphill moves early.
                drawing.heat *= 1.5;
            }
            if !mesh.pins.iter().any(Option::is_some) {
                continue;
            }
            if drawing.solve(&mut rng) {
                let mut r = drawing.expand(graph);
                // The lattice is already legal. If exact arc lengths
                // would introduce a contact, try a different resolution
                // before falling back to its rounded stop positions.
                if equalize(graph, &rotation, &rings, &mut r, true) || equalize(graph, &rotation, &rings, &mut r, false) {
                    return Ok(r);
                }
                regular.get_or_insert(r);
            }
        }
        if let Some(r) = regular {
            return Ok(r);
        }
    }
    let mesh = Mesh::new(graph, targets, &rotation, &[], 1.);
    for scale in [1., 2., 1.5, 3., 4.] {
        let mut drawing = Drawing::new(&mesh, scale);
        if drawing.solve(&mut rng) {
            let mut routed = drawing.expand(graph);
            // Leave room for names on both sides of a busy junction.
            // An integral multiplier preserves the lattice and relative
            // spacing. Leave linked stops at their searched distances:
            // the spacing stage can make room locally for their names.
            if drawing.stage == Stage::Finish
                && graph.links.is_empty()
                && rotation.iter().any(|es| es.len() >= 3)
                && options.text_size.is_finite()
            {
                // With all eight rays occupied, there is no free
                // direction for a label leader at the junction.
                let room = if rotation.iter().any(|es| es.len() == 8) { 16. } else { 8. };
                let factor = (room * options.text_size / scale).ceil().clamp(1., 4.);
                for p in routed.at.iter_mut().chain(routed.paths.iter_mut().flatten()) {
                    *p = p.map(|x| x * factor);
                }
            }
            return Ok(routed);
        }
    }
    Ok(unfold(graph, &rotation))
}

// Cut every non-tree edge into two leaves. In a planar rotation the
// leaves of each cut form a non-interleaving pair on the tree boundary.
// Give each subtree a separate strip and close the pairs above the root.
// This costs more bends than the local search, but needs no free cells
// in an existing drawing and does not depend on geographical separation.
fn unfold(g: &Graph, adj: &[Vec<usize>]) -> Routed {
    let n = adj.len();
    let mut parent = vec![None; n];
    let mut depth = vec![0usize; n];
    let mut order = Vec::new();
    let mut children = adj.to_vec();
    let mut seen = vec![false; n];
    for root in 0..n {
        if seen[root] {
            continue;
        }
        seen[root] = true;
        let mut next = order.len();
        order.push(root);
        while next < order.len() {
            let v = order[next];
            next += 1;
            if let Some(e) = parent[v] {
                let row = &mut children[v];
                // Start immediately clockwise of the incoming (south) ray.
                let i = row.iter().position(|&k| k == e).unwrap_or(0);
                row.rotate_left(i + 1);
                row.pop();
            }
            for &e in &children[v] {
                let w = other(g, e, v);
                if !seen[w] {
                    seen[w] = true;
                    depth[w] = depth[v] + 1;
                    parent[w] = Some(e);
                    order.push(w);
                }
            }
        }
    }
    let mut width = vec![0.; n];
    for &v in order.iter().rev() {
        let mut span: f64 = 0.;
        for &e in &children[v] {
            let w = other(g, e, v);
            span += if parent[w] == Some(e) { width[w] } else { 16. };
        }
        width[v] = span.max(16.);
    }
    let mut at = vec![[0.; 2]; n];
    let mut paths: Vec<Vec<Point>> = vec![Vec::new(); g.edges.len()];
    let mut left = vec![0.; n];
    let ceiling = -20. * (depth.iter().copied().max().unwrap_or(0) + 1) as f64;
    let mut offset = 0.;
    for &v in &order {
        if parent[v].is_none() {
            left[v] = offset;
            offset += width[v];
        }
        let x = left[v] + width[v] * 0.5;
        let y = -20. * depth[v] as f64;
        at[v] = [x, y];
        let mut column = left[v];
        let count = children[v].len();
        let ports = tree_ports(g, adj, v, parent[v]);
        for (i, &e) in children[v].iter().enumerate() {
            let w = other(g, e, v);
            let child = parent[w] == Some(e);
            let span = if child { width[w] } else { 16. };
            if child {
                left[w] = column;
            }
            let dest = column + span * 0.5;
            column += span;
            // Fan out to eight distinct upward rays. The south ray is
            // available to a child edge only at a root of degree eight.
            let port = ports[i];
            let dx = port as f64 - 4.;
            let side = dx.signum();
            let mut arm = vec![at[v]];
            match port {
                0 => arm.extend([[x, y + 2.], [x - 3., y + 2.], [x - 4., y + 1.]]),
                1 | 7 => arm.extend([[x + side, y + 1.], [x + 2. * side, y + 1.], [x + dx, y]]),
                2 | 6 => arm.extend([[x + side, y], [x + dx, y - 1.]]),
                3 | 5 => arm.push([x + dx, y - 1.]),
                _ => {}
            }
            // The outermost arm turns first, clearing the vertical
            // lanes of all the arms that still need to turn that way.
            if dest != x + dx {
                let lane = if dest < x + dx { i } else { count - 1 - i };
                let h = y - 3. - lane as f64;
                arm.extend([[x + dx, h], [dest, h]]);
            }
            if child {
                arm.push([dest, y - 20.]);
            } else if paths[e].is_empty() {
                arm.push([dest, -1.]);
                paths[e] = arm;
                continue;
            } else {
                let mut first = std::mem::take(&mut paths[e]);
                let [from, _] = first.pop().unwrap_or([dest, 0.]);
                let h = ceiling - (from - dest).abs();
                arm.extend([[dest, h], [from, h]]);
                arm.extend(first.into_iter().rev());
            }
            if g.edges[e].ends[0] != v {
                arm.reverse();
            }
            paths[e] = arm;
        }
    }
    Routed { at, paths }
}

fn tree_ports(g: &Graph, adj: &[Vec<usize>], v: usize, parent: Option<usize>) -> Vec<usize> {
    let n = adj[v].len();
    let mut junction = Junction::default();
    junction.ends.resize(n, End::default());
    junction.continuations(g, adj, v);
    let first = adj[v].iter().position(|&e| Some(e) == parent).unwrap_or(0);
    let mut best = Vec::new();
    let mut minimum = f64::INFINITY;
    for mask in 0u16..256 {
        if mask.count_ones() as usize != n || (parent.is_some() && mask & 1 == 0) {
            continue;
        }
        let mut dirs = [0; 8];
        let mut cost = 0.;
        let mut ports = Vec::new();
        for (k, i) in (0..8).filter(|&i| mask & (1 << i) != 0).enumerate() {
            dirs[(first + k) % n] = ((i + 2) % 8) as u8;
            if i != 0 || parent.is_none() {
                cost += (i as f64 - 4.).abs() * 0.1;
                ports.push(i);
            }
        }
        cost += junction.cost(dirs, Stage::Repair).score();
        if cost < minimum {
            minimum = cost;
            best = ports;
        }
    }
    best
}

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

fn equalize(g: &Graph, adj: &[Vec<usize>], rings: &[Vec<usize>], r: &mut Routed, keep_crosses: bool) -> bool {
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
    let mut intervals = Vec::new();
    for ring in rings {
        let mut terms = Vec::new();
        let mut perimeter = 0.;
        let start = intervals.len();
        for (i, &v) in ring.iter().enumerate() {
            let w = ring[(i + 1) % ring.len()];
            let Some(e) = adj[v].iter().copied().find(|&e| other(g, e, v) == w) else {
                return false;
            };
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
        let mean = perimeter / (intervals.len() - start) as f64;
        for eq in &mut intervals[start..] {
            eq.rhs = mean;
        }
    }
    equations.extend(intervals);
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

// A completely collapsed target cloud carries no directions. Recover
// an initial spacing from the geographical embedding in that case.
fn geographic_seed(g: &Graph) -> Option<Vec<Point>> {
    let mut hops: Vec<_> = g
        .edges
        .iter()
        .map(|e| {
            let [a, b] = e.ends.map(|i| g.nodes[i].at);
            (a[0] - b[0]).hypot(a[1] - b[1])
        })
        .filter(|d| d.is_finite() && *d > 0.)
        .collect();
    if hops.is_empty() {
        return None;
    }
    let k = hops.len() / 2;
    let unit = *hops.select_nth_unstable_by(k, f64::total_cmp).1;
    let base: Point = std::array::from_fn(|k| g.nodes.iter().map(|v| v.at[k]).fold(f64::INFINITY, f64::min));
    Some(g.nodes.iter().map(|v| std::array::from_fn(|k| ((v.at[k] - base[k]) / unit).min(1000000.))).collect())
}

// A single very short hop can make the shape stage enlarge the whole
// city. Keep a local move comparable to a typical hop in either extreme.
fn spread(g: &Graph, targets: &[Point]) -> Vec<Point> {
    let mut targets: Vec<_> = targets.iter().map(|p| p.map(|x| x.clamp(-1000000., 1000000.))).collect();
    let mut lengths: Vec<_> = g
        .edges
        .iter()
        .map(|e| {
            let [a, b] = e.ends.map(|i| targets[i]);
            (a[0] - b[0]).hypot(a[1] - b[1])
        })
        .collect();
    if !lengths.is_empty() {
        let k = lengths.len() / 2;
        let typical = *lengths.select_nth_unstable_by(k, f64::total_cmp).1;
        if typical < 1e-8 {
            if let Some(seed) = geographic_seed(g) {
                return seed;
            }
        }
        if !(0.8..=2.0).contains(&typical) {
            let centre: Point = std::array::from_fn(|i| targets.iter().map(|p| p[i]).sum::<f64>() / targets.len() as f64);
            for p in &mut targets {
                *p = std::array::from_fn(|i| (centre[i] + (p[i] - centre[i]) / typical.max(0.01)).clamp(-1000000., 1000000.));
            }
        }
    }
    targets
}

fn angle(a: Point, b: Point) -> f64 {
    (b[1] - a[1]).atan2(b[0] - a[0])
}

fn rotation(graph: &Graph, targets: &[Point]) -> Result<Vec<Vec<usize>>, Error> {
    let n = graph.nodes.len();
    if targets.len() != n
        || targets.iter().flatten().any(|x| !x.is_finite())
        || graph.nodes.iter().any(|v| v.at.iter().any(|x| !x.is_finite()))
    {
        return Err(Error::NoLayout);
    }
    let mut adj = vec![Vec::new(); n];
    for (i, e) in graph.edges.iter().enumerate() {
        let [a, b] = e.ends;
        if a >= n
            || b >= n
            || a == b
            || adj[a].len() >= 8
            || adj[b].len() >= 8
            || adj[a].iter().any(|&j: &usize| graph.edges[j].ends.contains(&b))
        {
            return Err(Error::NoLayout);
        }
        adj[a].push(i);
        adj[b].push(i);
    }
    for (i, edges) in adj.iter_mut().enumerate() {
        edges.sort_by(|&a, &b| {
            let bearing = |e| angle(graph.nodes[i].at, graph.nodes[other(graph, e, i)].at);
            // Coincident platforms supply no angular order. The
            // targets can still distinguish their incident tracks.
            let proposed = |e| angle(targets[i], targets[other(graph, e, i)]);
            bearing(a).total_cmp(&bearing(b)).then_with(|| proposed(a).total_cmp(&proposed(b)))
        });
    }
    // Trace the left boundary of each face. Missing crossing nodes can
    // make the specified rotation impossible on *any* planar grid.
    let mut seen = vec![[false; 2]; graph.edges.len()];
    let mut visited = vec![false; n];
    let mut components = 0;
    let mut faces = 0;
    for i in 0..n {
        if visited[i] || adj[i].is_empty() {
            continue;
        }
        components += 1;
        let mut stack = vec![i];
        while let Some(v) = stack.pop() {
            if visited[v] {
                continue;
            }
            visited[v] = true;
            for &edge in &adj[v] {
                stack.push(other(graph, edge, v));
                let (mut a, mut e) = (v, edge);
                let mut side = usize::from(graph.edges[e].ends[1] == a);
                if seen[e][side] {
                    continue;
                }
                faces += 1;
                while !seen[e][side] {
                    seen[e][side] = true;
                    a = other(graph, e, a);
                    let row = &adj[a];
                    let j = row.iter().position(|&k| k == e).ok_or(Error::NoLayout)?;
                    e = row[(j + 1) % row.len()];
                    side = usize::from(graph.edges[e].ends[1] == a);
                }
            }
        }
    }
    let vertices = visited.iter().filter(|&&v| v).count();
    if vertices + faces != graph.edges.len() + 2 * components {
        return Err(Error::NoLayout);
    }
    Ok(adj)
}

fn other(g: &Graph, e: usize, i: usize) -> usize {
    let [a, b] = g.edges[e].ends;
    if a == i {
        b
    } else {
        a
    }
}

struct Chain {
    nodes: Vec<usize>,
    edges: Vec<usize>,
}

#[derive(Clone, Copy, Default)]
struct End {
    chain: usize,
    far: usize,
    slot: usize,
    side: usize,
}

#[derive(Default)]
struct Junction {
    ends: Vec<End>,
    through: [u8; 8],
    branch: [u8; 8],
    preferred: [u8; 8],
    fixed: bool,
    allowed: [u8; 8],
}

// A circular service can have a tail. Peel terminal branches before
// walking each remaining degree-two component in track order.
fn circuits(g: &Graph) -> Vec<Vec<usize>> {
    use std::collections::BTreeMap;
    let mut lines = BTreeMap::new();
    for edge in &g.edges {
        for &line in &edge.lines {
            let row = lines.entry(line).or_insert_with(BTreeMap::new);
            let [a, b] = edge.ends;
            row.entry(a).or_insert_with(Vec::new).push(b);
            row.entry(b).or_insert_with(Vec::new).push(a);
        }
    }
    let mut rings = Vec::new();
    for mut adj in lines.into_values() {
        let forks: std::collections::BTreeSet<_> = adj.iter().filter_map(|(&v, es)| (es.len() > 2).then_some(v)).collect();
        let mut leaves: Vec<_> = adj.iter().filter_map(|(&v, ns)| (ns.len() == 1).then_some(v)).collect();
        while let Some(v) = leaves.pop() {
            for w in adj.remove(&v).unwrap_or_default() {
                if let Some(ns) = adj.get_mut(&w) {
                    ns.retain(|&x| x != v);
                    if ns.len() == 1 {
                        leaves.push(w);
                    }
                }
            }
        }
        while let Some((&start, _)) = adj.first_key_value() {
            let mut ring = Vec::new();
            let mut stack = vec![start];
            let mut simple = true;
            while let Some(v) = stack.pop() {
                if let Some(next) = adj.remove(&v) {
                    simple &= next.len() == 2;
                    ring.push(v);
                    stack.extend(next);
                }
            }
            // Two distinct forks usually describe alternative branches
            // between the same terminals, not a circular service.
            if simple && ring.len() >= 8 && ring.iter().filter(|&v| forks.contains(v)).count() <= 1 {
                rings.push(ring);
            }
        }
    }
    rings
}

// A regular target ring may contain many degree-two stops on a side.
// Contract its straight runs, but never contract away its corners.
fn ring_corners(g: &Graph, targets: &[Point]) -> Vec<bool> {
    use std::collections::BTreeMap;
    let mut lines = BTreeMap::new();
    for edge in &g.edges {
        for line in edge.lines.iter().map(Some).chain(edge.lines.is_empty().then_some(None)) {
            let row = lines.entry(line).or_insert_with(BTreeMap::new);
            let [a, b] = edge.ends;
            row.entry(a).or_insert_with(Vec::new).push(b);
            row.entry(b).or_insert_with(Vec::new).push(a);
        }
    }
    let mut corners = vec![false; g.nodes.len()];
    for line in lines.values() {
        if line.len() < 4 || line.values().any(|v| v.len() != 2) {
            continue;
        }
        let mut turns = Vec::new();
        let mut valid = true;
        for (&v, ns) in line {
            let bearing = |i: usize| {
                let [x, y] = std::array::from_fn(|k| targets[i][k] - targets[v][k]);
                let d = y.atan2(x) / std::f64::consts::FRAC_PI_4;
                if (d - d.round()).abs() > 0.25 || x.abs() + y.abs() < 1e-8 {
                    None
                } else {
                    Some((d.round() as i32).rem_euclid(8) as u8)
                }
            };
            if let (Some(a), Some(b)) = (bearing(ns[0]), bearing(ns[1])) {
                match gap(a, b) {
                    4 => continue,
                    2 | 3 => {
                        turns.push(v);
                        continue;
                    }
                    _ => {}
                }
            }
            valid = false;
            break;
        }
        if valid && matches!(turns.len(), 4 | 8) {
            for i in turns {
                corners[i] = true;
            }
        }
    }
    corners
}

// A sampled circle has no distinguished first corner. Align one
// octagon to the sample order, instead of rounding eight points
// independently (which can make opposite sides unequal).
fn circular_guide(nodes: &[usize], cuts: &[usize], targets: &mut [Point]) -> bool {
    if nodes.len() <= 8 {
        return false;
    }
    let samples = &nodes[..nodes.len() - 1];
    let centre: Point = std::array::from_fn(|k| samples.iter().map(|&v| targets[v][k]).sum::<f64>() / samples.len() as f64);
    let radius = |p: Point| (p[0] - centre[0]).hypot(p[1] - centre[1]);
    let r = radius(targets[nodes[0]]);
    if r < 0.5 || samples.iter().any(|&v| (radius(targets[v]) - r).abs() > r * 0.04) {
        return false;
    }
    let size = (2. * r * std::f64::consts::FRAC_PI_8.cos()).round().max(3.);
    let trim = (size * (1. - 1. / SQRT_2)).round();
    let a = size - trim;
    let oct = [[size, a], [a, size], [trim, size], [0., a], [0., trim], [trim, 0.], [a, 0.], [size, trim]];
    let origin = centre.map(|x| (x - size / 2.).round());
    let sector = |i: usize| angle(centre, targets[nodes[i]]) / std::f64::consts::FRAC_PI_4;
    let start = sector(0).floor() as i32;
    let step = if (sector(cuts[1]) - sector(0)).rem_euclid(8.) < 4. { 1 } else { -1 };
    for (j, &index) in cuts.iter().enumerate() {
        let k = (start + step * j as i32).rem_euclid(8) as usize;
        targets[nodes[index]] = std::array::from_fn(|axis| origin[axis] + oct[k][axis]);
    }
    true
}

// Split parallel chains so that a move never changes two ports at
// the same neighbour. This also leaves room to draw small faces.
fn contract(g: &Graph, adj: &[Vec<usize>], targets: &mut [Point], corners: &mut [bool]) -> Vec<Chain> {
    let n = g.nodes.len();
    // A walking transfer is a junction even if only one train calls.
    // Interpolation along a contracted chain would lose its position.
    let mut linked = vec![false; n];
    for [a, b] in walks(g) {
        linked[a] = true;
        linked[b] = true;
    }
    let keep: Vec<_> = adj
        .iter()
        .enumerate()
        .map(|(i, r)| corners[i] || linked[i] || r.len() != 2 || g.nodes[i].station.is_none() || g.nodes[i].lines.len() > 1)
        .collect();
    let mut visited = vec![false; g.edges.len()];
    let mut runs = Vec::new();
    let mut copies = std::collections::BTreeMap::new();
    // Start with junctions. The second pass finds isolated cycles.
    for i in (0..n).filter(|&v| keep[v]).chain(0..n) {
        for &edge in &adj[i] {
            if visited[edge] {
                continue;
            }
            let mut nodes = vec![i];
            let mut edges = Vec::new();
            let (mut v, mut e) = (i, edge);
            loop {
                visited[e] = true;
                edges.push(e);
                v = other(g, e, v);
                nodes.push(v);
                if keep[v] || v == i {
                    break;
                }
                e = if adj[v][0] == e { adj[v][1] } else { adj[v][0] };
            }
            let pair = [i.min(v), i.max(v)];
            *copies.entry(pair).or_insert(0usize) += 1;
            runs.push((pair, Chain { nodes, edges }));
        }
    }
    let mut chains = Vec::new();
    for (pair, run) in runs {
        let len = run.edges.len();
        let mut cuts = vec![0];
        if pair[0] == pair[1] {
            let count = len.min(8);
            cuts.extend((1..count).map(|j| (j * len + count / 2) / count));
            if circular_guide(&run.nodes, &cuts, targets) {
                for &j in &cuts {
                    corners[run.nodes[j]] = true;
                }
            }
        } else if len > 1 && copies[&pair] > 1 {
            cuts.push(len / 2);
        } else {
            chains.push(run);
            continue;
        }
        cuts.push(len);
        for w in cuts.windows(2) {
            let (a, b) = (w[0], w[1]);
            chains.push(Chain { nodes: run.nodes[a..=b].to_vec(), edges: run.edges[a..b].to_vec() });
        }
    }
    chains
}

// Enumerate the directions at one ring junction up to rotation. A
// crowded outside fan can force a corner, a crowded inside fan can
// forbid it. In either case a nearest-cell fit alone can be impossible.
fn corner_modes(g: &Graph, adj: &[Vec<usize>], ring: &[usize]) -> Vec<[bool; 2]> {
    let n = ring.len();
    (0..n)
        .map(|i| {
            let v = ring[i];
            let es = &adj[v];
            let slot = |w| es.iter().position(|&e| other(g, e, v) == w).unwrap_or(0);
            let mut row = Junction::default();
            row.ends.resize(es.len(), End::default());
            row.continuations(g, adj, v);
            let a = slot(ring[(i + n - 1) % n]);
            let b = slot(ring[(i + 1) % n]);
            let mut allowed = [false; 2];
            for mask in (1u8..=255).step_by(2) {
                if mask.count_ones() as usize != es.len() {
                    continue;
                }
                let mut dirs = [0; 8];
                for (k, d) in (0..8).filter(|&d| mask & (1 << d) != 0).enumerate() {
                    dirs[(b + k) % es.len()] = d;
                }
                if matches!(dirs[a], 3 | 4) && row.cost(dirs, Stage::Repair).faults == 0 {
                    allowed[4 - dirs[a] as usize] = true;
                }
            }
            allowed
        })
        .collect()
}

// Removing the ring leaves components on either side. In clockwise
// order, the edges after the forward ring edge and before the reverse
// ring edge lead into the interior.
fn ring_sides(g: &Graph, adj: &[Vec<usize>], ring: &[usize], fixed: &[bool]) -> Vec<i8> {
    let n = ring.len();
    let mut side = vec![0i8; adj.len()];
    let mut queue = std::collections::VecDeque::new();
    for (i, &v) in ring.iter().enumerate() {
        let es = &adj[v];
        let slot = |w| es.iter().position(|&e| other(g, e, v) == w).unwrap_or(0);
        let first = slot(ring[(i + 1) % n]);
        let last = slot(ring[(i + n - 1) % n]);
        let mut region = 1;
        for k in 1..es.len() {
            let j = (first + k) % es.len();
            if j == last {
                region = -1;
                continue;
            }
            let u = other(g, es[j], v);
            if !fixed[u] {
                side[u] = region;
                queue.push_back(u);
            }
        }
    }
    while let Some(v) = queue.pop_front() {
        for &e in &adj[v] {
            let u = other(g, e, v);
            if !fixed[u] && side[u] == 0 {
                side[u] = side[v];
                queue.push_back(u);
            }
        }
    }
    side
}

// Project a large circular service onto one convex perimeter. Distances
// between stops are measured along the perimeter, splitting a stop interval
// only when a crossing needs its own port.
fn fit_ring(g: &Graph, adj: &[Vec<usize>], ring: &[usize], targets: &mut [Point], scale: f64, pins: &mut [Option<u8>]) -> bool {
    let n = ring.len();
    let stops = ring.iter().filter(|&&v| g.nodes[v].station.is_some()).count();
    if stops < 8 {
        return false;
    }
    let mean: Point = std::array::from_fn(|k| ring.iter().map(|&v| targets[v][k]).sum::<f64>() / n as f64);
    let extent = |k: usize| {
        let values = ring.iter().map(|&v| targets[v][k]);
        values.clone().fold(f64::NEG_INFINITY, f64::max) - values.fold(f64::INFINITY, f64::min)
    };
    let corner_modes = corner_modes(g, adj, ring);
    let forced = corner_modes.iter().filter(|m| !m[0]).count();
    let aspect = if forced >= 2 { 1. } else { (extent(0) / extent(1).max(0.1)).clamp(0.65, 1.75) };
    // An octagon with equal sides has perimeter about 3.31 times
    // its width. Leave extra space in the centre for through lines.
    let size = (stops as f64 * 1.24).max(n as f64) * scale / 3.31;
    let w = (size * aspect.sqrt()).round().max(4.) as i32;
    let h = (size / aspect.sqrt()).round().max(4.) as i32;
    let trim = (if forced >= 2 { 0.32 } else { 0.29 } * f64::from(w.min(h))).round() as i32;
    let corners = [[trim, 0], [w - trim, 0], [w, trim], [w, h - trim], [w - trim, h], [trim, h], [0, h - trim], [0, trim]];
    let mut cells = Vec::new();
    let mut offsets = Vec::new();
    let mut length = 0.;
    for i in 0..8 {
        let mut p = corners[i];
        let q = corners[(i + 1) % 8];
        let step = delta(p, q).map(i32::signum);
        while p != q {
            cells.push(p);
            offsets.push(length);
            length += if i % 2 == 0 { 1. } else { SQRT_2 };
            p = [p[0] + step[0], p[1] + step[1]];
        }
    }
    let count = cells.len();
    if count < n {
        return false;
    }
    let mut times = Vec::with_capacity(n);
    for i in 0..n {
        if g.nodes[ring[i]].station.is_none() {
            continue;
        }
        let mut span = 1;
        while g.nodes[ring[(i + span) % n]].station.is_none() {
            span += 1;
        }
        for j in 0..span {
            times.push(length / stops as f64 / span as f64 * (j as f64));
        }
    }
    let mut t = 0.;
    for (i, x) in times.iter_mut().enumerate() {
        if i > 0 && g.nodes[ring[i]].station.is_some() {
            t += length / stops as f64;
        }
        *x += t;
    }
    // Try each starting phase, walking the ring in one direction.
    // Corner feasibility takes precedence over geographic proximity.
    let mut best = f64::INFINITY;
    let mut chosen = Vec::new();
    let mut indices = vec![0; n];
    for start in 0..count {
        let mut score = 0.;
        for i in 0..n {
            let target = (offsets[start] + times[i]) % length;
            let right = offsets.partition_point(|&x| x < target);
            let left = (right + count - 1) % count;
            let prev = if right == 0 { offsets[left] - length } else { offsets[left] };
            let next = if right == count { length } else { offsets[right] };
            let ix = if target - prev < next - target { left } else { right % count };
            let ix = if i > 0 && ix == indices[i - 1] { (ix + 1) % count } else { ix };
            indices[i] = ix;
            let v = ring[i];
            let p = cells[ix];
            let incoming = direction(cells[(ix + count - 1) % count], p);
            let outgoing = direction(p, cells[(ix + 1) % count]);
            let turn = usize::from(incoming != outgoing);
            if !corner_modes[i][turn] {
                score += 1e5;
            }
            let dx = (targets[v][0] - mean[0]) * scale - f64::from(2 * p[0] - w) / 2.;
            let dy = (targets[v][1] - mean[1]) * scale - f64::from(2 * p[1] - h) / 2.;
            score += dx * dx + dy * dy;
        }
        if indices.iter().enumerate().map(|(i, &ix)| (indices[(i + 1) % n] + count - ix) % count).sum::<usize>() != count
            || (0..n).any(|i| indices[i] == indices[(i + 1) % n])
        {
            continue;
        }
        if score < best {
            best = score;
            chosen.clone_from(&indices);
        }
    }
    if chosen.is_empty() {
        return false;
    }
    let centre = [w, h].map(|x| f64::from(x) / 2.);
    let origin: Point = std::array::from_fn(|k| (mean[k] * scale - centre[k]).round());
    let mut shifts = vec![[0.; 2]; targets.len()];
    let mut fixed: Vec<_> = adj.iter().map(|es| es.iter().any(|&e| pins[e].is_some())).collect();
    if ring.iter().any(|&v| fixed[v]) {
        return false;
    }
    for (i, &v) in ring.iter().enumerate() {
        let ix = chosen[i];
        fixed[v] = true;
        shifts[v] = std::array::from_fn(|k| (origin[k] + f64::from(cells[ix][k])) / scale - targets[v][k]);
        let w = ring[(i + 1) % n];
        let Some(e) = adj[v].iter().copied().find(|&e| other(g, e, v) == w) else {
            return false;
        };
        pins[e] = Some(if g.edges[e].ends[0] == v {
            direction(cells[ix], cells[(ix + 1) % count])
        } else {
            let j = chosen[(i + 1) % n];
            direction(cells[j], cells[(j + count - 1) % count])
        });
    }
    // Spread the displacement over neighbouring tracks so that a line
    // crossing the perimeter starts on the correct side of it.
    // A forced rotation can carry a station a long way around the ring.
    // Let its walking partners follow that displacement more closely
    // than the next stop along a track.
    let mut partners = vec![Vec::new(); adj.len()];
    if forced >= 2 {
        for [a, b] in walks(g) {
            partners[a].push(b);
            partners[b].push(a);
        }
    }
    for _ in 0..24 {
        for (v, es) in adj.iter().enumerate() {
            if !fixed[v] && !es.is_empty() {
                shifts[v] = std::array::from_fn(|k| {
                    let trains = es.iter().map(|&e| shifts[other(g, e, v)][k]).sum::<f64>();
                    let transfers = partners[v].iter().map(|&w| shifts[w][k]).sum::<f64>();
                    (trains + 4. * transfers) / (es.len() as f64 + 0.12 + 4. * partners[v].len() as f64)
                });
            }
        }
    }
    // Two pinned corners remove the freedom to rotate the ring.
    // Push exterior branches back outside before the first search.
    if forced >= 2 {
        let side = ring_sides(g, adj, ring, &fixed);
        let mut extra = vec![[0.; 2]; targets.len()];
        for (v, &region) in side.iter().enumerate() {
            if region != -1 {
                continue;
            }
            let [x, y] = std::array::from_fn(|k| (targets[v][k] + shifts[v][k]) * scale - origin[k] - centre[k]);
            let alpha = (x.abs() / centre[0])
                .max(y.abs() / centre[1])
                .max((x.abs() + y.abs()) / (centre[0] + centre[1] - f64::from(trim)));
            let distance = adj[v].iter().filter(|&&e| fixed[other(g, e, v)]).count();
            let border = 1. + (if distance >= 2 { 1.5 } else { 0.95 }) * scale / centre[0].min(centre[1]);
            if alpha < border {
                extra[v] = [x, y].map(|a| a * (border / alpha.max(0.01) - 1.) / scale);
            }
        }
        for _ in 0..12 {
            for (v, es) in adj.iter().enumerate() {
                if side[v] == -1 {
                    let d = std::array::from_fn(|k| {
                        es.iter().map(|&e| extra[other(g, e, v)][k]).sum::<f64>() / (es.len() as f64 + 0.1)
                    });
                    if d[0] * d[0] + d[1] * d[1] > extra[v][0] * extra[v][0] + extra[v][1] * extra[v][1] {
                        extra[v] = d;
                    }
                }
            }
        }
        for (t, d) in shifts.iter_mut().zip(extra) {
            for k in 0..2 {
                t[k] += d[k];
            }
        }
    }
    for (t, d) in targets.iter_mut().zip(shifts) {
        for k in 0..2 {
            t[k] += d[k];
        }
    }
    true
}

fn walks(g: &Graph) -> impl Iterator<Item = [usize; 2]> + '_ {
    g.links.iter().copied().filter(|&[a, b]| a != b && a < g.nodes.len() && b < g.nodes.len())
}

struct Mesh {
    walks: Vec<[usize; 2]>,
    walk_degree: Vec<usize>,
    pinned: bool,
    isolated: Vec<usize>,
    corners: Vec<bool>,
    junctions: Vec<Junction>,
    chains: Vec<Chain>,
    active: Vec<usize>,
    targets: Vec<Point>,
    heading: Vec<Point>,
    pins: Vec<Option<u8>>,
}

impl Mesh {
    fn new(g: &Graph, targets: &[Point], adj: &[Vec<usize>], rings: &[Vec<usize>], scale: f64) -> Self {
        let n = g.nodes.len();
        let mut corners = ring_corners(g, targets);
        let mut targets = spread(g, targets);
        let mut pins = vec![None; g.edges.len()];
        for ring in rings {
            if fit_ring(g, adj, ring, &mut targets, scale, &mut pins) {
                for &v in ring {
                    corners[v] = true;
                }
            }
        }
        let isolated = adj.iter().enumerate().filter_map(|(i, row)| row.is_empty().then_some(i)).collect();
        // A branch may leave the ring and rejoin it. Keep a stop near
        // crowded junctions so its course can turn more than once.
        let mut keep = corners.clone();
        for ring in rings {
            for &v in ring {
                if adj[v].len() >= 5 {
                    for &e in &adj[v] {
                        let w = other(g, e, v);
                        if adj[w].len() == 2 && adj[w].iter().any(|&f| f != e && adj[other(g, f, w)].len() == 2) {
                            keep[w] = true;
                        }
                    }
                }
            }
        }
        let chains = contract(g, adj, &mut targets, if rings.is_empty() { &mut corners } else { &mut keep });
        let mut junctions: Vec<_> = (0..n).map(|_| Junction::default()).collect();
        let mut active = Vec::new();
        for (c, chain) in chains.iter().enumerate() {
            let last = chain.edges.len();
            for side in 0..2 {
                let (a, b) = if side == 0 { (0, last) } else { (last, 0) };
                let (v, far) = (chain.nodes[a], chain.nodes[b]);
                let pos = |x: usize, e| adj[x].iter().position(|&k| k == e).unwrap_or_default();
                let slot = pos(far, chain.edges[b.saturating_sub(1)]);
                let j = pos(v, chain.edges[a.saturating_sub(1)]);
                let row = &mut junctions[v];
                if row.ends.is_empty() {
                    active.push(v);
                    row.ends.resize(adj[v].len(), End::default());
                }
                row.ends[j] = End { chain: c, far, slot, side };
                let p = g.nodes[v].at;
                let q = g.nodes[other(g, adj[v][j], v)].at;
                row.preferred[j] = ((angle(p, q) / std::f64::consts::FRAC_PI_4).round() as i32).rem_euclid(8) as u8;
            }
        }
        for &v in &active {
            let row = &mut junctions[v];
            row.continuations(g, adj, v);
            // Count the free directions between fixed ring arms, including
            // the interval that wraps across the start of the row.
            row.fixed = adj[v].iter().any(|&e| pins[e].is_some());
            if !row.fixed {
                continue;
            }
            let deg = adj[v].len();
            let mut previous = None;
            for i in 0..2 * deg {
                let j = i % deg;
                let e = adj[v][j];
                if pins[e].is_none() {
                    continue;
                }
                let a = targets[v].map(|x| (x * scale).round() as i32);
                let b = targets[other(g, e, v)].map(|x| (x * scale).round() as i32);
                let p = Path::new(a, b, 0, pins[e].is_some_and(|d| (d % 2 == 1) == (g.edges[e].ends[0] == v)));
                let dir = p.dirs[0];
                if let Some((first, start)) = previous {
                    let free = (dir + 8 - start) % 8;
                    for k in first + 1..i {
                        for off in (k - first)..=usize::from(free).saturating_sub(i - k) {
                            row.allowed[k % deg] |= 1 << ((usize::from(start) + off) % 8);
                        }
                    }
                }
                previous = Some((i, dir));
            }
        }
        // At this point only the parity of a pinned direction matters:
        // reversing a folded edge swaps its axial and diagonal runs.
        for c in &chains {
            let e = c.edges[0];
            if g.edges[e].ends[0] != c.nodes[0] {
                if let Some(d) = &mut pins[e] {
                    *d ^= 1;
                }
            }
        }
        let heading = chains
            .iter()
            .map(|c| {
                let a = g.nodes[c.nodes[0]].at;
                let b = g.nodes[c.nodes[c.edges.len()]].at;
                let [dx, dy] = [b[0] - a[0], b[1] - a[1]];
                let d = dx.hypot(dy);
                if d > 0. && d.is_finite() {
                    [dx / d, dy / d]
                } else {
                    [0.; 2]
                }
            })
            .collect();
        let walks: Vec<_> = walks(g).collect();
        let mut walk_degree = vec![0; n];
        for &[a, b] in &walks {
            walk_degree[a] += 1;
            walk_degree[b] += 1;
        }
        let pinned = pins.iter().any(Option::is_some);
        Self { walks, walk_degree, pinned, isolated, corners, junctions, chains, active, targets, heading, pins }
    }
}

type Cell = [i32; 2];

fn delta(a: Cell, b: Cell) -> Cell {
    [b[0] - a[0], b[1] - a[1]]
}
fn point(a: Cell) -> Point {
    a.map(f64::from)
}
fn length(a: Cell, b: Cell) -> f64 {
    let [x, y] = delta(a, b).map(i32::abs);
    f64::from(x.max(y)) + (SQRT_2 - 1.) * f64::from(x.min(y))
}
fn direction(a: Cell, b: Cell) -> u8 {
    let [x, y] = delta(a, b);
    [[5, 4, 3], [6, 0, 2], [7, 0, 1]][(x.signum() + 1) as usize][(y.signum() + 1) as usize]
}

#[derive(Default, Clone, Copy, Debug)]
struct Path {
    ends: [Cell; 2],
    bend: Cell,
    dirs: [u8; 2],
}

impl Path {
    fn new(a: Cell, b: Cell, side: usize, diagonal: bool) -> Self {
        let [x, y] = delta(a, b);
        let d = x.abs().min(y.abs());
        let mut bend = if diagonal {
            [a[0] + x.signum() * d, a[1] + y.signum() * d]
        } else {
            [b[0] - x.signum() * d, b[1] - y.signum() * d]
        };
        let [p, q] = if side == 0 { [a, b] } else { [b, a] };
        if bend == p {
            bend = q;
        }
        Self { ends: [p, q], bend, dirs: [direction(p, bend), direction(q, if bend == q { p } else { bend })] }
    }

    // At a common vertex the first runs may meet. Their directions
    // are checked at the vertex. Any later contact is forbidden.
    fn beyond(self, i: usize, other: Self, j: usize) -> bool {
        let (a, b) = (self.ends[i], self.ends[1 - i]);
        let d = other.ends[1 - j];
        let (m, n) = (if self.turns() { self.bend } else { b }, if other.turns() { other.bend } else { d });
        self.turns() && intersects(m, b, a, n)
            || other.turns() && intersects(a, m, n, d)
            || self.turns() && other.turns() && intersects(m, b, n, d)
    }

    fn turns(self) -> bool {
        self.bend != self.ends[1]
    }

    fn hits(self, other: Self) -> bool {
        let [a, b] = self.ends;
        let [c, d] = other.ends;
        if separated(a, b, c, d) {
            return false;
        }
        let (m, n) = (self.bend, other.bend);
        intersects(a, m, c, n)
            || other.turns() && intersects(a, m, n, d)
            || self.turns() && (intersects(m, b, c, n) || other.turns() && intersects(m, b, n, d))
    }
}

fn separated(a: Cell, b: Cell, c: Cell, d: Cell) -> bool {
    (0..2).any(|k| a[k].max(b[k]) < c[k].min(d[k]) || c[k].max(d[k]) < a[k].min(b[k]))
}

fn cross(a: Cell, b: Cell, c: Cell) -> i64 {
    let [x, y] = delta(a, b).map(i64::from);
    let [u, v] = delta(a, c).map(i64::from);
    x * v - y * u
}

fn intersects(a: Cell, b: Cell, c: Cell, d: Cell) -> bool {
    if separated(a, b, c, d) {
        return false;
    }
    let straddles = |p, q, r, s| cross(p, q, r).signum() * cross(p, q, s).signum() <= 0;
    straddles(a, b, c, d) && straddles(c, d, a, b)
}

struct Random(u64);
impl Random {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn index(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

// Hard penalties are kept separate so that large distances cannot buy
// an invalid solution, even when the initial targets are very far apart.
#[derive(Default, Copy, Clone, Debug)]
struct Cost {
    faults: i32,
    soft: f64,
}

impl Cost {
    fn plus(self, other: Self) -> Self {
        Self { faults: self.faults + other.faults, soft: self.soft + other.soft }
    }
    fn score(self) -> f64 {
        self.soft + f64::from(self.faults) * 100.
    }
}

fn gap(a: u8, b: u8) -> u8 {
    let d = a.abs_diff(b);
    d.min(8 - d)
}

impl Junction {
    fn continuations(&mut self, g: &Graph, adj: &[Vec<usize>], v: usize) {
        let r = &adj[v];
        for (j, &e) in r.iter().enumerate() {
            for (k, &f) in r[..j].iter().enumerate() {
                let mut direct = r.len() == 2;
                let mut shared = false;
                for l in &g.edges[e].lines {
                    if g.edges[f].lines.contains(l) {
                        shared = true;
                        direct |= r.iter().filter(|&&h| g.edges[h].lines.contains(l)).count() == 2;
                    }
                }
                // A service with three or more arms has no explicit
                // continuation in Graph. Reserve extra angular space
                // for likely through services, allowing tight forks.
                if shared && !direct {
                    let a = other(g, e, v);
                    let b = other(g, f, v);
                    let bearing = |s: usize| angle(g.nodes[v].at, g.nodes[s].at);
                    let cosine = (bearing(a) - bearing(b)).cos();
                    // The two legs of a triangular return loop form a
                    // turn even when they leave the junction almost parallel.
                    let closes = adj[a].iter().any(|&h| {
                        other(g, h, a) == b
                            && g.edges[h].lines.iter().any(|l| g.edges[e].lines.contains(l) && g.edges[f].lines.contains(l))
                    });
                    direct = closes
                        || if r.len() <= 4 {
                            cosine < 0.65
                        } else {
                            cosine < 0.05 || (cosine < 0.5 && (adj[a].len() == 1 || adj[b].len() == 1))
                        };
                }
                if direct {
                    self.through[j] |= 1 << k;
                } else if shared {
                    self.branch[j] |= 1 << k;
                }
            }
        }
    }

    fn cost(&self, dirs: [u8; 8], stage: Stage) -> Cost {
        let mut cost = Cost::default();
        let n = self.ends.len();
        if n < 2 {
            return cost;
        }
        let mut mask = 0u8;
        let mut last = dirs[n - 1];
        let mut wraps = 0;
        for (i, &d) in dirs[..n].iter().enumerate() {
            wraps += i32::from(d < last);
            last = d;
            if mask & (1 << d) != 0 {
                cost.faults += 2;
            }
            mask |= 1 << d;
            if self.fixed && self.allowed[i] != 0 && self.allowed[i] & (1 << d) == 0 {
                let nearest = (0..8).filter(|k| self.allowed[i] & (1 << k) != 0).map(|k| gap(d, k)).min().unwrap_or(0);
                cost.faults += i32::from(nearest);
            }
            cost.soft += f64::from(gap(d, self.preferred[i])).powi(2) * 0.12;
            let mut pairs = self.through[i] | self.branch[i];
            while pairs != 0 {
                let k = pairs.trailing_zeros() as usize;
                pairs &= pairs - 1;
                let turn = 4 - gap(d, dirs[k]);
                if self.through[i] & (1 << k) != 0 {
                    cost.faults += i32::from(turn > 2);
                    cost.soft += stage.bend_weight()
                        * match turn {
                            0 => 0.,
                            1 => {
                                if stage == Stage::Repair {
                                    1.4
                                } else {
                                    13.
                                }
                            }
                            _ => {
                                if stage == Stage::Repair {
                                    2.2
                                } else {
                                    19.
                                }
                            }
                        };
                } else if turn > 2 {
                    cost.soft += 4.;
                }
            }
        }
        // One wrap, irrespective of which incident edge came first.
        cost.faults += 2 * (wraps - 1).max(0);
        cost
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Repair,
    Cool,
    Finish,
}

impl Stage {
    // Moving a transfer can otherwise buy a short walk with a pair of
    // new turns. Keep trial moves cheap, then straighten the final runs.
    fn bend_weight(self) -> f64 {
        if self == Self::Finish {
            2.5
        } else {
            1.
        }
    }
}

#[derive(Clone)]
struct Drawing<'a> {
    mesh: &'a Mesh,
    heat: f64,
    scale: f64,
    stage: Stage,
    at: Vec<Cell>,
    paths: Vec<Path>,
    dirs: Vec<[u8; 8]>,
}

#[derive(Copy, Clone, Default)]
struct Move {
    at: Cell,
    paths: [Path; 8],
    cost: Cost,
}

// The open walking segment must avoid track, including at a bend.
// A track directly connecting the two stops may coincide with the walk.
fn blocks([a, b]: [Cell; 2], path: Path) -> bool {
    let [c, d] = path.ends;
    if separated(a, b, c, d) || ([a, b].contains(&c) && [a, b].contains(&d)) {
        return false;
    }
    let hit = |p, q| {
        if p == a || p == b || q == a || q == b {
            let other = if p == a || p == b { q } else { p };
            other != a && other != b && intersects(a, b, other, other)
        } else {
            intersects(a, b, p, q)
        }
    };
    hit(c, path.bend) || path.turns() && hit(path.bend, d)
}

struct Neighbourhood {
    // Moving a stop changes the walks from that stop against fixed tracks
    // and each incident track against both moving and fixed walks.
    partners: Vec<(Cell, usize)>,
    pinned: bool,
    tracks: Vec<Path>,
    fixed: Vec<[Cell; 2]>,
    // Only edges that can meet a proposed path enter the inner loop.
    nearby: [Vec<(usize, Option<usize>)>; 8],
}

impl Neighbourhood {
    fn new(d: &Drawing, v: usize, r: i32) -> Self {
        let row = &d.mesh.junctions[v];
        let mut nearby = std::array::from_fn::<_, 8, _>(|_| Vec::new());
        let mut low = d.at[v].map(|x| x - r);
        let mut high = d.at[v].map(|x| x + r);
        for end in &row.ends {
            for i in 0..2 {
                low[i] = low[i].min(d.at[end.far][i]);
                high[i] = high[i].max(d.at[end.far][i]);
            }
        }
        let mut fixed = Vec::new();
        let mut partners = Vec::new();
        let mut tracks = Vec::new();
        // Repair is concerned only with track topology. A walking
        // connection across two different faces cannot be made planar.
        if d.stage != Stage::Repair {
            for &[a, b] in &d.mesh.walks {
                if a == v || b == v {
                    let w = if a == v { b } else { a };
                    for i in 0..2 {
                        low[i] = low[i].min(d.at[w][i]);
                        high[i] = high[i].max(d.at[w][i]);
                    }
                    let shared = usize::from(d.mesh.walk_degree[v] > 1) + usize::from(d.mesh.walk_degree[w] > 1);
                    partners.push((d.at[w], shared));
                } else if !separated(low, high, d.at[a], d.at[b]) {
                    fixed.push([d.at[a], d.at[b]]);
                }
            }
        }
        for (k, p) in d.paths.iter().enumerate() {
            if separated(low, high, p.ends[0], p.ends[1]) || row.ends.iter().any(|end| end.chain == k) {
                continue;
            }
            if !partners.is_empty() {
                tracks.push(*p);
            }
            let chain = &d.mesh.chains[k];
            for (j, e) in row.ends.iter().enumerate() {
                let a = d.at[v];
                let b = d.at[e.far];
                let low = std::array::from_fn(|i| (a[i] - r).min(b[i]));
                let high = std::array::from_fn(|i| (a[i] + r).max(b[i]));
                if !separated(low, high, p.ends[0], p.ends[1]) {
                    let side = if chain.nodes[0] == e.far {
                        Some(0)
                    } else if chain.nodes.last() == Some(&e.far) {
                        Some(1)
                    } else {
                        None
                    };
                    nearby[j].push((k, side));
                }
            }
        }
        Self { nearby, partners, tracks, fixed, pinned: d.mesh.pinned }
    }

    fn walk_cost(&self, at: Cell) -> f64 {
        let mut cost = 0.;
        for &(w, shared) in &self.partners {
            let [x, y] = delta(at, w).map(f64::from);
            let dist = (x * x + y * y).sqrt();
            // A fixed ring leaves little room to move a whole group.
            // Keep its markers distinct. On a free grid, favour the
            // internal walks that hold the group together.
            let (target, weight) = match (self.pinned, shared) {
                (true, 0) => (1.25, 1.25),
                (true, _) => (1.75, 1.),
                (false, 2) => (1.25, 1.5),
                (false, _) => (1.25, 1.),
            };
            let excess = (dist - target).max(0.);
            cost += weight * (15. * excess + 2. * excess.powi(2) + 10. * (target - dist).max(0.));
            for &p in &self.tracks {
                if blocks([at, w], p) {
                    cost += if self.pinned { 75. } else { 60. };
                }
            }
        }
        if self.pinned {
            cost
        } else {
            1.5 * cost
        }
    }

    fn walk_crossings(&self, at: Cell, p: Path) -> f64 {
        let fixed = self.fixed.iter().filter(|&&link| blocks(link, p)).count();
        let moving = self.partners.iter().filter(|&&(w, _)| blocks([at, w], p)).count();
        (if self.pinned { 75. } else { 90. }) * (fixed + moving) as f64
    }
}

impl<'a> Drawing<'a> {
    fn new(mesh: &'a Mesh, scale: f64) -> Self {
        let at: Vec<_> = mesh.targets.iter().map(|p| p.map(|x| (x * scale).round() as i32)).collect();
        let mut paths = vec![Path::default(); mesh.chains.len()];
        let mut dirs = vec![[0; 8]; at.len()];
        for &v in &mesh.active {
            for (j, e) in mesh.junctions[v].ends.iter().enumerate() {
                if e.side != 0 {
                    continue;
                }
                let edge = mesh.chains[e.chain].edges[0];
                let diagonal = mesh.pins[edge].is_some_and(|d| d % 2 != 0);
                let p = Path::new(at[v], at[e.far], 0, diagonal);
                paths[e.chain] = p;
                dirs[v][j] = p.dirs[0];
                dirs[e.far][e.slot] = p.dirs[1];
            }
        }
        let heat = if mesh.pinned { 1.5 } else { 1. };
        Self { mesh, heat, at, paths, scale, dirs, stage: Stage::Repair }
    }

    fn edge_cost(&self, e: End, p: Path, near: &[(usize, Option<usize>)]) -> Cost {
        let mut dirs = self.dirs[e.far];
        dirs[e.slot] = p.dirs[1 - e.side];
        let mut c = self.mesh.junctions[e.far].cost(dirs, self.stage);
        let [a, b] = p.ends;
        if a == b {
            c.faults += 4;
        }
        let n = self.mesh.chains[e.chain].edges.len() as f64;
        if self.stage != Stage::Repair {
            let [x, y] = delta(a, b).map(f64::from);
            let [u, v] = self.mesh.heading[e.chain];
            c.soft += 20. * (1. - (x * u + y * v) / (x * x + y * y).max(1.).sqrt());
        }
        let ratio = length(a, b) / (self.scale * n);
        c.soft += self.stage.bend_weight()
            * if p.turns() {
                match self.stage {
                    Stage::Repair => 7.,
                    Stage::Cool => 14.,
                    Stage::Finish => 23.,
                }
            } else {
                0.
            };
        if self.stage == Stage::Finish {
            c.soft += 4. * n * ratio.max(0.1).ln().powi(2);
        }
        c.soft += (ratio - 1.).powi(2).min(16.) * n.sqrt() * 5. + 2. * (1. / ratio.max(0.08) - 1.).max(0.);
        for &(k, side) in near {
            let other = self.paths[k];
            let hit = match side {
                None => p.hits(other),
                Some(s) => p.beyond(1 - e.side, other, s),
            };
            c.faults += i32::from(hit);
        }
        c
    }

    // Moving a site may change all its ports at once. Score each fold
    // against fixed paths once, then enumerate only the bent chains.
    fn try_at(&self, v: usize, at: Cell, near: &Neighbourhood, current: bool) -> Move {
        let row = &self.mesh.junctions[v];
        let n = row.ends.len();
        let mut paths = [[Path::default(); 2]; 8];
        let mut costs = [[Cost::default(); 2]; 8];
        let mut variants = 0;
        for (i, &e) in row.ends.iter().enumerate() {
            let fixed = self.mesh.pins[self.mesh.chains[e.chain].edges[0]].is_some();
            let p = if current || fixed { self.paths[e.chain] } else { Path::new(at, self.at[e.far], e.side, false) };
            paths[i][0] = p;
            costs[i][0] = self.edge_cost(e, p, &near.nearby[i]);
            costs[i][0].soft += near.walk_crossings(at, p);
            if !current && !fixed && p.turns() {
                variants |= 1 << i;
                let q = Path::new(at, self.at[e.far], e.side, true);
                paths[i][1] = q;
                costs[i][1] = self.edge_cost(e, q, &near.nearby[i]);
                costs[i][1].soft += near.walk_crossings(at, q);
            }
        }
        let mut best = Move { at, ..Move::default() };
        let mut best_value = f64::INFINITY;
        let mut choice = variants;
        loop {
            let mut cost = Cost::default();
            let mut selected = [Path::default(); 8];
            let mut dirs = [0; 8];
            for i in 0..n {
                let j = (choice >> i) & 1;
                let p = paths[i][j];
                selected[i] = p;
                dirs[i] = p.dirs[row.ends[i].side];
                cost = cost.plus(costs[i][j]);
            }
            cost = cost.plus(row.cost(dirs, self.stage));
            if cost.score() < best_value {
                for (i, e) in row.ends.iter().enumerate() {
                    for (j, f) in row.ends[..i].iter().enumerate() {
                        cost.faults += i32::from(selected[i].beyond(e.side, selected[j], f.side));
                    }
                }
                if cost.score() < best_value {
                    best_value = cost.score();
                    best.cost = cost;
                    best.paths = selected;
                }
            }
            if choice == 0 {
                break;
            }
            choice = (choice - 1) & variants;
        }
        let t = self.mesh.targets[v];
        let distance = (f64::from(at[0]) / self.scale - t[0]).hypot(f64::from(at[1]) / self.scale - t[1]);
        if self.mesh.corners[v] {
            best.cost.soft += 80. * distance.min(2.);
        }
        best.cost.soft += near.walk_cost(at);
        best.cost.soft += distance * 0.55 + distance.min(10.).powi(2) * 0.09;
        best
    }

    fn apply(&mut self, v: usize, m: Move) {
        self.at[v] = m.at;
        for (i, e) in self.mesh.junctions[v].ends.iter().enumerate() {
            let p = m.paths[i];
            self.paths[e.chain] = p;
            self.dirs[v][i] = p.dirs[e.side];
            self.dirs[e.far][e.slot] = p.dirs[1 - e.side];
        }
    }

    fn conflicts(&self) -> (i64, Vec<usize>) {
        let mut count = 0;
        let mut bad = Vec::new();
        for &v in &self.mesh.active {
            let row = &self.mesh.junctions[v];
            let mut faults = row.cost(self.dirs[v], self.stage).faults;
            for (i, e) in row.ends.iter().enumerate() {
                let p = self.paths[e.chain];
                faults += i32::from(p.ends[0] == p.ends[1]);
                for f in &row.ends[..i] {
                    faults += i32::from(p.beyond(e.side, self.paths[f.chain], f.side));
                }
                for (k, q) in self.paths.iter().enumerate() {
                    if !separated(p.ends[0], p.ends[1], q.ends[0], q.ends[1]) {
                        let c = &self.mesh.chains[k];
                        let shared = |x| c.nodes[0] == x || c.nodes.last() == Some(&x);
                        if !shared(v) && !shared(e.far) && p.hits(*q) {
                            faults += 1;
                        }
                    }
                }
            }
            if faults > 0 {
                count += i64::from(faults);
                bad.push(v);
            }
        }
        (count, bad)
    }

    fn climb(&mut self, v: usize, r: i32) {
        let near = Neighbourhood::new(self, v, r);
        let [x, y] = self.at[v];
        let r = if self.mesh.junctions[v].fixed { 0 } else { r };
        let mut best = self.try_at(v, [x, y], &near, true);
        for dx in -r..=r {
            for dy in -r..=r {
                let m = self.try_at(v, [x + dx, y + dy], &near, false);
                if (self.stage == Stage::Repair || m.cost.faults == 0) && m.cost.score() < best.cost.score() {
                    best = m;
                }
            }
        }
        self.apply(v, best);
    }

    // Keep the best legal drawing during cooling. Each delta covers
    // exactly the changed terms: the moved site, its incident chains
    // and the turn costs at their other ends.
    fn polish(&mut self, rng: &mut Random, order: &mut [usize]) {
        self.stage = Stage::Cool;
        let mut best = self.clone();
        let (mut energy, mut minimum) = (0., 0.);

        let mut bends = 0isize;
        for sweep in 0..140 {
            let heat =
                if sweep < 80 { 10. * (1. - sweep as f64 / 80.).powi(2) } else { 8. * (1. - (sweep - 80) as f64 / 60.).powi(2) };
            let heat = heat * self.heat;
            for i in 0..order.len() {
                let j = i + rng.index(order.len() - i);
                order.swap(i, j);
                let v = order[i];
                if self.mesh.junctions[v].fixed {
                    continue;
                }
                let [x, y] = self.at[v];
                let r = if sweep < 80 { 1 } else { 2 };
                let near = Neighbourhood::new(self, v, r);
                let old = self.try_at(v, [x, y], &near, true);
                let size = (2 * r + 1) as usize;
                let at = [x + rng.index(size) as i32 - r, y + rng.index(size) as i32 - r];
                let m = self.try_at(v, at, &near, false);
                let delta = m.cost.soft - old.cost.soft;
                if m.cost.faults == 0 && (delta < 0. || rng.unit() < (-delta / heat).exp()) {
                    let count = |x: Move| x.paths.iter().filter(|p| p.turns()).count() as isize;
                    bends += count(m) - count(old);
                    self.apply(v, m);
                    energy += delta;
                }
            }
            // Rank saved layouts more strongly by bends than trial moves.
            let rank = energy + 3. * bends as f64;
            if rank < minimum {
                best.clone_from(self);
                minimum = rank;
            }
        }
        *self = best;
        self.stage = Stage::Finish;
        for _ in 0..4 {
            for &v in order.iter() {
                self.climb(v, 3);
            }
        }
    }

    fn solve(&mut self, rng: &mut Random) -> bool {
        // Verify an exact unit grid before accepting it unchanged.
        // There are no interior bends or spacing errors to improve.
        if self.mesh.walks.is_empty()
            && self.scale == 1.
            && self.mesh.active.iter().all(|&v| point(self.at[v]) == self.mesh.targets[v])
            && self
                .paths
                .iter()
                .zip(&self.mesh.chains)
                .all(|(p, c)| !p.turns() && length(p.ends[0], p.ends[1]) == c.edges.len() as f64)
            && self.conflicts().0 == 0
        {
            return true;
        }
        // An isolated sampled circle already has a symmetric lattice
        // guide. Optimizing its bearings independently breaks symmetry.
        if self.mesh.active.iter().all(|&v| self.mesh.corners[v])
            && self.paths.iter().all(|p| !p.turns())
            && self.conflicts().0 == 0
        {
            return true;
        }
        let mut order = self.mesh.active.clone();
        for pass in 0..5 {
            for i in 0..order.len() {
                let j = i + rng.index(order.len() - i);
                order.swap(i, j);
                self.climb(order[i], if pass == 0 { 2 } else { 1 });
            }
        }
        // Search near unresolved conflicts. Restart each cooling run
        // from the drawing with the fewest remaining violations.
        let (mut best_count, mut bad) = self.conflicts();
        let mut best = self.clone();
        let pinned = self.mesh.pins.iter().any(Option::is_some);
        for round in 0..if pinned { 45 } else { 90 } {
            if bad.is_empty() {
                break;
            }
            let temp = 70. * (1. - (round % 15) as f64 / 15.).powi(2) + 1.;
            for _ in 0..bad.len() * 6 {
                let mut v = bad[rng.index(bad.len())];
                for _ in 0..rng.index(3) {
                    let ends = &self.mesh.junctions[v].ends;
                    v = ends[rng.index(ends.len())].far;
                }
                if self.mesh.junctions[v].fixed {
                    continue;
                }
                let near = Neighbourhood::new(self, v, 1);
                let [x, y] = self.at[v];
                let old = self.try_at(v, [x, y], &near, true);
                let at = [x + rng.index(3) as i32 - 1, y + rng.index(3) as i32 - 1];
                let m = self.try_at(v, at, &near, false);
                let diff = m.cost.score() - old.cost.score();
                if diff < 0. || rng.unit() < (-diff / temp).exp() {
                    self.apply(v, m);
                }
            }
            for &v in &bad {
                self.climb(v, 1);
                if round % 10 == 0 && pinned {
                    for end in &self.mesh.junctions[v].ends {
                        self.climb(end.far, 4);
                    }
                    self.climb(v, 4);
                }
            }
            let (count, next) = self.conflicts();
            bad = next;
            if count < best_count {
                best_count = count;
                best = self.clone();
            } else if round % 15 == 14 {
                self.clone_from(&best);
                bad = self.conflicts().1;
            }
        }
        if best_count != 0 {
            return false;
        }
        self.polish(rng, &mut order);
        self.conflicts().0 == 0
    }

    fn expand(&self, g: &Graph) -> Routed {
        let mut at: Vec<_> = self.at.iter().copied().map(point).collect();
        let mut paths = vec![Vec::new(); g.edges.len()];
        for (chain, &path) in self.mesh.chains.iter().zip(&self.paths) {
            let [a, b] = path.ends;
            let bend = length(a, path.bend);
            let total = length(a, b);
            let n = chain.edges.len();
            let mut prev = 0.;
            for (j, &e) in chain.edges.iter().enumerate() {
                let (u, v) = (chain.nodes[j], chain.nodes[j + 1]);
                let t = total * ((j + 1) as f64 / n as f64);
                if j + 1 < n {
                    let (p, q, r) =
                        if t <= bend { (a, path.bend, t / bend) } else { (path.bend, b, (t - bend) / (total - bend)) };
                    at[v] = std::array::from_fn(|k| f64::from(p[k]) + f64::from(q[k] - p[k]) * r);
                }
                let mut course = vec![at[u]];
                if prev < bend && bend < t {
                    course.push(point(path.bend));
                }
                course.push(at[v]);
                if g.edges[e].ends[0] != u {
                    course.reverse();
                }
                paths[e] = course;
                prev = t;
            }
        }
        // Isolated stations have no incident edge to participate in the search.
        for &v in &self.mesh.isolated {
            let mut a = self.at[v];
            while self.paths.iter().any(|p| p.hits(Path::new(a, a, 0, false))) || at[..v].contains(&point(a)) {
                a[0] += 1;
            }
            at[v] = point(a);
        }
        Routed { at, paths }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        graph::{self, Edge, Node},
        model::{Map, Network},
        quality, shape,
    };
    use std::time::Instant;

    fn diff(a: Point, b: Point) -> Point {
        [a[0] - b[0], a[1] - b[1]]
    }
    fn det(a: Point, b: Point) -> f64 {
        a[0] * b[1] - a[1] * b[0]
    }
    fn dot(a: Point, b: Point) -> f64 {
        a[0] * b[0] + a[1] * b[1]
    }

    // Parameterise both segments independently of the integer grid search.
    fn intersection(a: Point, b: Point, c: Point, d: Point) -> Option<(f64, f64)> {
        let (u, v, w) = (diff(b, a), diff(d, c), diff(c, a));
        let den = det(u, v);
        (den.abs() > 1e-10).then(|| (det(w, v) / den, det(w, u) / den))
    }

    fn on(p: Point, a: Point, b: Point) -> bool {
        det(diff(p, a), diff(b, a)).abs() < 1e-8 && dot(diff(p, a), diff(p, b)) < 1e-8
    }

    // Check the public output, including bends and contacts at fractional stops.
    fn check(g: &Graph, r: &Routed) {
        check_geometry(g, r, true, true);
    }

    fn check_geometry(g: &Graph, r: &Routed, integer: bool, shortest: bool) {
        assert_eq!(g.nodes.len(), r.at.len());
        assert_eq!(g.edges.len(), r.paths.len());
        let mut incident = vec![Vec::new(); g.nodes.len()];
        for (i, e) in g.edges.iter().enumerate() {
            let p = &r.paths[i];
            let [a, b] = e.ends;
            assert!(p.len() >= 2 && (!shortest || p.len() <= 3));
            assert_eq!([p[0], p[p.len() - 1]], [r.at[a], r.at[b]]);
            incident[a].push((i, b, p[1]));
            incident[b].push((i, a, p[p.len() - 2]));
            for s in p.windows(2) {
                let [x, y] = diff(s[0], s[1]).map(f64::abs);
                assert!(x.max(y) > 1e-8 && (x < 1e-8 || y < 1e-8 || (x - y).abs() < 1e-8));
                for (v, &q) in r.at.iter().enumerate() {
                    assert!(e.ends.contains(&v) || !on(q, s[0], s[1]), "edge {i} touches node {v}");
                }
                for (j, q) in r.paths[..i].iter().enumerate() {
                    for t in q.windows(2) {
                        if let Some((u, v)) = intersection(s[0], s[1], t[0], t[1]) {
                            let closed = -1e-8..=1. + 1e-8;
                            if closed.contains(&u) && closed.contains(&v) {
                                assert!(
                                    e.ends
                                        .iter()
                                        .any(|&h| g.edges[j].ends.contains(&h) && s.contains(&r.at[h]) && t.contains(&r.at[h])),
                                    "edges {i} and {j} meet at {s:?} and {t:?}"
                                );
                            }
                        } else {
                            for v in [s, t] {
                                let w = if v == s { t } else { s };
                                for &q in v {
                                    if on(q, w[0], w[1]) {
                                        assert!(
                                            e.ends.iter().any(|&h| g.edges[j].ends.contains(&h) && r.at[h] == q),
                                            "overlap at {i} and {j}"
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            }
            for turn in p.windows(3) {
                assert!(dot(diff(turn[0], turn[1]), diff(turn[2], turn[1])) <= 1e-8, "sharp path turn");
            }
            if shortest && p.len() == 3 {
                let (u, v) = (diff(p[0], p[1]), diff(p[2], p[1]));
                assert!(det(u, v).abs() > 1e-9 && (dot(u, v) + det(u, v).abs()).abs() < 1e-8);
            }
        }
        for (i, edges) in incident.iter().enumerate() {
            let p = r.at[i];
            assert!(p.iter().all(|x| x.is_finite()) && !r.at[..i].contains(&p));
            if integer && (edges.len() != 2 || g.nodes[i].lines.len() > 1 || g.nodes[i].station.is_none()) {
                assert_eq!(p, p.map(f64::round));
            }
            let ordered = |actual: bool| {
                let mut list: Vec<_> = edges
                    .iter()
                    .map(|&(e, b, q)| {
                        let [x, y] = if actual { diff(q, p) } else { diff(g.nodes[b].at, g.nodes[i].at) };
                        (e, y.atan2(x))
                    })
                    .collect();
                list.sort_by(|a, b| a.1.total_cmp(&b.1));
                let mut ids: Vec<_> = list.iter().map(|&(e, _)| e).collect();
                if let Some(index) = ids.iter().enumerate().min_by_key(|(_, x)| *x).map(|(index, _)| index) {
                    ids.rotate_left(index);
                }
                ids
            };
            assert_eq!(ordered(true), ordered(false), "rotation at {i}");
            for (j, &(a, _, q)) in edges.iter().enumerate() {
                for &(b, _, s) in &edges[..j] {
                    let follows = edges.len() == 2
                        || g.edges[a].lines.iter().any(|l| {
                            g.edges[b].lines.contains(l)
                                && edges.iter().filter(|&&(k, _, _)| g.edges[k].lines.contains(l)).count() == 2
                        });
                    if follows {
                        assert!(dot(diff(q, p), diff(s, p)) <= 1e-8, "sharp turn at {i}");
                    }
                }
            }
        }
    }

    #[test]
    fn bad_inputs() {
        let mut g = Graph::default();
        let options = Options::default();
        assert!(lay_out(&g, &[], &options).is_ok());
        g.nodes.push(Node::default());
        assert!(lay_out(&g, &[], &options).is_err());
        assert!(lay_out(&g, &[[f64::NAN, 0.]], &options).is_err());
        g.edges.push(Edge { ends: [0, usize::MAX], lines: vec![] });
        assert!(lay_out(&g, &[[0., 0.]], &options).is_err());
    }
    #[test]
    fn regular_ring_and_fractional_stops() {
        let mut g = Graph::default();
        let octagon = [[1., 0.], [4., 0.], [5., 1.], [5., 4.], [4., 5.], [1., 5.], [0., 4.], [0., 1.]];
        let mut targets = Vec::new();
        for (i, p) in octagon.iter().enumerate() {
            targets.push(*p);
            targets.push(std::array::from_fn(|k| (p[k] + octagon[(i + 1) % 8][k]) * 0.5));
        }
        for (i, &at) in targets.iter().enumerate() {
            g.nodes.push(Node { at, station: Some(i), lines: vec![0] });
            g.edges.push(Edge { ends: [(i + 1) % targets.len(), i], lines: vec![0] });
        }
        let result = lay_out(&g, &targets, &Options::default()).unwrap();
        check(&g, &result);
        assert_eq!(result.at, targets);
        assert!(result.paths.iter().all(|p| p.len() == 2));
    }

    #[test]
    fn crowded_chain_and_isolates() {
        let mut g = Graph::default();
        for i in 0..12 {
            g.nodes.push(Node { station: Some(i), at: [i as f64, 0.], lines: vec![0] });
            if (1..9).contains(&i) {
                g.edges.push(Edge { ends: [i, i - 1], lines: vec![0] });
            }
        }
        let res = lay_out(&g, &[[0.; 2]; 12], &Options::default()).unwrap();
        check(&g, &res);
        for w in res.at[..9].windows(3) {
            assert!((shape::distance(w[0], w[1]) - shape::distance(w[1], w[2])).abs() < 1e-8);
        }
    }
    #[test]
    fn regular_circle() {
        let mut g = Graph::default();
        for i in 0..24 {
            let a = std::f64::consts::TAU * (i as f64) / 24.;
            g.nodes.push(Node { station: Some(i), at: [4. * a.cos(), 4. * a.sin()], lines: vec![0] });
            g.edges.push(Edge { ends: [i, (i + 1) % 24], lines: vec![0] });
        }
        let targets: Vec<_> = g.nodes.iter().map(|n| n.at).collect();
        let r = lay_out(&g, &targets, &Options::default()).unwrap();
        check(&g, &r);
        for i in 0..12 {
            for k in 0..2 {
                assert!((r.at[i][k] + r.at[i + 12][k] - r.at[0][k] - r.at[12][k]).abs() < 1e-8);
            }
        }
        assert!(r.paths.iter().all(|p| p.len() == 2));
    }

    #[test]
    fn disconnected_lines() {
        let mut g = Graph::default();
        let mut targets = Vec::new();
        for i in 0..400 {
            let line = i / 20;
            let at = [(i % 20) as f64, 4. * line as f64];
            targets.push(at);
            g.nodes.push(Node { at, station: Some(i), lines: vec![line] });
            if i % 20 != 0 {
                g.edges.push(Edge { ends: [i - 1, i], lines: vec![line] });
            }
        }
        let r = lay_out(&g, &targets, &Options::default()).unwrap();
        check(&g, &r);
        assert_eq!(r.at, targets);
    }

    #[test]
    fn dense_grid() {
        let mut g = Graph::default();
        for i in 0..400 {
            let (x, y) = (i % 20, i / 20);
            g.nodes.push(Node { at: [x as f64, y as f64], station: Some(i), lines: vec![x, 20 + y] });
            if x > 0 {
                g.edges.push(Edge { ends: [i - 1, i], lines: vec![20 + y] });
            }
            if y > 0 {
                g.edges.push(Edge { ends: [i - 20, i], lines: vec![x] });
            }
        }
        let targets: Vec<_> = g.nodes.iter().map(|v| v.at).collect();
        let r = lay_out(&g, &targets, &Options::default()).unwrap();
        check(&g, &r);
        assert_eq!(r.at, targets);

        // Leave a small displacement at every junction so the timing
        // includes the search, not just verification of a perfect grid.
        let offset: Vec<_> = targets.iter().map(|&[x, y]| [x + 0.2 * y.cos(), y + 0.2 * x.sin()]).collect();
        let start = Instant::now();
        let r = lay_out(&g, &offset, &Options::default()).unwrap();
        eprintln!("400-node displaced grid {:?}", start.elapsed());
        check(&g, &r);
    }

    #[test]
    fn cut_open_grid() {
        let mut g = Graph::default();
        for v in 0..81 {
            g.nodes.push(Node { at: [(v % 9) as f64, (v / 9) as f64], station: Some(v), lines: vec![] });
            if v % 9 > 0 {
                g.edges.push(Edge { ends: [v, v - 1], lines: vec![v / 9] });
            }
            if v >= 9 {
                g.edges.push(Edge { ends: [v - 9, v], lines: vec![9 + v % 9] });
            }
        }
        let t = vec![[0.; 2]; g.nodes.len()];
        let r = unfold(&g, &rotation(&g, &t).unwrap());
        check_geometry(&g, &r, true, false);
    }

    #[test]
    fn all_ports_in_separate_components() {
        let mut g = Graph::default();
        for i in 0..2 {
            let v = g.nodes.len();
            g.nodes.push(Node { at: [i as f64 * 4., 0.], ..Node::default() });
            for j in 0..8 {
                let angle = j as f64 * std::f64::consts::FRAC_PI_4;
                let at = [g.nodes[v].at[0] + angle.cos(), angle.sin()];
                g.edges.push(Edge { ends: [v, g.nodes.len()], lines: vec![j % 4] });
                g.nodes.push(Node { at, station: Some(g.nodes.len()), ..Node::default() });
            }
        }
        let targets = vec![[0.; 2]; g.nodes.len()];
        let adj = rotation(&g, &targets).unwrap();
        let r = unfold(&g, &adj);
        check_geometry(&g, &r, true, false);
        assert_eq!(r.paths, unfold(&g, &adj).paths);
    }

    #[test]
    fn too_many_tracks_for_eight_directions() {
        let mut g = Graph::default();
        g.nodes.push(Node::default());
        for v in 1..=9 {
            let a = (v as f64) * std::f64::consts::TAU / 9.;
            g.nodes.push(Node { at: [a.cos(), a.sin()], ..Node::default() });
            g.edges.push(Edge { ends: [v, 0], ..Edge::default() });
        }
        let targets: Vec<_> = g.nodes.iter().map(|v| v.at).collect();
        assert!(matches!(lay_out(&g, &targets, &Options::default()), Err(Error::NoLayout)));
    }

    #[test]
    fn crossing_and_reversed_edges() {
        let mut g = Graph::default();
        let targets = [[0., 0.], [-1., 0.], [1., 0.], [0., -1.], [0., 1.]];
        for (i, &at) in targets.iter().enumerate() {
            g.nodes.push(Node { at, station: (i != 0).then_some(i), ..Node::default() });
            if i != 0 {
                g.edges.push(Edge { ends: if i % 2 == 0 { [i, 0] } else { [0, i] }, lines: vec![(i - 1) / 2] });
            }
        }
        let r = lay_out(&g, &[[0., 0.]; 5], &Options::default()).unwrap();
        check(&g, &r);
    }

    // Follow each service through unmarked crossings before looking up a
    // scheduled hop. An express can also pass stations on a local track.
    fn sharp_turns(net: &Network, g: &Graph, r: &Routed) -> usize {
        use std::collections::{BTreeMap, VecDeque};
        let index: BTreeMap<_, _> = net.stations.iter().zip(&g.node_of).filter_map(|(s, &n)| Some((&s.id, n?))).collect();
        let mut adj = BTreeMap::new();
        for (e, edge) in g.edges.iter().enumerate() {
            for &v in &edge.ends {
                if g.nodes[v].station.is_none() {
                    continue;
                }
                for &line in &edge.lines {
                    let (mut w, mut f) = (other(g, e, v), e);
                    let mut left = g.edges.len();
                    while g.nodes[w].station.is_none() {
                        assert!(left > 0, "cycle without a station");
                        left -= 1;
                        f = g.straight_on(w, f, line).expect("broken crossing");
                        w = other(g, f, w);
                    }
                    adj.entry((line, v)).or_insert_with(Vec::new).push((w, e));
                }
            }
        }
        let mut sharp = 0;
        for (line, service) in net.lines.iter().enumerate() {
            for path in &service.paths {
                let mut visits: Vec<_> = path.iter().map(|s| index[s]).collect();
                visits.dedup();
                if visits.len() > 2 && visits.first() == visits.last() {
                    visits.push(visits[1]);
                }
                for stops in visits.windows(3) {
                    let [a, b, c] = [stops[0], stops[1], stops[2]];
                    if a == c {
                        continue;
                    }
                    let next = |goal| {
                        let mut queue = VecDeque::from([(b, None)]);
                        let mut seen = vec![false; g.nodes.len()];
                        seen[b] = true;
                        while let Some((v, first)) = queue.pop_front() {
                            for &(w, e) in &adj[&(line, v)] {
                                let start = first.unwrap_or(e);
                                if w == goal {
                                    let p = &r.paths[start];
                                    return diff(p[if g.edges[start].ends[0] == b { 1 } else { p.len() - 2 }], r.at[b]);
                                }
                                if !seen[w] && !visits.contains(&w) {
                                    seen[w] = true;
                                    queue.push_back((w, Some(start)));
                                }
                            }
                        }
                        panic!("missing track on line {line} from {b} to {goal}")
                    };
                    if dot(next(a), next(c)) > 1e-8 {
                        sharp += 1;
                    }
                }
            }
        }
        sharp
    }

    fn hits_walk(map: &Map, [a, b]: [usize; 2]) -> bool {
        let [p, q] = [a, b].map(|v| map.stations[v].at);
        map.stations.iter().enumerate().any(|(i, s)| i != a && i != b && on(s.at, p, q))
            || map.tracks.iter().any(|track| {
                if track.points.contains(&p) && track.points.contains(&q) {
                    return false;
                }
                track.points.windows(2).any(|s| {
                    if let Some((t, u)) = intersection(p, q, s[0], s[1]) {
                        (1e-8..1. - 1e-8).contains(&t) && (-1e-8..=1. + 1e-8).contains(&u)
                    } else {
                        s.iter().any(|&x| x != p && x != q && on(x, p, q))
                    }
                })
            })
    }

    // With the cyclic order at each junction fixed, a walk between
    // stations on different faces has to cross track. Trace both sides
    // of each edge, independently of the positions in the finished map.
    fn faces(g: &Graph) -> Vec<Vec<usize>> {
        let points: Vec<_> = g.nodes.iter().map(|v| v.at).collect();
        let adj = rotation(g, &points).unwrap();
        let mut seen = std::collections::BTreeSet::new();
        let mut faces = vec![Vec::new(); adj.len()];
        for (start, edges) in adj.iter().enumerate() {
            for &first in edges {
                let id = seen.len();
                let (mut v, mut e) = (start, first);
                while seen.insert((v, e)) {
                    faces[v].push(id);
                    v = other(g, e, v);
                    let row = &adj[v];
                    let slot = row.iter().position(|&f| f == e).unwrap();
                    e = row[(slot + 1) % row.len()];
                }
            }
        }
        faces
    }

    #[test]
    fn walk_contacts() {
        let walk = [[0, 0], [2, 0]];
        assert!(blocks(walk, Path::new([1, -1], [1, 1], 0, false)));
        assert!(blocks(walk, Path::new([0, 0], [1, 0], 0, false)));
        assert!(!blocks(walk, Path::new([0, 0], [0, 1], 0, false)));
        assert!(!blocks(walk, Path::new([2, 0], [0, 0], 0, false)));
    }

    #[test]
    fn walking_transfers() {
        for name in ["berlin", "chengdu", "guangzhou", "london", "paris", "tokyo", "vienna"] {
            let bytes = match std::fs::read(format!("../../examples/{name}.json")) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                result => result.unwrap(),
            };
            let network: Network = serde_json::from_slice(&bytes).unwrap();
            let g = graph::build(&network).unwrap();
            let options = Options::default();
            let start = Instant::now();
            let map = crate::lay_out(&network, &options).unwrap();
            let elapsed = start.elapsed();
            let report = quality::measure_network(&network, &g, &map);
            let mut sum = 0.;
            let mut max = 0f64;
            let mut min = f64::INFINITY;
            let mut crosses = 0;
            let mut outside = 0;
            assert_eq!(map.links.len(), g.links.len());
            // Compare finished maps, since making room for names moves
            // stations again. Bounds record the remaining long walks too.
            let (baseline, mean_limit, longest, blocked) = match name {
                "berlin" => (16, 0., 0., 0),
                "chengdu" => (89, 1.5, 2., 0),
                "guangzhou" => (90, 0., 0., 0),
                "london" => (166, 2.25, 4.8, 2),
                "paris" => (107, 1.9, 2.5, 0),
                "tokyo" => (118, 1.9, 2.9, 0),
                "vienna" => (8, 0., 0., 0),
                _ => unreachable!(),
            };
            assert!(report.bends * 100 <= baseline * 105, "{name} bends: {}", report.bends);
            let faces = faces(&g);
            for (&[a, b], &[v, w]) in map.links.iter().zip(&g.links) {
                let d = shape::distance(map.stations[a].at, map.stations[b].at);
                let hit = hits_walk(&map, [a, b]);
                assert!(
                    !map.stations
                        .iter()
                        .enumerate()
                        .any(|(i, s)| i != a && i != b && on(s.at, map.stations[a].at, map.stations[b].at)),
                    "{name}: station on {a}-{b}"
                );
                assert!(!hit || faces[v].iter().all(|id| !faces[w].contains(id)), "{name}: avoidable crossing on {a}-{b}");
                crosses += usize::from(hit);
                outside += usize::from(!(1. - 1e-7..=2. + 1e-7).contains(&d));
                sum += d;
                max = max.max(d);
                min = min.min(d);
                eprintln!("  {name} {a}-{b} {d:.2} hit={hit}");
                assert!(d.is_finite() && d > 0. && d <= longest, "{name} {a}-{b} length {d}");
            }
            if map.links.is_empty() {
                min = 0.;
            }
            let mean = sum / map.links.len().max(1) as f64;
            eprintln!(
                "MAP {name} {} {:.3} {mean:.3}/{max:.3} min{min:.2} out{outside} cross{crosses} {elapsed:.2?} hard{} ring{:.2}",
                report.bends, report.direction_error, report.hard_violations, report.ring_error
            );
            let outside_limit = match name {
                "london" => 18,
                "paris" => 2,
                "chengdu" => 2,
                "tokyo" => 6,
                _ => 0,
            };
            assert!(outside <= outside_limit, "{name}: {outside} walks outside one to two cells");
            assert!(mean <= mean_limit && crosses <= blocked, "{name}: {mean} cells, {crosses} blocked");
            assert_eq!(report.hard_violations, 0, "{name}");
        }
    }

    #[test]
    fn cities() {
        for name in ["tiny", "vienna", "berlin", "chengdu", "guangzhou", "london", "paris", "tokyo"] {
            let path = format!("../../examples/{name}.json");
            let bytes = match std::fs::read(&path) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                result => result.unwrap(),
            };
            let network: Network = serde_json::from_slice(&bytes).unwrap();
            let g = graph::build(&network).unwrap();
            let options = Options::default();
            let targets = shape::plan(&g, &options);
            let start = Instant::now();
            let res = lay_out(&g, &targets, &options);
            let elapsed = start.elapsed();
            let r = res.unwrap_or_else(|_| panic!("{name}: no layout"));
            let rings = circuits(&g);
            let mut checked = 0;
            for ring in rings {
                let n = ring.len();
                if n < 8 {
                    continue;
                }
                let mut directions = Vec::new();
                let mut lengths = Vec::new();
                let mut d = 0.;
                for i in 0..n {
                    let (a, b) = (ring[i], ring[(i + 1) % n]);
                    let e = g.edges.iter().position(|e| e.ends.contains(&a) && e.ends.contains(&b)).unwrap();
                    let mut p = r.paths[e].clone();
                    if p[0] != r.at[a] {
                        p.reverse();
                    }
                    for s in p.windows(2) {
                        d += shape::distance(s[0], s[1]);
                        let dir = ((angle(s[0], s[1]) / std::f64::consts::FRAC_PI_4).round() as i32).rem_euclid(8);
                        if directions.last() != Some(&dir) {
                            directions.push(dir);
                        }
                    }
                    if g.nodes[b].station.is_some() {
                        lengths.push(d);
                        d = 0.;
                    }
                }
                lengths[0] += d;
                if directions.first() == directions.last() {
                    directions.pop();
                }
                assert_eq!(directions.len(), 8, "{name} ring corners");
                let step = (directions[1] - directions[0]).rem_euclid(8);
                assert!(matches!(step, 1 | 7));
                for i in 0..8 {
                    assert_eq!((directions[(i + 1) % 8] - directions[i]).rem_euclid(8), step);
                    assert_eq!((directions[(i + 4) % 8] - directions[i]).rem_euclid(8), 4);
                }
                let spread = lengths.iter().copied().fold(0., f64::max) - lengths.iter().copied().fold(f64::INFINITY, f64::min);
                assert!(spread < 1e-8, "{name} uneven ring: {spread}");
                checked += 1;
            }
            if matches!(name, "chengdu" | "guangzhou" | "london" | "tokyo") {
                assert_eq!(checked, 1, "{name}");
            }
            check_geometry(&g, &r, checked == 0, true);
            assert_eq!(sharp_turns(&network, &g, &r), 0, "sharp service turns in {name}");
            let order: Vec<_> = g.edges.iter().map(|e| e.lines.clone()).collect();
            let map = Map::assemble(&network, &g, &r, &order, Vec::new());
            let report = quality::measure_network(&network, &g, &map);
            // The quality check counts the ends of through tracks at
            // skipped stops even when their markers are offset in the SVG.
            let passed = g
                .edges
                .iter()
                .map(|e| {
                    e.ends
                        .iter()
                        .filter(|&&v| {
                            let node = &g.nodes[v];
                            node.station.is_some() && e.lines.iter().any(|l| !node.lines.contains(l))
                        })
                        .count()
                })
                .sum::<usize>();
            assert!(report.station_hits <= passed, "{name}");
            assert_eq!(report.hard_violations, report.station_hits, "{name}");
            let limits = match name {
                "vienna" => Some((11, 1.0, 14.7)),
                "berlin" => Some((22, 1.0, 21.5)),
                "chengdu" => Some((113, 1.41, 18.3)),
                "london" => Some((184, 1.41, 22.6)),
                "paris" => Some((128, 1.05, 16.6)),
                "tokyo" => Some((123, 1.24, 17.9)),
                _ => None,
            };
            if let Some((bends, detour, direction)) = limits {
                assert!(
                    report.bends <= bends && report.worst_detour <= detour + 1e-8 && report.direction_error <= direction,
                    "{name} {report:?}"
                );
            }
            eprintln!(
                "{name} bends={} detour={:.4} direction={:.3} ring={:.2} spacing={:.3} elapsed={elapsed:?}",
                report.bends, report.worst_detour, report.direction_error, report.ring_error, report.spacing
            );
        }
    }
}
