//! Run with `cargo run --example read_gtfs -- <unpacked-feed> > network.json`.

use auto_metro_map_gtfs::{read, Pick};
use std::{collections::BTreeMap, env, error::Error, fs, io, path::PathBuf, process::ExitCode};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    let mut args = env::args_os().skip(1);
    let (Some(directory), None) = (args.next(), args.next()) else {
        return Err("usage: read_gtfs <unpacked-feed>".into());
    };
    let directory = PathBuf::from(directory);
    let mut files = BTreeMap::new();
    for file in ["agency.txt", "routes.txt", "trips.txt", "stops.txt", "stop_times.txt"] {
        match fs::read_to_string(directory.join(file)) {
            Ok(text) => {
                files.insert(file.to_owned(), text);
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{file}: {e}").into()),
        }
    }
    let network = read(&files, &Pick::default())?;
    serde_json::to_writer_pretty(io::stdout().lock(), &network)?;
    Ok(())
}
