// Keep this example outside the workspace crates so it can use the current layout unchanged.
use auto_metro_map::{graph, lay_out, quality, Network, Options};
use std::{env, error::Error, fs, io};

fn main() -> Result<(), Box<dyn Error>> {
    for path in env::args_os().skip(1) {
        let network: Network = serde_json::from_slice(&fs::read(path)?)?;
        let mut options = Options::default();
        // Match the web worker when the default spacing has no solution.
        let map = lay_out(&network, &options).or_else(|err| {
            if err != auto_metro_map::Error::NoLayout {
                return Err(err);
            }
            options.spread = 0.5;
            lay_out(&network, &options)
        })?;
        let report = quality::measure_network(&network, &graph::build(&network)?, &map);
        serde_json::to_writer(io::stdout().lock(), &map)?;
        println!();
        eprintln!("{}", serde_json::to_string(&report)?);
    }
    Ok(())
}
