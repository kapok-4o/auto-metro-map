//! Change track lengths without changing bearings.
//!
//! A bend is a vertex just like a station. Sharing its two coordinates between
//! incident segments closes every cycle without enumerating a cycle basis.
//! Eliminate the normal component of each segment exactly, then optimize the
//! remaining coordinates subject to lower bounds on lengths and clearances.

use crate::{
    graph::Graph,
    label, math,
    model::{Network, Options, Point},
    route::Routed,
};
use std::{collections::BTreeMap, f64::consts::SQRT_2};

pub(crate) mod compact;
pub(crate) mod fold;
mod intervals;
mod packing;
pub(crate) mod paper;
pub(crate) mod rows;

/// Space stops for the requested language and text height.
pub fn fit(network: &Network, graph: &Graph, routed: &Routed, options: &Options) -> Routed {
    adjust(network, graph, routed, &[], options, routed, &[]).unwrap_or_else(|| routed.clone())
}

/// Widen both the adjacent hops and the space beside unlabelled stations.
/// Indices refer to graph nodes, including when several platforms were merged.
pub fn open_up(network: &Network, graph: &Graph, routed: &Routed, crowded: &[usize], options: &Options) -> Routed {
    if !crowded.is_empty() {
        if let Some(result) = adjust(network, graph, routed, crowded, options, routed, &[]) {
            return result;
        }
    }
    routed.clone()
}

pub(crate) fn dilate(routed: &Routed, factor: f64) -> Option<Routed> {
    let mut larger = routed.clone();
    for p in larger.at.iter_mut().chain(larger.paths.iter_mut().flatten()) {
        *p = p.map(|v| v * factor);
        if !p.iter().all(|v| v.is_finite()) {
            return None;
        }
    }
    Some(larger)
}

fn delta(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}

fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

pub(crate) fn bearing(a: Point, b: Point) -> Option<Point> {
    let [x, y] = delta(b, a);
    let length = x.abs().max(y.abs());
    if !length.is_finite() || length < 1e-10 {
        return None;
    }
    let step = [x, y].map(|v| (v / length).round());
    if [x, y].into_iter().zip(step).any(|(v, s)| (v - s * length).abs() > 1e-8) {
        return None;
    }
    Some(step.map(|v| v / math::hypot(step[0], step[1])))
}

/// Nearest signed grid step and perpendicular distance to its line, in cells.
pub(crate) fn nearest_step(a: Point, b: Point) -> (Point, f64) {
    let [x, y] = delta(b, a);
    let diagonal = (x.abs() - y.abs()).abs() / SQRT_2;
    if diagonal < x.abs().min(y.abs()) {
        ([x.signum(), y.signum()], diagonal)
    } else if x.abs() > y.abs() {
        ([x.signum(), 0.], y.abs())
    } else {
        ([0., y.signum()], x.abs())
    }
}

/// Fit just the segment bearings, before applying any spacing or ring preferences.
/// A node has one pair of unknowns no matter how many paths meet there.
pub(crate) fn snap_bearings(graph: &Graph, routed: &Routed) -> Option<Routed> {
    let mesh = Mesh::new(graph, routed)?;
    let mut basis = Basis(vec![None; 2 * mesh.points.len()]);
    for path in &mesh.paths {
        for &[a, b] in path.array_windows() {
            let ([x, y], _) = nearest_step(mesh.points[a], mesh.points[b]);
            basis.constrain(distance([a, b], [-y, x]));
        }
    }
    let initial: Vec<_> = mesh.points.iter().flatten().copied().collect();
    let coords = basis.expand();
    let goals = coords.iter().cloned().zip(&initial).map(|(row, &target)| (row, target, 1.)).collect();
    let problem = Problem { coords, goals, bounds: vec![], walks: vec![] };
    let points = problem.solve(&initial)?;
    Some(mesh.routed(graph.nodes.len(), &points))
}

// All linear forms are homogeneous. Scaling the solution can therefore
// absorb the last few ulps of a binding inequality without rotating a line.
type Row = Vec<(usize, f64)>;

fn add_to(sum: &mut BTreeMap<usize, f64>, row: &Row, scale: f64) {
    for &(i, a) in row {
        *sum.entry(i).or_default() += scale * a;
    }
}

fn combine(parts: impl IntoIterator<Item = (Row, f64)>) -> Row {
    let mut sum = BTreeMap::new();
    for (row, w) in parts {
        add_to(&mut sum, &row, w);
    }
    sum.into_iter().filter(|&(_, w)| w.abs() > 1e-12).collect()
}

fn distance([a, b]: [usize; 2], [x, y]: Point) -> Row {
    vec![(2 * a, -x), (2 * a + 1, -y), (2 * b, x), (2 * b + 1, y)]
}

fn value(row: &[(usize, f64)], x: &[f64]) -> f64 {
    row.iter().map(|&(i, a)| x[i] * a).sum()
}

// A reduced coordinate often refers to one free variable. Borrow its
// terms instead of allocating a copy for every occurrence in a row.
fn substitute(coords: &[Row], row: &Row) -> Row {
    let mut sum = BTreeMap::new();
    for &(i, weight) in row {
        if weight != 0. {
            add_to(&mut sum, &coords[i], weight);
        }
    }
    sum.into_iter().filter(|&(_, w)| w.abs() > 1e-12).collect()
}

