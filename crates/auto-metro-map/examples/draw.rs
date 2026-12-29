//! Draws one network: `cargo run --release --example draw -- examples/tiny.json out.svg`

use auto_metro_map::{lay_out_detailed, svg, Network, Options, Style};
use std::{env, error::Error, fs, time::Instant};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = env::args().skip(1);
    let usage = "usage: draw <network.json> <map.svg> [--aspect <width/height>] [--style transit|classic] [--dark] [--bilingual]";
    let input = args.next().ok_or(usage)?;
    let output = args.next().ok_or(usage)?;
    let mut options = Options::default();
    let mut theme = svg::Theme::light();
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--style" => {
                options.style = match args.next().as_deref() {
                    Some("transit") => Style::Transit,
                    Some("classic") => Style::Classic,
                    _ => return Err(usage.into()),
                }
            }
            "--aspect" => options.target_aspect_ratio = Some(args.next().ok_or(usage)?.parse()?),
            "--bilingual" => options.bilingual = true,
            "--dark" => theme = svg::Theme::dark(),
            _ => return Err(usage.into()),
        }
    }
    let network: Network = serde_json::from_str(&fs::read_to_string(input)?)?;
    let start = Instant::now();
    let layout = lay_out_detailed(&network, &options)?;
    let took = start.elapsed();
    fs::write(output, svg::render(&layout.map, &theme))?;
    println!("{}", serde_json::to_string_pretty(&layout.report)?);
    eprintln!("laid out in {took:.1?}");
    Ok(())
}
