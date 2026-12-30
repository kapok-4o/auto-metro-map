use super::Mesh;
use crate::{graph::Graph, space::intervals::each_line};

// The correction budget belongs to a stop interval. A stationless
// crossing, a bend, or an express train's intermediate platform
// must not earn an extra allowance.
pub(super) fn budgets(mesh: &Mesh, graph: &Graph, lines: usize) -> Vec<f64> {
    let mut budget = vec![f64::INFINITY; mesh.paths.len()];
    each_line(mesh, graph, lines, |edges, lengths, mut intervals| {
        intervals.sort_by(|a, b| a.length.total_cmp(&b.length));
        let [lo, hi] =
            [intervals.len().saturating_sub(1) / 2, intervals.len() / 2].map(|i| intervals.get(i).map_or(0., |hop| hop.length));
        let limit = 1.5 * (lo + hi) / 2.;
        let mut served = vec![false; lengths.len()];
        for hop in intervals {
            let spare = (limit / hop.length - 1.).max(0.);
            for edge in hop.edges {
                served[edge] = true;
                budget[edge] = budget[edge].min(spare * lengths[edge]);
            }
        }
        for &edge in edges {
            if !served[edge] {
                budget[edge] = 0.;
            }
        }
    });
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