struct Basis(Vec<Option<Row>>);

impl Basis {
    // Each pivot depends only on lower indices. Horizontal and vertical
    // segments normally eliminate a coordinate with just one substitution.
    fn constrain(&mut self, equation: Row) {
        let mut row = BTreeMap::new();
        add_to(&mut row, &equation, 1.);
        while let Some((i, w)) = row.pop_last() {
            if w.abs() < 1e-10 {
                continue;
            }
            if let Some(expr) = &self.0[i] {
                add_to(&mut row, expr, w);
            } else {
                self.0[i] = Some(row.into_iter().filter(|&(_, a)| a.abs() > 1e-12).map(|(j, a)| (j, -a / w)).collect());
                break;
            }
        }
    }

    fn expand(self) -> Vec<Row> {
        let mut coords: Vec<Row> = Vec::new();
        for (i, row) in self.0.into_iter().enumerate() {
            coords.push(match row {
                None => vec![(i, 1.)],
                Some(terms) => substitute(&coords, &terms),
            });
        }
        coords
    }
}

struct Walk {
    axes: [Row; 2],
    // The solver aims inside the final limit to allow for roundoff.
    cap: f64,
    limit: f64,
}

struct Problem {
    coords: Vec<Row>,
    goals: Vec<(Row, f64, f64)>,
    bounds: Vec<(Row, f64, f64)>,
    walks: Vec<Walk>,
}

impl Problem {
    fn reduce(&self, row: &Row) -> Row {
        substitute(&self.coords, row)
    }

    fn prefer(&mut self, row: &Row, target: f64, weight: f64) {
        self.goals.push((self.reduce(row), target, weight));
    }

    fn require(&mut self, row: &Row, minimum: f64) {
        self.bounds.push((self.reduce(row), minimum, 0.));
    }

    // Keep the routed direction as a preference. A circular limit lets
    // either endpoint slide sideways to clear a name or a parallel line.
    fn walks(&mut self, graph: &Graph, routed: &Routed, stops: &[Stop], relax: &[usize]) -> Option<()> {
        for &[a, b] in &graph.links {
            let (left, right) = (stops.get(a)?, stops.get(b)?);
            let [x, y] = delta(*routed.at.get(b)?, *routed.at.get(a)?);
            let d = math::hypot(x, y);
            if a == b {
                continue;
            }
            if d < 1e-8 || !d.is_finite() {
                return None;
            }
            let rows = [[1., 0.], [0., 1.]].map(|axis| self.reduce(&distance([a, b], axis)));
            if graph.nodes[a].station == graph.nodes[b].station && graph.nodes[a].station.is_some() {
                for (row, v) in rows.iter().zip([x, y]) {
                    self.goals.push((row.clone(), v * 0.65 / d, 40.));
                }
                self.walks.push(Walk { axes: rows, cap: 0.9, limit: 1.45 });
                continue;
            }
            for (row, v) in rows.iter().zip([x, y]) {
                self.goals.push((
                    row.clone(),
                    v * (1.25f64.min(d * 0.95) / d),
                    if left.extra + right.extra > 0. { 3. } else { 5. },
                ));
            }
            // Preserve about a cell of separation when the route has it.
            // This preference must yield to the length limit on a short walk.
            if d >= 1. {
                let row = self.reduce(&distance([a, b], [x / d, y / d]));
                self.bounds.push((row, f64::NEG_INFINITY, 1.02 / 0.9));
            }
            // Leave a small margin for the final scale correction. Ask
            // long walks to give back more space than short ones.
            let allowance = if relax.contains(&a) || relax.contains(&b) {
                // Accommodate the markers themselves on an unusually short link.
                (0.52 - d).max(0.) + left.extra.max(right.extra)
            } else {
                0.
            };
            self.walks.push(Walk { axes: rows, cap: (d * 0.995).min((d * 0.85).max(2.4)) + allowance, limit: d + allowance });
        }
        Some(())
    }

    // Split lower bounds from least squares. In each ADMM iteration only
    // the right hand side changes. A one-sided linear cost below 90%
    // of the preferred spacing makes very short hops more expensive,
    // without forcing the whole map to expand around one tight corner.
    fn solve(&self, initial: &[f64]) -> Option<Vec<Point>> {
        self.solve_with_limit(initial, f64::INFINITY)
    }

    fn solve_with_limit(&self, initial: &[f64], limit: f64) -> Option<Vec<Point>> {
        self.solve_with_effort(initial, limit, 1)
    }

