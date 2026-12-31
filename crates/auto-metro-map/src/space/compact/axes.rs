//! Finish the registration after setting type. Two independent straight
//! runs can slide apart while the intervening lines make room for names.
//! Tie their normals, never their longitudinal station coordinates.
use super::*;

struct Run {
    anchor: usize,
    low: f64,
    high: f64,
    hub: bool,
}

#[derive(Clone, Copy)]
struct Tie {
    nodes: [usize; 2],
    axis: usize,
    gap: f64,
}

fn ties(mesh: &Mesh, graph: &Graph, minimum: f64) -> Vec<Tie> {
    let mut rows = BTreeMap::new();
    let pts = &mesh.points;
    let hub = |i: usize| graph.nodes.get(i).is_some_and(|n| n.lines.len() > 1);
    for (edge, path) in graph.edges.iter().zip(&mesh.paths) {
        for &[a, b] in path.array_windows() {
            let [p, q] = [pts[a], pts[b]];
            let Some(k) = (0..2).find(|&k| (p[k] - q[k]).abs() < EPS) else { continue };
            let (lo, hi) = (p[1 - k].min(q[1 - k]), p[1 - k].max(q[1 - k]));
            for &line in &edge.lines {
                rows.entry((k, (p[k] * 1e6).round() as i64, line)).or_insert_with(Vec::new).push(Run {
                    anchor: a,
                    low: lo,
                    high: hi,
                    hub: hub(a) || hub(b),
                });
            }
        }
    }
    let mut runs = Vec::new();
    for ((axis, _, line), mut pieces) in rows {
        pieces.sort_by(|a, b| b.low.total_cmp(&a.low));
        while let Some(mut span) = pieces.pop() {
            while let Some(t) = pieces.pop_if(|t| t.low <= span.high + EPS) {
                span.high = span.high.max(t.high);
                span.hub |= t.hub;
            }
            if span.high - span.low >= minimum {
                runs.push((axis, line, span));
            }
        }
    }
    let mut pairs = Vec::new();
    for (i, (axis, line, a)) in runs.iter().enumerate() {
        for (k, l, b) in &runs[i + 1..] {
            let gap = (pts[a.anchor][*axis] - pts[b.anchor][*axis]).abs();
            if k != axis || gap > 1. {
                break;
            }
            if line != l && (a.hub || b.hub) && (a.high + EPS < b.low || b.high + EPS < a.low) {
                pairs.push(Tie { nodes: [a.anchor, b.anchor], axis: *axis, gap });
            }
        }
    }
    pairs.sort_by(|a, b| a.gap.total_cmp(&b.gap));
    pairs
}

fn project(mesh: &Mesh, graph: &Graph, ties: &[Tie], distributed: bool) -> Option<Vec<Point>> {
    let mut basis = mesh.basis(graph)?;
    for tie in ties {
        basis.constrain(distance(tie.nodes, AXES[tie.axis]));
    }
    let mut problem = Problem { coords: basis.expand(), goals: vec![], bounds: vec![], walks: vec![] };
    let initial: Vec<_> = mesh.points.iter().flatten().copied().collect();
    for (i, &v) in initial.iter().enumerate() {
        problem.prefer(&vec![(i, 1.)], v, 1.);
    }
    if distributed {
        // Prefer spreading a shift along a corridor to spending its whole
        // clearance on one short interval. Walk endpoints move as a pair.
        for path in &mesh.paths {
            for &ends in path.array_windows() {
                let [a, b] = ends.map(|v| mesh.points[v]);
                let axis = bearing(a, b)?;
                problem.prefer(&distance(ends, axis), dot(delta(b, a), axis), 2.);
            }
        }
        for &ends in &graph.links {
            let [a, b] = ends.map(|v| mesh.points[v]);
            for &axis in &AXES[..2] {
                problem.prefer(&distance(ends, axis), dot(delta(b, a), axis), 20.);
            }
        }
    }
    let points = problem.solve(&initial)?;
    if points.iter().zip(&mesh.points).any(|(&p, &q)| crate::shape::distance(p, q) > 0.65) {
        return None;
    }
    // Parallel is not enough: a very short approach must not reverse.
    for path in &mesh.paths {
        for &[a, b] in path.array_windows() {
            let d = delta(mesh.points[a], mesh.points[b]);
            if dot(d, delta(points[a], points[b])) < 0.8 * dot(d, d) {
                return None;
            }
        }
    }
    Some(points)
}

