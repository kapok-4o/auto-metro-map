use super::Mesh;
use crate::{graph::Graph, math, shape};

// The correction budget belongs to a stop interval. A stationless
// crossing, a bend, or an express train's intermediate platform
// must not earn an extra allowance.
pub(super) fn budgets(mesh: &Mesh, graph: &Graph, lines: usize) -> Vec<f64> {
    let lengths: Vec<_> = mesh
        .paths
        .iter()
        .map(|path| path.array_windows().map(|&[a, b]| shape::distance(mesh.points[a], mesh.points[b])).sum::<f64>())
        .collect();
    let mut budget = vec![f64::INFINITY; lengths.len()];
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
                        intervals.push((path, length));
                        break;
                    }
                    let [x, y] = super::super::delta(graph.nodes[next].at, graph.nodes[prev].at);
                    let turn = |v: usize| {
                        let [dx, dy] = super::super::delta(graph.nodes[v].at, graph.nodes[next].at);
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
        intervals.sort_by(|a, b| a.1.total_cmp(&b.1));
        let [lo, hi] =
            [intervals.len().saturating_sub(1) / 2, intervals.len() / 2].map(|i| intervals.get(i).map_or(0., |(_, d)| *d));
        let limit = 1.5 * (lo + hi) / 2.;
        let mut served = vec![false; lengths.len()];
        for (edges, distance) in intervals {
            let spare = (limit / distance - 1.).max(0.);
            for edge in edges {
                served[edge] = true;
                budget[edge] = budget[edge].min(spare * lengths[edge]);
            }
        }
        for edge in edges {
            if !served[edge] {
                budget[edge] = 0.;
            }
        }
    }
    budget.into_iter().map(|b| if b.is_finite() { b } else { 0. }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::{Edge, Node};

    #[test]
    fn a_crossing_shares_the_stop_interval_budget() {
        let at = [0., 1., 1.5, 2., 4.].map(|x| [x, 0.]);
        let graph = Graph {
            nodes: at
                .iter()
                .enumerate()
                .map(|(i, &at)| Node { at, station: (i != 2).then_some(i), lines: if i != 2 { vec![0] } else { vec![] } })
                .collect(),
            edges: (0..4).map(|i| Edge { ends: [i, i + 1], lines: vec![0] }).collect(),
            ..Graph::default()
        };
        let mesh = Mesh { points: at.to_vec(), paths: (0..4).map(|i| vec![i, i + 1]).collect() };
        assert_eq!(budgets(&mesh, &graph, 1), [0.5, 0.25, 0.25, 0.]);
    }
}