    fn solve_with_effort(&self, initial: &[f64], limit: f64, effort: usize) -> Option<Vec<Point>> {
        const PENALTY: f64 = 8.;
        let n = initial.len();
        let mut matrix = vec![BTreeMap::<usize, f64>::new(); n];
        let mut rhs = vec![0.; n];
        // A weak anchor fixes translation and keeps disconnected lines near
        // their old positions. Eliminated variables have no other entries.
        for i in 0..n {
            matrix[i].insert(i, 0.0002);
            rhs[i] = 0.0002 * initial[i];
        }
        let rows = self
            .goals
            .iter()
            .map(|(r, t, w)| (r, *t, *w))
            .chain(self.bounds.iter().map(|(r, _, _)| (r, 0., PENALTY)))
            .chain(self.walks.iter().flat_map(|walk| walk.axes.iter().map(|r| (r, 0., PENALTY))));
        // Eliminating a busy junction early couples every branch to every
        // other branch. Process the least connected coordinates first.
        let mut degree = vec![0; n];
        for (row, _, _) in rows.clone() {
            for &(i, _) in row {
                degree[i] += row.len();
            }
        }
        let mut order: Vec<_> = (0..n).collect();
        order.sort_by_key(|&i| degree[i]);
        let mut rank = vec![0; n];
        for (k, &i) in order.iter().enumerate() {
            rank[i] = k;
        }
        for (row, t, weight) in rows {
            for (k, &(i, a)) in row.iter().enumerate() {
                rhs[i] += weight * t * a;
                for &(j, b) in &row[k..] {
                    let (u, v) = (rank[i], rank[j]);
                    *matrix[u.min(v)].entry(u.max(v)).or_default() += weight * a * b;
                }
            }
        }
        // Variables absent from every row have only a diagonal anchor.
        // They never feed a constraint. Solve them once at the end.
        let mut factor = Factor::new(matrix, &order)?;
        factor.0.retain(|&(i, _, _)| degree[i] != 0);
        let mut limits: Vec<_> = self
            .bounds
            .iter()
            .map(|(row, min, target)| {
                let pull = if *min < 0. { 2. } else { 4. } / PENALTY;
                (row, *min, 0.9 * target, pull, value(row, initial).max(*min), 0.)
            })
            .collect();
        let mut walks: Vec<_> =
            self.walks.iter().map(|walk| (walk.axes.each_ref().map(|row| value(row, initial)), [0.; 2])).collect();
        let mut x = rhs.clone();
        // Walk limits can conflict with the requested openings. Bound
        // the work on each pass and recheck the geometry after solving.
        let iterations = effort * if self.walks.is_empty() { 140 } else { 100 };
        for _ in 0..iterations {
            x.copy_from_slice(&rhs);
            for &(row, _, _, _, z, dual) in &limits {
                let t = PENALTY * (z - dual);
                for &(i, a) in row {
                    x[i] += t * a;
                }
            }
            for (walk, (pos, lag)) in self.walks.iter().zip(&walks) {
                for k in 0..2 {
                    let t = PENALTY * (pos[k] - lag[k]);
                    for &(i, a) in &walk.axes[k] {
                        x[i] += t * a;
                    }
                }
            }
            factor.solve(&mut x);
            let mut error = 0_f64;
            for (row, min, target, pull, z, dual) in &mut limits {
                let d = value(row, &x);
                let trial = 1.6 * d - 0.6 * *z + *dual;
                error = error.max((d - *z).abs());
                // The linear cost pulls toward the threshold by at most
                // its slope over the penalty.
                let desired = if *target > 0. { trial + (*target - trial).clamp(0., *pull) } else { trial };
                *z = desired.max(*min);
                *dual = trial - *z;
                error = error.max((d - *z).abs());
            }
            // Project the two components together onto the allowed disk.
            for (walk, (pos, lag)) in self.walks.iter().zip(&mut walks) {
                let d = walk.axes.each_ref().map(|row| value(row, &x));
                let trial: Point = std::array::from_fn(|k| 1.6 * d[k] - 0.6 * pos[k] + lag[k]);
                let dtrial = math::hypot(trial[0], trial[1]);
                let scale = (walk.cap / dtrial).min(1.);
                for k in 0..2 {
                    error = error.max((d[k] - pos[k]).abs());
                    pos[k] = scale * trial[k];
                    lag[k] = trial[k] - pos[k];
                    error = error.max((d[k] - pos[k]).abs());
                }
            }
            if error < 1e-7 {
                break;
            }
        }
        for (i, &n) in degree.iter().enumerate() {
            if n == 0 {
                x[i] = rhs[i] / 0.0002 - value(&[], &x);
            }
        }
        let mut scale = 1.;
        for (row, min, _) in &self.bounds {
            let d = value(row, &x);
            if *min < 0. {
                continue;
            }
            if d <= 0. || !d.is_finite() {
                return None;
            }
            scale = f64::max(scale, min / d);
        }
        scale = scale.min(limit);
        // Scaling up for a tight lower bound must not stretch a walk.
        // The motion check below rechecks all physical clearances.
        for walk in &self.walks {
            let [a, b] = walk.axes.each_ref().map(|r| value(r, &x));
            scale = scale.min(walk.limit * (1. - 1e-9) / math::hypot(a, b));
        }
        Some(self.coords.as_chunks::<2>().0.iter().map(|r| [value(&r[0], &x) * scale, value(&r[1], &x) * scale]).collect())
    }
}

// Sparse LDLᵀ. Store only the upper triangle while eliminating, then
// compact each finished column of L for repeated triangular solves.
struct Factor(Vec<(usize, f64, Row)>);

impl Factor {
    fn new(mut matrix: Vec<BTreeMap<usize, f64>>, order: &[usize]) -> Option<Self> {
        let mut columns = Vec::with_capacity(matrix.len());
        for i in 0..matrix.len() {
            let mut row = std::mem::take(&mut matrix[i]);
            let d = row.remove(&i)?;
            if !d.is_finite() || d <= 0. {
                return None;
            }
            let mut col: Row = row.into_iter().filter(|&(_, a)| a.abs() > 1e-14).map(|(j, a)| (j, a / d)).collect();
            for (k, &(j, a)) in col.iter().enumerate() {
                for &(l, b) in &col[k..] {
                    *matrix[j].entry(l).or_default() -= d * a * b;
                }
            }
            // Keep both right hand side and solution in vertex order.
            for (j, _) in &mut col {
                *j = order[*j];
            }
            columns.push((order[i], d, col));
        }
        Some(Self(columns))
    }

