//! Draws one network: `cargo run --release --example draw -- examples/tiny.json out.svg`

use auto_metro_map::{lay_out_detailed, svg, Network, Options};
use std::{env, error::Error, fs, time::Instant};

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = env::args().collect();
    let (input, output, target_aspect_ratio) = match args.as_slice() {
        [_, input, output] => (input, output, None),
        [_, input, output, flag, ratio] if flag == "--aspect" => (input, output, Some(ratio.parse()?)),
        _ => return Err("usage: draw <network.json> <map.svg> [--aspect <width/height>]".into()),
    };
    let network: Network = serde_json::from_str(&fs::read_to_string(input)?)?;
    let start = Instant::now();
    let layout = lay_out_detailed(&network, &Options { target_aspect_ratio, ..Options::default() })?;
    let took = start.elapsed();
    fs::write(output, svg::render(&layout.map, &svg::Theme::default()))?;
    println!("{}", serde_json::to_string_pretty(&layout.report)?);
    eprintln!("laid out in {took:.1?}");
    Ok(())
}
