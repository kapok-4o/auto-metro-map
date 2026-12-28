//! The overall shape, before anything snaps to the grid.

use crate::{
    graph::Graph,
    model::{Options, Point},
};

/// Returns a target position in grid cells for every node.
///
/// For now the map keeps its true shape and is only scaled so that a typical
/// hop is one cell long.
pub fn plan(graph: &Graph, _options: &Options) -> Vec<Point> {
    let mut hops: Vec<f64> = graph.edges.iter().map(|e| distance(graph.nodes[e.ends[0]].at, graph.nodes[e.ends[1]].at)).collect();
    hops.sort_by(f64::total_cmp);
    let cell = hops.get(hops.len() / 2).copied().unwrap_or(1.0).max(1.0);
    let left = graph.nodes.iter().map(|n| n.at[0]).fold(f64::INFINITY, f64::min);
    let top = graph.nodes.iter().map(|n| n.at[1]).fold(f64::INFINITY, f64::min);
    graph.nodes.iter().map(|n| [(n.at[0] - left) / cell, (n.at[1] - top) / cell]).collect()
}

pub(crate) fn distance(a: Point, b: Point) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}