    fn solve(&self, x: &mut [f64]) {
        for &(i, _, ref col) in &self.0 {
            let xi = x[i];
            for &(j, a) in col {
                x[j] -= a * xi;
            }
        }
        for &(i, d, ref col) in self.0.iter().rev() {
            x[i] = x[i] / d - value(col, x);
        }
    }
}

struct Mesh {
    points: Vec<Point>,
    paths: Vec<Vec<usize>>,
}

impl Mesh {
    fn new(graph: &Graph, routed: &Routed) -> Option<Self> {
        if routed.at.len() != graph.nodes.len() || routed.paths.len() != graph.edges.len() {
            return None;
        }
        let mut points = routed.at.clone();
        let mut paths = Vec::new();
        for (edge, path) in graph.edges.iter().zip(&routed.paths) {
            let [a, b] = edge.ends;
            let [start, bends @ .., end] = path.as_slice() else { return None };
            if routed.at.get(a)? != start || routed.at.get(b)? != end {
                return None;
            }
            let mut ids = vec![a];
            ids.extend(points.len()..points.len() + bends.len());
            points.extend_from_slice(bends);
            ids.push(b);
            paths.push(ids);
        }
        points.iter().flatten().all(|v| v.is_finite()).then_some(Self { points, paths })
    }

    fn routed(&self, count: usize, points: &[Point]) -> Routed {
        let paths = self.paths.iter().map(|p| p.iter().map(|&i| points[i]).collect()).collect();
        Routed { at: points[..count].to_vec(), paths }
    }

    fn basis(&self, graph: &Graph) -> Option<Basis> {
        self.ring_basis(graph, false)
    }

    fn ring_basis(&self, graph: &Graph, slide_crossings: bool) -> Option<Basis> {
        let mut basis = Basis(vec![None; 2 * self.points.len()]);
        let mut lines = BTreeMap::<_, BTreeMap<usize, Vec<usize>>>::new();
        for (p, edge) in self.paths.iter().zip(&graph.edges) {
            for w in p.windows(2) {
                let (a, b) = (w[0], w[1]);
                let [x, y] = bearing(self.points[a], self.points[b])?;
                basis.constrain(distance([a, b], [-y, x]));
                for line in edge.lines.iter().map(Some).chain(edge.lines.is_empty().then_some(None)) {
                    let adj = lines.entry(line).or_default();
                    adj.entry(a).or_default().push(b);
                    adj.entry(b).or_default().push(a);
                }
            }
        }
        for adj in lines.into_values() {
            self.rings(adj, &mut basis, graph, slide_crossings);
        }
        Some(basis)
    }

    // At least one interchange per side on average. Keep room for
    // outside connections on sparse or elongated rings instead of
    // freezing an uneven pitch. The square root of two allows the
    // difference between a diagonal and an axial grid step.
    fn balanced_ring(&self, graph: &Graph, outline: &[usize], corners: &[usize]) -> bool {
        if corners.len() != 8 || outline.iter().filter(|&&i| graph.nodes.get(i).is_some_and(|v| v.lines.len() > 1)).count() < 8 {
            return false;
        }
        let side = |i: usize| delta(self.points[corners[i]], self.points[corners[(i + 1) % 8]]);
        let mut lo = f64::INFINITY;
        let mut hi = 0_f64;
        for i in 0..4 {
            let (a, b) = (side(i), side(i + 4));
            if (a[0] + b[0]).abs() > 1e-7 || (a[1] + b[1]).abs() > 1e-7 {
                return false;
            }
            lo = lo.min(dot(a, a));
            hi = hi.max(dot(a, a));
        }
        hi <= 2. * lo
    }

    // Peel off tails to find rings even on lines with a spur.
    // The corners always share a scale. On a busy, balanced perimeter
    // also preserve the spacing established before fitting names.
    fn rings(&self, mut adj: BTreeMap<usize, Vec<usize>>, basis: &mut Basis, graph: &Graph, slide_crossings: bool) {
        crate::skeleton::peel(&mut adj);
        while let Some((&start, _)) = adj.first_key_value() {
            let mut corners = Vec::new();
            let mut outline = Vec::new();
            let (mut last, mut v) = (start, start);
            let mut turn = 0.;
            while let Some(ns) = adj.remove(&v) {
                let &[a, b] = ns.as_slice() else { break };
                outline.push(v);
                let (prev, next) = if last == b { (b, a) } else { (a, b) };
                let [x, y] = delta(self.points[v], self.points[prev]);
                let [u, w] = delta(self.points[next], self.points[v]);
                let cross = x * w - y * u;
                if cross.abs() > 1e-9 * math::hypot(x, y) * math::hypot(u, w) {
                    if turn * cross < 0. {
                        break;
                    }
                    turn = cross;
                    corners.push(v);
                }
                (last, v) = (v, next);
                if v == start {
                    if matches!(corners.len(), 4 | 8) {
                        if !graph.local_refinements() && self.balanced_ring(graph, &outline, &corners) {
                            // A through track may slide along a side without
                            // changing either the corners or the station pitch.
                            if slide_crossings {
                                outline.retain(|&i| {
                                    corners.contains(&i) || graph.nodes.get(i).is_some_and(|node| node.station.is_some())
                                });
                            }
                            corners = outline;
                        }
                        corners.push(corners[0]);
                        let mut sides = corners.windows(2).map(|w| {
                            let [x, y] = delta(self.points[w[1]], self.points[w[0]]);
                            let d = x * x + y * y;
                            distance([w[0], w[1]], [x / d, y / d])
                        });
                        if let Some(first) = sides.next() {
                            for side in sides {
                                basis.constrain(combine([(side, 1.), (first.clone(), -1.)]));
                            }
                        }
                    }
                    break;
                }
            }
        }
    }
}

