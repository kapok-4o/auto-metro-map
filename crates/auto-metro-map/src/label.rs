//! Room for the station names.

use crate::{
    graph::Graph,
    model::{Anchor, Label, Network, Options, Station},
    route::Routed,
};

/// For now every name goes to the right of its station.
pub fn place(network: &Network, graph: &Graph, routed: &Routed, _order: &[Vec<usize>], options: &Options) -> Vec<Label> {
    let labels = graph.nodes.iter().zip(&routed.at).filter_map(|(node, at)| {
        let station = &network.stations[node.station?];
        Some(Label {
            station: station.id.clone(),
            text: vec![name(station, &options.language).to_owned()],
            at: [at[0] + options.text_size, at[1] + options.text_size * 0.35],
            angle: 0.0,
            anchor: Anchor::Start,
        })
    });
    labels.collect()
}

pub(crate) fn name<'a>(station: &'a Station, language: &str) -> &'a str {
    station.names.get(language).map_or(&station.name, String::as_str)
}
