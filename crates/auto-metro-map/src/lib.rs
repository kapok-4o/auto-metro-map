//! Lays out a transit network as a schematic metro map.
//!
//! Every stage is a plain function, so a caller can stop early or replace one:
//!
//! 1. [`graph::build`] turns lines into a graph of stations, crossings and shared track.
//! 2. [`shape::plan`] decides the overall shape: rings, trunk lines, a wider centre.
//! 3. [`route::lay_out`] puts every node on the grid and bends lines by 45 degrees only.
//! 4. [`space::fit`] adjusts track lengths to make room for names.
//! 5. [`order::bundle`] orders the lines that run side by side.
//! 6. [`label::place`] finds room for the station names.
//! 7. [`svg::render`] draws the result.

pub mod graph;
pub mod grow;
pub mod label;
pub mod model;
pub mod order;
pub mod quality;
pub mod route;
pub mod shape;
pub mod space;
pub mod svg;

pub use model::{Error, Map, Network, Options};

/// Runs all stages up to the finished map.
pub fn lay_out(network: &Network, options: &Options) -> Result<Map, Error> {
    let graph = graph::build(network)?;
    let targets = shape::plan(&graph, options);
    let routed = route::lay_out(&graph, &targets, options)?;
    Ok(finish(network, &graph, &routed, options))
}

fn finish(network: &Network, graph: &graph::Graph, routed: &route::Routed, options: &Options) -> Map {
    let fitted = space::fit(network, graph, routed, options);
    let order = order::bundle(graph, &fitted);
    let (labels, mut missing) = label::place_with_missing(network, graph, &fitted, &order, options);
    let mut best = Map::assemble(network, graph, &fitted, &order, labels);
    let mut requests = missing.clone();
    // Keep each request active on the same base drawing. A candidate
    // that trades one name for another can inform the next attempt but
    // must never displace the best map.
    const RETRIES: usize = 4;
    for pass in 0..=RETRIES {
        if missing.is_empty() {
            break;
        }
        // As a last resort give only walks incident on still unlabelled
        // stations room to grow. Discard the change unless more names fit.
        let mut relax: &[usize] = &[];
        if pass == RETRIES {
            if !graph.links.iter().flatten().any(|n| missing.binary_search(n).is_ok()) {
                break;
            }
            relax = &missing;
        }
        let Some(spaced) = space::adjust(network, graph, &fitted, &requests, options, routed, relax) else {
            // No new label set is available. Keep asking for room at
            // the omitted stops instead of repeating the same solve.
            requests.extend(&missing);
            continue;
        };
        let order = order::bundle(graph, &spaced);
        let (labels, crowded) = label::place_with_missing(network, graph, &spaced, &order, options);
        if crowded.len() < missing.len() && crowded.iter().all(|i| missing.binary_search(i).is_ok()) {
            best = Map::assemble(network, graph, &spaced, &order, labels);
            missing.clone_from(&crowded);
        }
        requests.extend(crowded);
    }
    best
}

#[cfg(test)]
mod space_tests;