#[derive(Default, Clone)]
struct Stop {
    width: f64,
    size: f64,
    transfer: bool,
    extra: f64,
}

fn stops(network: &Network, graph: &Graph, options: &Options, crowded: &[usize]) -> Vec<Stop> {
    let mut stops: Vec<_> = graph
        .nodes
        .iter()
        .map(|node| {
            let size = options.text_size * options.label_scale();
            let width = node
                .station
                .and_then(|s| network.stations.get(s))
                .map_or(0., |s| label::text_width(label::name(s, &options.language).trim(), size));
            Stop { width, size, transfer: node.lines.len() > 1, extra: 0. }
        })
        .collect();
    for &i in graph.links.iter().flatten() {
        if let Some(stop) = stops.get_mut(i) {
            stop.transfer = true;
        }
    }
    // At a junction with seven or eight arms most sectors are only
    // 45 degrees wide. Leave room to start the name farther out.
    let mut arms = vec![0; stops.len()];
    for edge in &graph.edges {
        for &i in &edge.ends {
            arms[i] += 1;
        }
    }
    // Repeated requests refer to the same starting geometry.
    for &i in crowded {
        if let Some(stop) = stops.get_mut(i).filter(|s| s.width > 0.) {
            stop.extra += (stop.width * 0.22 + stop.size).clamp(0.52, 0.9) * if arms[i] >= 7 { 1.5 } else { 0.6 };
        }
    }
    stops
}

fn lengths(mesh: &Mesh, graph: &Graph, stops: &[Stop], size: f64, retry: bool, problem: &mut Problem) -> Option<()> {
    let mut incident = vec![Vec::<(Point, Row)>::new(); graph.nodes.len()];
    // In a compact drawing allow about two intervals across the area
    // per stop. A single straight line has no area to use as a guide.
    let span = |k: usize| {
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for p in &mesh.points {
            lo = lo.min(p[k]);
            hi = hi.max(p[k]);
        }
        hi - lo
    };
    let area = span(0) * span(1);
    let pitch = if area > 0. { 0.45 * (area / graph.nodes.len() as f64).sqrt() } else { f64::INFINITY };
    // Reserve some slack for the marker and a row tilted at 45 degrees.
    let typical = pitch.min(1.37 * (size / 0.3)).max(3.5 * size).max(0.8);
    // Parallel rows can be too close for tilted text. Reserve the full
    // horizontal pitch so adjacent names can face the same way.
    let horizontal_only =
        mesh.paths.iter().all(|p| p.windows(2).all(|w| (mesh.points[w[0]][1] - mesh.points[w[1]][1]).abs() < 1e-8));
    for (ids, edge) in mesh.paths.iter().zip(&graph.edges) {
        let [a, b] = edge.ends;
        let mut parts = Vec::new();
        let mut old = 0.;
        for w in ids.windows(2) {
            let [p, q] = [mesh.points[w[0]], mesh.points[w[1]]];
            let dir = bearing(p, q)?;
            old += dot(delta(q, p), dir);
            let part = distance([w[0], w[1]], dir);
            if ids.len() > 2 {
                // Allow the bend to slide, but never disappear or reverse.
                problem.require(&part, 0.12);
                problem.prefer(&part, dot(delta(q, p), dir), 0.012);
            }
            parts.push((part, 1.));
        }
        let hop = combine(parts);
        let dir = bearing(mesh.points[a], mesh.points[ids[1]])?;
        let [left, right] = [&stops[a], &stops[b]];
        let size = left.size.max(right.size);
        let shared = edge.lines.len().saturating_sub(1) as f64 * 0.08;
        let extra = left.extra.max(right.extra);
        let transfer = (usize::from(left.transfer) + usize::from(right.transfer)) as f64 * 0.04;
        let marked = edge.ends.map(|i| f64::from(graph.nodes[i].station.is_some()));
        // A crossing divides a hop but has no label of its own.
        let fraction = 0.35 + 0.325 * (marked[0] + marked[1]);
        let height = 1.1 * size + 0.04;
        let text = if dir[1] == 0. && ids.len() == 2 {
            // Above a horizontal line, use half of each centred name. Long
            // names can instead run at 45°, separated by a row in projection.
            let width = (left.width + right.width) * 0.5 + 0.06;
            if (horizontal_only && area > 0.) || width <= 3.5 * size || (area == 0. && width <= 4.25 * size) {
                width.max(height)
            } else {
                SQRT_2 * height
            }
        } else if dir[0] == 0. {
            height
        } else {
            SQRT_2 * height
        };
        let mut min = text.max(0.52) * fraction + shared + transfer;
        if extra > 0. && graph.links.is_empty() {
            min = min.max(old) + extra;
        }
        if retry && graph.links.is_empty() {
            // A nearby stop should not lose its name by giving up the
            // little space it has. Longer hops can still lend some room.
            min = min.max(old.min(typical * fraction));
        }
        let target = if retry && graph.links.is_empty() {
            old.max(typical * fraction)
        } else if retry {
            // Leave a little slack for neighbours displaced by the opening.
            // Larger increases tend to pull linked platforms apart.
            (1.05 * old + extra * 1.4).max(1.1 * typical * fraction)
        } else {
            typical * fraction + (shared + transfer) * 0.5
        }
        .max(min);

        let reduced = problem.reduce(&hop);
        problem.bounds.push((reduced.clone(), min, target));
        problem.goals.push((reduced, target, if extra > 0. && !graph.links.is_empty() { 2. } else { 1. }));
        if !retry && ids.len() == 2 && fraction == 1. {
            for i in edge.ends {
                for (d, other) in &incident[i] {
                    if dot(*d, dir).abs() > 0.999 {
                        problem.prefer(&combine([(hop.clone(), 1.), (other.clone(), -1.)]), 0., 2.);
                    }
                }
                incident[i].push((dir, hop.clone()));
            }
        }
    }
    Some(())
}

