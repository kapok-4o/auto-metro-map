use super::{delta, Mesh};
use crate::{graph::Graph, math, shape};

pub(super) struct Interval {
    pub ends: [usize; 2],
    pub edges: Vec<usize>,
    pub length: f64,
}

// Follow a service through crossings and platforms it passes without
// stopping. Both shortening and stretching use the same interval boundaries.
pub(super) fn each_line(mesh: &Mesh, graph: &Graph, lines: usize, mut visit: impl FnMut(&[usize], &[f64], Vec<Interval>)) {
    let lengths: Vec<_> = mesh
        .paths
        .iter()
        .map(|path| path.array_windows().map(|&[a, b]| shape::distance(mesh.points[a], mesh.points[b])).sum::<f64>())
        .collect();
    let mut by_line = vec![Vec::new(); lines];
    for (i, e) in graph.edges.iter().enumerate() {
        for &line in &e.lines {
            by_line[line].push(i);
        }
    }
    for (line, edges) in by_line.into_iter().enumerate() {
        let mut adj = vec![Vec::new(); graph.nodes.len()];
        for &edge in &edges {
            let [a, b] = graph.edges[edge].ends;
            adj[a].push((b, edge));
            adj[b].push((a, edge));
        }
        let calls = |v: usize| graph.nodes[v].station.is_some() && graph.nodes[v].lines.contains(&line);
        let mut walked = vec![false; graph.edges.len()];
        let mut intervals = Vec::new();
        for (start, row) in adj.iter().enumerate().filter(|(i, _)| calls(*i)) {
            for &(mut next, mut edge) in row {
                let mut prev = start;
                let mut path = Vec::new();
                let mut length = 0.;
                while !walked[edge] {
                    walked[edge] = true;
                    path.push(edge);
                    length += lengths[edge];
                    if calls(next) {
                        intervals.push(Interval { ends: [start, next], edges: path, length });
                        break;
                    }
                    let [x, y] = delta(graph.nodes[next].at, graph.nodes[prev].at);
                    let turn = |v: usize| {
                        let [dx, dy] = delta(graph.nodes[v].at, graph.nodes[next].at);
                        (x * dx + y * dy) / math::hypot(dx, dy).max(1e-8)
                    };
                    let Some(&(v, e)) =
                        adj[next].iter().filter(|&&(v, _)| v != prev).max_by(|a, b| turn(a.0).total_cmp(&turn(b.0)))
                    else {
                        break;
                    };
                    (prev, next, edge) = (next, v, e);
                }
            }
        }
        visit(&edges, &lengths, intervals);
    }
}
