//! Draws one network: `cargo run --release --example draw -- examples/tiny.json out.svg`

use auto_metro_map::{graph, lay_out, quality, svg, Network, Options};
use std::{env, error::Error, fs, time::Instant};

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = env::args().collect();
    let [_, input, output] = args.as_slice() else {
        return Err("usage: draw <network.json> <map.svg>".into());
    };
    let network: Network = serde_json::from_str(&fs::read_to_string(input)?)?;
    let start = Instant::now();
    let map = lay_out(&network, &Options::default())?;
    let took = start.elapsed();
    fs::write(output, svg::render(&map, &svg::Theme::default()))?;
    let report = quality::measure_network(&network, &graph::build(&network)?, &map);
    println!("{}", serde_json::to_string_pretty(&report)?);
    println!("laid out in {took:.1?}");
    Ok(())
}