// Separating axes of octilinear segments, including the tangent for a
// collinear pair. Station markers are points with a clearance radius.
const DIAG: f64 = std::f64::consts::FRAC_1_SQRT_2;
const AXES: [Point; 4] = [[1., 0.], [0., 1.], [DIAG, DIAG], [DIAG, -DIAG]];

#[derive(Clone, Copy)]
struct Body {
    ends: [usize; 2],
    radius: f64,
}

impl Body {
    fn interval(self, p: &[Point], axis: Point) -> [usize; 2] {
        let [a, b] = self.ends;
        if dot(delta(p[b], p[a]), axis) >= 0. {
            [a, b]
        } else {
            [b, a]
        }
    }

    fn bounds(self, from: &[Point], to: &[Point]) -> [Point; 2] {
        let [a, b] = self.ends;
        let low = std::array::from_fn(|i| from[a][i].min(from[b][i]).min(to[a][i]).min(to[b][i]) - self.radius);
        let high = std::array::from_fn(|i| from[a][i].max(from[b][i]).max(to[a][i]).max(to[b][i]) + self.radius);
        [low, high]
    }
}

fn bodies(mesh: &Mesh, graph: &Graph, stops: &[Stop]) -> Vec<Body> {
    let mut bodies = Vec::new();
    // On a descending diagonal neither allowed text angle runs along
    // the track. Widen the gap to parallel tracks as well as the hop.
    let mut diagonal = vec![true; stops.len()];
    for path in &mesh.paths {
        for (i, j) in [(path[0], path[1]), (path[path.len() - 1], path[path.len() - 2])] {
            let [x, y] = delta(mesh.points[i], mesh.points[j]);
            diagonal[i] &= x * y > 0.;
        }
    }
    for (i, node) in graph.nodes.iter().enumerate() {
        if node.station.is_some() {
            let stop = &stops[i];
            let scale = if diagonal[i] { (stop.width * 1.25).clamp(0.38, 2.5) } else { 0.75 };
            bodies.push(Body { ends: [i, i], radius: 0.26 + stop.extra.min(0.6) * scale });
        }
    }
    for (p, edge) in mesh.paths.iter().zip(&graph.edges) {
        let radius = 0.08 * edge.lines.len().max(1) as f64 + 0.02;
        bodies.extend(p.windows(2).map(|w| Body { ends: [w[0], w[1]], radius }));
    }
    bodies
}

// Test a whole motion interval. Along each axis the two supporting
// endpoints stay the same because the segment cannot rotate. A positive
// gap at both ends of the interval is positive everywhere between them.
// For a conflict, constrain the widest separating axis of the input.
fn conflict(a: Body, b: Body, original: &[Point], from: &[Point], to: &[Point], last: bool) -> Option<Option<Row>> {
    if a.ends.iter().any(|v| b.ends.contains(v)) {
        return Some(None);
    }
    let radius = a.radius + b.radius;
    let mut best = 0.;
    let mut bound = None;
    for axis in AXES {
        let [al, ah] = a.interval(original, axis);
        let [bl, bh] = b.interval(original, axis);
        for [i, j] in [[ah, bl], [bh, al]] {
            let gap = |p: &[Point]| dot(delta(p[j], p[i]), axis);
            let old = gap(original);
            let start = radius.min(old.max(1e-8));
            let end = if last { radius } else { start };
            if gap(from) >= start - 1e-10 && gap(to) >= end - 1e-10 {
                return Some(None);
            }
            if old > best {
                best = old;
                bound = Some(([i, j], axis));
            }
        }
    }
    // A proper crossing should have been split into a shared graph node.
    bound.map(|(ends, axis)| Some(distance(ends, axis)))
}

