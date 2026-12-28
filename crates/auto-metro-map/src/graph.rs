//! Lines become a graph: nodes are stations and crossings, edges are track.

use crate::model::{Error, Network};
use std::collections::HashMap;

#[derive(Clone, Debug, Default)]
pub struct Graph {
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
}

#[derive(Clone, Debug, Default)]
pub struct Node {
    /// Index into [`Network::stations`]. `None` where lines cross without a station.
    pub station: Option<usize>,
    /// True position in metres, x to the east and y to the south.
    pub at: [f64; 2],
    /// Lines that stop here, as indices into [`Network::lines`].
    pub lines: Vec<usize>,
}

#[derive(Clone, Debug, Default)]
pub struct Edge {
    pub ends: [usize; 2],
    /// Lines that run here, as indices into [`Network::lines`].
    pub lines: Vec<usize>,
}

pub fn build(network: &Network) -> Result<Graph, Error> {
    let mut index = HashMap::new();
    for (i, s) in network.stations.iter().enumerate() {
        if index.insert(s.id.as_str(), i).is_some() {
            return Err(Error::DuplicateId(s.id.clone()));
        }
    }
    let lat = network.stations.iter().map(|s| s.lat).sum::<f64>() / network.stations.len().max(1) as f64;
    let (kx, ky) = (111_320.0 * lat.to_radians().cos(), 110_574.0);
    let mut node_of = HashMap::new();
    let mut edge_of = HashMap::new();
    let mut graph = Graph::default();
    for (l, line) in network.lines.iter().enumerate() {
        for path in &line.paths {
            let mut previous = None;
            for id in path {
                let s = *index
                    .get(id.as_str())
                    .ok_or_else(|| Error::UnknownStation { line: line.id.clone(), station: id.clone() })?;
                let n = *node_of.entry(s).or_insert_with(|| {
                    let station = &network.stations[s];
                    graph.nodes.push(Node { station: Some(s), at: [station.lon * kx, -station.lat * ky], lines: Vec::new() });
                    graph.nodes.len() - 1
                });
                if !graph.nodes[n].lines.contains(&l) {
                    graph.nodes[n].lines.push(l);
                }
                if let Some(p) = previous.filter(|p| *p != n) {
                    let key = if p < n { [p, n] } else { [n, p] };
                    let e = *edge_of.entry(key).or_insert_with(|| {
                        graph.edges.push(Edge { ends: key, lines: Vec::new() });
                        graph.edges.len() - 1
                    });
                    if !graph.edges[e].lines.contains(&l) {
                        graph.edges[e].lines.push(l);
                    }
                }
                previous = Some(n);
            }
        }
    }
    if graph.edges.is_empty() {
        return Err(Error::Empty);
    }
    Ok(graph)
}
