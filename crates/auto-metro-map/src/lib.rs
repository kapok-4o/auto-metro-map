//! Lays out a transit network as a schematic metro map.
//!
//! Every stage is a plain function, so a caller can stop early or replace one:
//!
//! 1. [`graph::build`] turns lines into a graph of stations, crossings and shared track.
//! 2. [`shape::plan`] decides the overall shape: rings, trunk lines, a wider centre.
//! 3. [`route::lay_out`] puts every node on the grid and bends lines by 45 degrees only.
//! 4. [`order::bundle`] orders the lines that run side by side.
//! 5. [`label::place`] finds room for the station names.
//! 6. [`svg::render`] draws the result.

pub mod graph;
pub mod label;
pub mod model;
pub mod order;
pub mod quality;
pub mod route;
pub mod shape;
pub mod svg;

pub use model::{Error, Map, Network, Options};

/// Runs all stages up to the finished map.
pub fn lay_out(network: &Network, options: &Options) -> Result<Map, Error> {
    let graph = graph::build(network)?;
    let targets = shape::plan(&graph, options);
    let routed = route::lay_out(&graph, &targets, options)?;
    let order = order::bundle(&graph, &routed);
    let labels = label::place(network, &graph, &routed, &order, options);
    Ok(Map::assemble(network, &graph, &routed, &order, labels))
}