fn check_motion(mesh: &Mesh, bodies: &[Body], points: &[Point], problem: &mut Problem) -> Option<bool> {
    let mut movement = 0_f64;
    for (&p, &q) in mesh.points.iter().zip(points) {
        if !q.iter().all(|x| x.is_finite()) {
            return None;
        }
        let [x, y] = delta(p, q);
        movement = movement.max(x.abs()).max(y.abs());
    }
    for path in &mesh.paths {
        for w in path.windows(2) {
            let dir = |p: &[Point]| bearing(p[w[0]], p[w[1]]);
            if dir(points)? != dir(&mesh.points)? {
                return None;
            }
        }
    }
    let steps = movement.ceil().clamp(1., 8.) as usize;
    let count = problem.bounds.len();
    let mut from = mesh.points.clone();
    let mut to = Vec::with_capacity(points.len());
    let mut sweep = Vec::with_capacity(bodies.len());
    let mut bounds = vec![[[0.; 2]; 2]; bodies.len()];
    let mut relative = Vec::new();
    let mut shifted = Vec::new();
    let mut pending = Vec::new();
    for step in 1..=steps {
        let t = step as f64 / steps as f64;
        to.clear();
        to.extend(mesh.points.iter().zip(points).map(|(p, q)| std::array::from_fn(|k| (1. - t) * p[k] + t * q[k])));
        for (slot, body) in bounds.iter_mut().zip(bodies) {
            *slot = body.bounds(&from, &to);
        }
        // Large translations can make every swept box overlap. Follow
        // the first vertex for the broad phase only. Subtracting the same
        // shift at the end of the step preserves all pairwise gaps.
        let shift = delta(to[0], from[0]);
        let moving = shift.iter().any(|x| x.abs() > 2.);
        let boxes = if moving {
            shifted.clear();
            shifted.extend(to.iter().map(|&p| delta(p, shift)));
            // Round the relative boxes outwards to cover subtraction
            // and radius rounding even far from the origin.
            let scale = from.iter().chain(&to).flatten().fold(1_f64, |s, x| s.max(x.abs()));
            let pad = 32. * f64::EPSILON * scale;
            relative.clear();
            relative.extend(bodies.iter().map(|body| Body { radius: body.radius + pad, ..*body }.bounds(&from, &shifted)));
            &relative
        } else {
            &bounds
        };
        let order = |u: usize, v: usize| bounds[u][0][0].total_cmp(&bounds[v][0][0]).then(u.cmp(&v));
        sweep.clear();
        sweep.extend(boxes.iter().enumerate().map(|(i, b)| (b[0][0], i)));
        sweep.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        for (i, &(_, u)) in sweep.iter().enumerate() {
            let [lo, hi] = boxes[u];
            for &(left, v) in &sweep[i + 1..] {
                if left > hi[0] {
                    break;
                }
                let [low, high] = boxes[v];
                if (low[1] > hi[1]) | (high[1] < lo[1]) {
                    continue;
                }
                // Keep the original sweep's inclusion, orientation and
                // tie order, including the choice of separating axis.
                let (u, v) = if moving && order(u, v).is_gt() { (v, u) } else { (u, v) };
                if moving
                    && (bounds[v][0][0] > bounds[u][1][0]
                        || bounds[v][0][1] > bounds[u][1][1]
                        || bounds[v][1][1] < bounds[u][0][1])
                {
                    continue;
                }
                let (a, b) = (bodies[u], bodies[v]);
                if let Some(row) = conflict(a, b, &mesh.points, &from, &to, step == steps)? {
                    pending.push((u, v, row));
                }
            }
        }
        if moving {
            pending.sort_unstable_by(|a, b| order(a.0, b.0).then_with(|| order(a.1, b.1)));
        }
        for (u, v, row) in pending.drain(..) {
            problem.require(&row, bodies[u].radius + bodies[v].radius + 0.005);
        }
        std::mem::swap(&mut from, &mut to);
    }
    Some(problem.bounds.len() == count)
}

// With a walk nearby, widening every surrounding gap by a fixed amount
// can be infeasible. Prefer wider gaps, then restore the physical radii
// for the sweep that checks the motion.
fn prefer_clearance(mesh: &Mesh, stops: &[Stop], bodies: &mut [Body], initial: &[f64], problem: &mut Problem) -> Option<()> {
    for (i, &a) in bodies.iter().enumerate().filter(|(_, body)| body.ends[0] == body.ends[1] && body.radius > 0.26) {
        for (j, &b) in bodies.iter().enumerate() {
            if i == j || (b.ends[0] == b.ends[1] && b.radius > 0.26 && j < i) {
                continue;
            }
            let mut wide = a;
            let extra = stops[a.ends[0]].extra.min(1.4);
            wide.radius += 1.25;
            let center = mesh.points[wide.ends[0]];
            let [u, v] = b.ends.map(|i| mesh.points[i]);
            if (0..2).any(|k| {
                center[k] + wide.radius + b.radius < u[k].min(v[k]) || center[k] - wide.radius - b.radius > u[k].max(v[k])
            }) {
                continue;
            }
            if let Some(row) = conflict(wide, b, &mesh.points, &mesh.points, &mesh.points, true)? {
                let old = value(&row, initial);
                let target = old + extra;
                // Double the pressure on repeatedly crowded gaps.
                for _ in 0..if extra > 0.6 { 2 } else { 1 } {
                    problem.bounds.push((problem.reduce(&row), old.min(0.35), target / 0.9));
                }
            }
        }
    }
    for b in bodies {
        if b.ends[0] == b.ends[1] {
            b.radius = 0.26;
        }
    }

    Some(())
}