pub(crate) fn register(net: &Network, graph: &Graph, opts: &Options, best: &mut Candidate) {
    let old = &best.report;
    if old.stations != old.labelled || old.stations <= 80 {
        return;
    }
    let Some(route) = route::from_map(graph, &best.map) else { return };
    let Some(mut mesh) = Mesh::new(graph, &route) else { return };
    let extent = |k: usize| {
        let (lo, hi) =
            mesh.points.iter().map(|p| p[k]).fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)));
        hi - lo
    };
    let pairs = ties(&mesh, graph, 0.04 * extent(0).min(extent(1)));
    let held = pairs.partition_point(|t| t.gap < EPS);
    let mut accepted = pairs[..held].to_vec();
    let ids = label_stops(&best.map);
    let orig = mesh.points.clone();
    let before = route::short_crossing_folds(graph, &best.map);
    let mut winner = None;
    for &pair in pairs[held..].iter().take(6) {
        accepted.push(pair);
        // With little space around a walk, try a local translation
        // before giving up on this row.
        let trial = [true, false].into_iter().find_map(|distributed| {
            mesh.points.clone_from(&orig);
            mesh.points = project(&mesh, graph, &accepted, distributed)?;
            let map = shifted_map(&best.map, &route, &mesh, &ids);
            let longer = map.links.iter().any(|&[a, b]| {
                let length = |m: &Map| crate::shape::distance(m.stations[a].at, m.stations[b].at);
                length(&map) > length(&best.map).max(2.) + 0.01
            });
            if longer
                || !walks_fit(&best.map, &map)
                || route::short_crossing_folds(graph, &map).iter().any(|fold| !before.contains(fold))
            {
                return None;
            }
            let mut r = quality::measure_geometry(net, graph, &map, opts.text_size);
            if r.hard_violations != 0
                || r.labelled != old.labelled
                || r.bends != old.bends
                || r.short_bends > old.short_bends
                || r.score + 0.1 < old.score
            {
                return None;
            }
            let page = svg::compact_page_details(&map, opts.text_size, None)?;
            r.label_fill = page.label_fill(None);
            (r.label_fill >= old.label_fill * 0.99 && map.protected_walks.iter().all(|w| page.walks.contains(w)))
                .then_some((map, r))
        });
        if trial.is_some() {
            winner = trial;
        } else {
            accepted.pop();
        }
    }
    if let Some((map, r)) = winner {
        best.map = map;
        best.report = r;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::{Edge, Node};

    #[test]
    fn separated_services_can_share_a_row_without_rotating_the_feeder() {
        let mut g = Graph { nodes: vec![Node::default(); 6], ..Graph::default() };
        g.nodes[0].lines = vec![0, 2];
        let mut m = Mesh { points: vec![[0., 4.], [2., 4.], [5., 4.], [9., 4.25], [14., 4.25], [-1., 3.]], paths: vec![] };
        for (ends, line) in [([0, 1], 0), ([1, 2], 0), ([3, 4], 1), ([5, 0], 2)] {
            g.edges.push(Edge { ends, lines: vec![line] });
            m.paths.push(ends.to_vec());
        }
        let pairs = ties(&m, &g, 4.);
        assert_eq!(pairs.len(), 1);
        let new = project(&m, &g, &pairs, true).unwrap();
        for i in 1..5 {
            assert!((new[i][1] - new[0][1]).abs() < EPS);
        }
        let [dx, dy] = delta(new[0], new[5]);
        assert!((dx - dy).abs() < EPS && dx > 0.);
        g.edges[2].lines = vec![0];
        assert!(ties(&m, &g, 4.).is_empty());
        g.edges[2].lines = vec![1];
        m.points[3][0] = 3.;
        assert!(ties(&m, &g, 4.).is_empty());
    }
}
