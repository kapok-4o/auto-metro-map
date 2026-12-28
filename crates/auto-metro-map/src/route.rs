//! Everything moves onto the grid.

use crate::{
    graph::Graph,
    model::{Error, Options, Point},
};

#[derive(Clone, Debug, Default)]
pub struct Routed {
    /// Position of every node, in grid cells.
    pub at: Vec<Point>,
    /// Course of every edge, from `ends[0]` to `ends[1]`.
    pub paths: Vec<Vec<Point>>,
}

/// For now every node stays at its target and every edge is a straight line.
pub fn lay_out(graph: &Graph, targets: &[Point], _options: &Options) -> Result<Routed, Error> {
    let paths = graph.edges.iter().map(|e| vec![targets[e.ends[0]], targets[e.ends[1]]]).collect();
    Ok(Routed { at: targets.to_vec(), paths })
}