pub(crate) fn adjust(
    network: &Network,
    graph: &Graph,
    routed: &Routed,
    crowded: &[usize],
    options: &Options,
    original: &Routed,
    relax: &[usize],
) -> Option<Routed> {
    let size = options.text_size;
    if !size.is_finite() || size <= 0. || graph.edges.is_empty() {
        return None;
    }
    let mesh = Mesh::new(graph, routed)?;
    let stops = stops(network, graph, options, crowded);
    let retry = !crowded.is_empty();
    if retry && !stops.iter().any(|s| s.extra > 0.) {
        return None;
    }
    let mut bodies = bodies(&mesh, graph, &stops);
    let mut problem = Problem { coords: mesh.basis(graph)?.expand(), goals: Vec::new(), bounds: Vec::new(), walks: Vec::new() };
    problem.walks(graph, original, &stops, relax)?;
    lengths(&mesh, graph, &stops, size, retry, &mut problem)?;
    register_rings(graph, &mesh, &mut problem);
    // Keep uncongested branches near their previous positions.
    if retry {
        for (i, point) in mesh.points.iter().enumerate() {
            for (k, &at) in point.iter().enumerate() {
                problem.prefer(&vec![(2 * i + k, 1.)], at, 0.005);
            }
        }
    }
    let initial: Vec<_> = mesh.points.iter().flatten().copied().collect();
    if retry && !graph.links.is_empty() {
        prefer_clearance(&mesh, &stops, &mut bodies, &initial, &mut problem)?;
    }
    solve_clear(&mesh, graph, &bodies, &initial, problem)
}

// Most pairs never approach one another. Add separation constraints
// only for pairs that would collide on the way to the proposed solution.
// A short solve around a tight walk can stop a little short of its limits,
// and then the same pairs collide on every round. Only in that case start
// again with more iterations. Scaling up the whole sheet is far worse.
fn solve_clear(mesh: &Mesh, graph: &Graph, bodies: &[Body], initial: &[f64], mut problem: Problem) -> Option<Routed> {
    let bounds = problem.bounds.len();
    for (rounds, effort) in [(8, 1), (16, 4)] {
        problem.bounds.truncate(bounds);
        if let Some(points) = separate(mesh, bodies, initial, &mut problem, rounds, effort) {
            return Some(mesh.routed(graph.nodes.len(), &points));
        }
    }
    None
}

fn separate(
    mesh: &Mesh,
    bodies: &[Body],
    initial: &[f64],
    problem: &mut Problem,
    rounds: usize,
    effort: usize,
) -> Option<Vec<Point>> {
    for _ in 0..rounds {
        let points = problem.solve_with_effort(initial, f64::INFINITY, effort)?;
        if check_motion(mesh, bodies, &points, problem)? {
            return Some(points);
        }
    }
    None
}

// Two crossing rings cannot both pin the same ports. When they enclose
// another circuit, use the free lengths left after routing to bring the
// independent perimeters together. Compare the centres of all four axial
// and diagonal projections to discourage a single clipped corner.
fn register_rings(graph: &Graph, mesh: &Mesh, problem: &mut Problem) {
    let mut rings = crate::route::circuits(graph);
    if rings.len() < 3 {
        return;
    }
    rings.sort_by_key(Vec::len);
    let mut independent = rings.clone();
    crate::route::select_perimeters(graph, &mut independent);
    if independent.len() < 2 || independent.len() == rings.len() {
        return;
    }
    let inner = &rings[0];
    if !independent.contains(inner)
        || !rings[1..].iter().all(|outer| {
            (0..2).all(|k| {
                let axis = outer.iter().map(|&v| graph.nodes[v].at[k]);
                let lo = axis.clone().fold(f64::INFINITY, f64::min);
                let hi = axis.fold(f64::NEG_INFINITY, f64::max);
                inner.iter().all(|&v| (lo..=hi).contains(&graph.nodes[v].at[k]))
            })
        })
    {
        return;
    }
    let mut centres = Vec::new();
    for ring in &rings {
        let bounds = AXES.map(|axis| {
            let projection = |v: &&usize| dot(mesh.points[**v], axis);
            let compare = |a: &&usize, b: &&usize| projection(a).total_cmp(&projection(b));
            [*ring.iter().min_by(compare).unwrap(), *ring.iter().max_by(compare).unwrap()]
        });
        let centre = [0, 1].map(|k| bounds[k].map(|v| (2 * v + k, 0.5)).to_vec());
        for (k, axis) in AXES.into_iter().enumerate().skip(2) {
            let diagonal = combine(centre.clone().into_iter().zip(axis));
            let corners = combine(bounds[k].map(|v| (vec![(2 * v, axis[0]), (2 * v + 1, axis[1])], 0.5)));
            problem.prefer(&combine([(diagonal, 1.), (corners, -1.)]), 0., 2.);
        }
        if independent.contains(ring) {
            centres.push(centre);
        }
    }
    for outer in &centres[1..] {
        for (a, b) in centres[0].iter().zip(outer) {
            problem.prefer(&combine([(a.clone(), 1.), (b.clone(), -1.)]), 0., 2.);
        }
    }
}
