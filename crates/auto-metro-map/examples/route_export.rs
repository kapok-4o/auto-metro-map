//! Export the routed geometry for editing and later loading.
//! cargo run --release --example route_export -- examples/vienna.json tmp/vienna.route.json

use auto_metro_map::{export_route, Network, Options};
use std::{env, error::Error, fs, io::BufWriter};

fn main() -> Result<(), Box<dyn Error>> {
    let [input, output] =
        env::args().skip(1).collect::<Vec<_>>().try_into().map_err(|_| "usage: route_export network.json route.json")?;
    let network: Network = serde_json::from_slice(&fs::read(input)?)?;
    let route = export_route(&network, &Options::default())?;
    let file = fs::File::create(output)?;
    serde_json::to_writer_pretty(BufWriter::new(file), &route)?;
    println!("exported {} nodes and {} edges", route.nodes.len(), route.edges.len());
    Ok(())
}
