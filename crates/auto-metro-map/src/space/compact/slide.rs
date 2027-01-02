//! Move a straight run perpendicular to itself. At an elbow, slide its
//! end along the adjoining arm. At a junction all transverse arms must
//! agree on the same displacement or this run is pinned.
use super::*;

fn shifted(mesh: &Mesh, incident: &[Vec<usize>], fixed: &[bool], edge: [usize; 2], offset: f64) -> Option<Vec<Point>> {
    let [a, b] = edge;
    let [x, y] = bearing(mesh.points[a], mesh.points[b])?;
    let normal = [-y, x];
    let mut points = mesh.points.clone();
    let mut stack = vec![a, b];
    while let Some(i) = stack.pop() {
        if fixed[i] {
            return None;
        }
        let p = mesh.points[i];
        if points[i] != p {
            continue;
        }
        let mut motion = None;
        for &j in &incident[i] {
            let d = bearing(p, mesh.points[j])?;
            let across = dot(d, normal);
            if across.abs() < EPS {
                stack.push(j);
                continue;
            }
            let v = d.map(|u| u * offset / across);
            if motion.is_some_and(|old| crate::shape::distance(old, v) > EPS) {
                return None;
            }
            motion = Some(v);
        }
        let v = motion.unwrap_or_else(|| normal.map(|u| u * offset));
        points[i] = [p[0] + v[0], p[1] + v[1]];
    }
    for p in &mesh.paths {
        for &[i, j] in p.array_windows() {
            let original = delta(mesh.points[j], mesh.points[i]);
            let now = delta(points[j], points[i]);
            if dot(original, now) < 0.32 * dot(original, original) {
                return None;
            }
        }
    }
    Some(points)
}

pub(crate) struct Runs {
    mesh: Mesh,
    route: Routed,
    fixed: Vec<bool>,
    incident: Vec<Vec<usize>>,
}

impl Runs {
    pub(crate) fn new(net: &Network, graph: &Graph, map: &Map) -> Option<Self> {
        let route = route::from_map(graph, map)?;
        let mesh = Mesh::new(graph, &route)?;
        let mut fixed = vec![false; mesh.points.len()];
        walking::pin_cycles(net, graph, &mut fixed);
        for (path, ring) in mesh.paths.iter().zip(paper::ring_edges(graph, map.lines.len())) {
            if ring {
                for &i in path {
                    fixed[i] = true;
                }
            }
        }
        for &i in graph.links.iter().flatten() {
            fixed[i] = true;
        }
        let mut incident = vec![Vec::new(); mesh.points.len()];
        for p in &mesh.paths {
            for &[i, j] in p.array_windows() {
                incident[i].push(j);
                incident[j].push(i);
            }
        }
        Some(Self { mesh, route, fixed, incident })
    }

    // Keep the nearest stretch of each supporting line. Two sides of
    // the same straight station interval produce identical translations.
    pub(crate) fn nearby(&self, i: usize, reach: f64) -> Vec<[usize; 2]> {
        let p = self.mesh.points[i];
        let mut candidates = Vec::new();
        for path in &self.mesh.paths {
            for &[a, b] in path.array_windows() {
                if self.fixed[a] || self.fixed[b] {
                    continue;
                }
                let [u, v] = [a, b].map(|j| self.mesh.points[j]);
                if (0..2).any(|k| u[k].min(v[k]) > p[k] + reach || u[k].max(v[k]) < p[k] - reach) {
                    continue;
                }
                let Some(dir) = bearing(u, v) else { continue };
                let gap = delta(p, u);
                let along = dot(gap, dir);
                let perp = dot(gap, [-dir[1], dir[0]]);
                let beyond = (-along).max(along - dot(delta(v, u), dir)).max(0.);
                let dist = math::hypot(perp, beyond);
                if dist <= reach {
                    candidates.push((dist, [a, b]));
                }
            }
        }
        candidates.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut edges = Vec::<[usize; 2]>::new();
        for (_, edge) in candidates {
            if edges.iter().any(|e| {
                e.iter().any(|j| edge.contains(j)) && {
                    let axis = |[a, b]: [usize; 2]| bearing(self.mesh.points[a], self.mesh.points[b]).unwrap();
                    dot(axis(*e), axis(edge)).abs() > 1. - EPS
                }
            }) {
                continue;
            }
            edges.push(edge);
        }
        edges
    }

    pub(crate) fn moved(&mut self, map: &Map, edge: [usize; 2], offset: f64) -> Option<Map> {
        let points = shifted(&self.mesh, &self.incident, &self.fixed, edge, offset)?;
        Some(self.apply(map, points))
    }

