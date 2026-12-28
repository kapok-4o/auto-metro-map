//! The order of lines that run side by side.

use crate::{graph::Graph, route::Routed};

/// For every edge, its lines from left to right when looking from `ends[0]` to `ends[1]`.
///
/// For now this is the order in which the lines are listed.
pub fn bundle(graph: &Graph, _routed: &Routed) -> Vec<Vec<usize>> {
    graph.edges.iter().map(|e| e.lines.clone()).collect()
}