    // An interval can also be opened longitudinally. Only stations on
    // straight track move. Distribute the shift until the next bend,
    // branch or protected station, with no change in the overall span.
    pub(crate) fn widen(&mut self, map: &Map, i: usize, width: f64) -> Option<Map> {
        let mut points = self.mesh.points.clone();
        let adj = &self.incident;
        let x = |j: usize| points[j][0];
        let spare = |len: f64| (len * 0.36).min((len - 0.50).max(0.));
        let mut sides = [Vec::new(), Vec::new()];
        let mut space = [0.; 2];
        for (side, sign) in [-1., 1.].into_iter().enumerate() {
            let mut at = i;
            while let Some(&j) =
                adj[at].iter().find(|&&j| (points[j][1] - points[i][1]).abs() < EPS && (x(j) - x(at)) * sign > EPS)
            {
                let length = (x(j) - x(at)).abs();
                if at != i {
                    space[side] += spare(length);
                }
                sides[side].push(j);
                if self.fixed[j] || adj[j].len() != 2 || j >= map.stations.len() || sides[side].len() >= 5 {
                    break;
                }
                at = j;
            }
            if sides[side].is_empty() {
                return None;
            }
        }
        let gap = x(sides[1][0]) - x(sides[0][0]);
        let pen = map.pen_scale();
        let mut shift = [0.; 2];
        if adj[i].len() > 2 {
            // A transverse arm prevents centring a name across the stop.
            // Reserve its entire width on one side instead.
            let (k, need) = (0..2)
                .filter_map(|k| {
                    let need = (width + 0.29 * pen - (x(sides[k][0]) - x(i)).abs()).max(0.16);
                    (need <= space[k]).then_some((k, need))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))?;
            shift[k] = need;
        } else {
            let need = (width + 0.18 * pen - gap).max(0.2);
            if need > space[0] + space[1] {
                return None;
            }
            shift[0] = (0.5 * need).min(space[0]).max(need - space[1]);
            shift[1] = need - shift[0];
        }
        for (side, dx) in [-shift[0], shift[1]].into_iter().enumerate() {
            let mut remaining = dx.abs();
            for &[a, b] in sides[side].array_windows() {
                let len = (points[a][0] - points[b][0]).abs();
                points[a][0] += remaining.copysign(dx);
                remaining = (remaining - spare(len)).max(0.);
            }
        }
        Some(self.apply(map, points))
    }

    // An oblique neighbour can be the closest marker to the outer
    // word. Move the marker along its own through track, taking space
    // from the longer side. Keep junctions and elbows in place.
    pub(crate) fn clearance(&mut self, map: &Map, i: usize) -> Vec<Map> {
        let mut choices = Vec::new();
        let pts = &self.mesh.points;
        for &j in &self.incident[i] {
            if self.fixed[j] || j >= map.stations.len() {
                continue;
            }
            let &[a, b] = self.incident[j].as_slice() else {
                continue;
            };
            let k = if a == i { b } else { a };
            let along = bearing(pts[i], pts[j]);
            if along != bearing(pts[j], pts[k]) {
                continue;
            }
            let Some(axis) = along else {
                continue;
            };
            let len = dot(delta(pts[k], pts[j]), axis);
            let spare = (len * 0.43).min(len - 0.5).min(0.95);
            if spare < 0.15 {
                continue;
            }
            let mut points = pts.clone();
            for (p, u) in points[j].iter_mut().zip(axis) {
                *p += spare * u;
            }
            choices.push(points);
        }
        choices.into_iter().map(|points| self.apply(map, points)).collect()
    }

    fn apply(&mut self, map: &Map, mut points: Vec<Point>) -> Map {
        std::mem::swap(&mut self.mesh.points, &mut points);
        let ids: Vec<_> = (0..map.stations.len()).collect();
        let trial = shifted_map(map, &self.route, &self.mesh, &ids);
        self.mesh.points = points;
        trial
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn slide_run_including_station_while_preserving_the_two_turns() {
        let mesh =
            Mesh { points: vec![[0., 0.], [1., 1.], [2., 1.], [4., 1.], [5., 0.]], paths: vec![vec![0, 1, 2], vec![2, 3, 4]] };
        let adj = [vec![1], vec![0, 2], vec![1, 3], vec![2, 4], vec![3]];
        let p = shifted(&mesh, &adj, &[false; 5], [1, 2], 0.5).expect("run can move");
        assert_eq!(p, [[0., 0.], [1.5, 1.5], [2., 1.5], [3.5, 1.5], [5., 0.]]);
        assert!(shifted(&mesh, &adj, &[false, false, true, false, false], [1, 2], 0.5).is_none());
        assert!(shifted(&mesh, &adj, &[false; 5], [1, 2], 1.).is_none());
    }
}
