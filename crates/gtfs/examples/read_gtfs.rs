//! Run with `cargo run --example read_gtfs -- <unpacked-feed> > network.json`.
//! Repeat `--mode` to replace the default modes (metro, tram and monorail)
//! and `--agency` to select operators by agency_id. Both filters apply.
//! Pass `--date YYYYMMDD` to keep only trips running on a GTFS service day.
//! Pass `--frequencies` to count departures from frequencies.txt when available.
//! Pass `--passenger-only` to skip stops where neither boarding nor alighting is allowed.
//! Pass `--keep-branches` to include rare paths that serve additional hops.
//! Pass `--translations` to import station names from translations.txt when available.
//! Pass `--transfers` to import two-way walking links from transfers.txt when available.
//! For example, `read_gtfs --mode rail --mode metro --agency A <unpacked-feed>`.

use auto_metro_map_gtfs::{read_with, Mode, Pick, ReadOptions};
use std::{collections::BTreeMap, env, error::Error, ffi::OsString, fs, io, path::PathBuf, process::ExitCode};

const USAGE: &str = "usage: read_gtfs [--mode <metro|tram|monorail|rail>]... [--agency <agency_id>]... \
                     [--date YYYYMMDD] [--frequencies] [--passenger-only] [--keep-branches] \
                     [--translations] [--transfers] <unpacked-feed>";

fn main() -> ExitCode {
    match run(env::args_os().skip(1), fs::read_to_string, io::stdout().lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn parse_args(mut args: impl Iterator<Item = OsString>) -> Result<(PathBuf, Pick, ReadOptions), &'static str> {
    let mut directory = None;
    let mut pick = Pick::default();
    let mut options = ReadOptions::default();
    while let Some(arg) = args.next() {
        let mut value =
            || args.next().and_then(|v| v.into_string().ok()).filter(|v| !v.is_empty() && !v.starts_with('-')).ok_or(USAGE);
        match arg.to_str() {
            Some("--mode") => pick.modes.push(match value()?.as_str() {
                "metro" => Mode::Metro,
                "tram" => Mode::Tram,
                "monorail" => Mode::Monorail,
                "rail" => Mode::Rail,
                _ => return Err(USAGE),
            }),
            Some("--agency") => pick.agencies.push(value()?),
            Some("--date") if options.date.is_none() => options.date = Some(value()?.parse().map_err(|_| USAGE)?),
            Some("--frequencies") => options.frequencies = true,
            Some("--passenger-only") => options.passenger_only = true,
            Some("--keep-branches") => options.keep_branches = true,
            Some("--translations") => options.translations = true,
            Some("--transfers") => options.transfers = true,
            _ if directory.is_none() && !arg.as_encoded_bytes().starts_with(b"-") => directory = Some(PathBuf::from(arg)),
            _ => return Err(USAGE),
        }
    }
    Ok((directory.ok_or(USAGE)?, pick, options))
}

fn run(
    args: impl Iterator<Item = OsString>,
    read_file: impl Fn(PathBuf) -> io::Result<String>,
    output: impl io::Write,
) -> Result<(), Box<dyn Error>> {
    let (directory, pick, options) = parse_args(args)?;
    let mut files = BTreeMap::new();
    let tables = ["agency.txt", "routes.txt", "trips.txt", "stops.txt", "stop_times.txt"];
    let optional = [
        options.date.map(|_| "calendar.txt"),
        options.date.map(|_| "calendar_dates.txt"),
        options.frequencies.then_some("frequencies.txt"),
        options.translations.then_some("translations.txt"),
        options.transfers.then_some("transfers.txt"),
    ];
    for file in tables.into_iter().chain(optional.into_iter().flatten()) {
        match read_file(directory.join(file)) {
            Ok(text) => {
                files.insert(file.to_owned(), text);
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{file}: {e}").into()),
        }
    }
    let network = read_with(&files, &pick, &options)?;
    serde_json::to_writer_pretty(output, &network)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use auto_metro_map::Network;
    use auto_metro_map_gtfs::read;

    fn feed() -> BTreeMap<String, String> {
        [
            ("agency.txt", "agency_id,agency_name\nA,Alpha\nB,Beta\nC,Gamma"),
            ("routes.txt", "route_id,route_type,agency_id\nM,1,A\nR,2,A\nS,12,B\nX,2,C\nT,0,C"),
            ("stops.txt", "stop_id,stop_name,stop_lat,stop_lon\n1,First,0,0\n2,Last,0,1"),
            ("trips.txt", "route_id,trip_id\nM,m\nR,r\nS,s\nX,x\nT,t"),
            (
                "stop_times.txt",
                "trip_id,stop_id,stop_sequence\n\
                 m,1,0\nm,2,1\nr,1,0\nr,2,1\ns,1,0\ns,2,1\nx,1,0\nx,2,1\nt,1,0\nt,2,1",
            ),
        ]
        .into_iter()
        .map(|(name, text)| (name.into(), text.into()))
        .collect()
    }

    fn export(args: &[&str]) -> Vec<u8> {
        let files = feed();
        let read_file = |path: PathBuf| Ok(files[path.strip_prefix("feed").unwrap().to_str().unwrap()].clone());
        let mut output = Vec::new();
        run(args.iter().map(OsString::from), read_file, &mut output).unwrap();
        output
    }

    fn check_selection(args: &[&str], expected: &[(&str, Mode)], attribution: &str) {
        let network: Network = serde_json::from_slice(&export(args)).unwrap();
        let lines: Vec<_> = network.lines.iter().map(|line| (line.id.as_str(), line.mode)).collect();
        assert_eq!(lines, expected, "{args:?}");
        assert_eq!(network.attribution, attribution, "{args:?}");
    }

    #[test]
    fn directory_alone_preserves_default_json_bytes() {
        let default = read(&feed(), &Pick::default()).unwrap();
        assert_eq!(export(&["feed"]), serde_json::to_vec_pretty(&default).unwrap());
    }

    #[test]
    fn passenger_only_flag_skips_pass_through_stops() {
        let mut files = feed();
        files.get_mut("stops.txt").unwrap().push_str("\n3,Middle,0,0.5");
        files.insert(
            "stop_times.txt".into(),
            "trip_id,stop_id,stop_sequence,pickup_type,drop_off_type\nm,1,0,0,1\nm,3,1,1,1\nm,2,2,1,0".into(),
        );
        let read_file = |path: PathBuf| Ok(files[path.file_name().unwrap().to_str().unwrap()].clone());
        let mut output = Vec::new();
        run(["--passenger-only", "feed"].into_iter().map(OsString::from), read_file, &mut output).unwrap();
        let network: Network = serde_json::from_slice(&output).unwrap();
        assert_eq!(network.lines[0].paths, [["1", "2"]]);
    }

    #[test]
    fn date_selects_weekday_or_weekend_lines() {
        let mut files = feed();
        files.insert("trips.txt".into(), "route_id,trip_id,service_id\nM,m,weekday\nS,s,weekend".into());
        files.insert("stop_times.txt".into(), "trip_id,stop_id,stop_sequence\nm,1,0\nm,2,1\ns,1,0\ns,2,1".into());
        files.insert(
            "calendar.txt".into(),
            "service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date\n\
             weekday,1,1,1,1,1,0,0,20240201,20240331\nweekend,0,0,0,0,0,1,1,20240201,20240331"
                .into(),
        );
        files
            .insert("calendar_dates.txt".into(), "service_id,date,exception_type\nweekday,20240301,2\nweekend,20240301,1".into());
        for (date, line) in [("20240229", "M"), ("20240301", "S"), ("20240302", "S")] {
            let read_file = |path: PathBuf| {
                files.get(path.file_name().unwrap().to_str().unwrap()).cloned().ok_or(io::ErrorKind::NotFound.into())
            };
            let mut output = Vec::new();
            run(["--date", date, "feed"].into_iter().map(OsString::from), read_file, &mut output).unwrap();
            let network: Network = serde_json::from_slice(&output).unwrap();
            assert_eq!(network.lines.len(), 1);
            assert_eq!(network.lines[0].id, line);
        }
    }

    #[test]
    fn transfers_flag_exports_a_single_walk_for_both_directions() {
        let mut files = feed();
        files.insert("transfers.txt".into(), "from_stop_id,to_stop_id,transfer_type\n2,1,1\n1,2,0".into());
        let read_file = |path: PathBuf| Ok(files[path.file_name().unwrap().to_str().unwrap()].clone());
        let mut output = Vec::new();
        let args = ["--transfers", "feed"].into_iter().map(OsString::from);
        run(args, read_file, &mut output).unwrap();
        let network: Network = serde_json::from_slice(&output).unwrap();
        assert_eq!(network.links, [["1", "2"]]);
    }

    #[test]
    fn translations_flag_exports_station_names() {
        let mut files = feed();
        files.insert(
            "translations.txt".into(),
            "table_name,field_name,language,translation,record_id,field_value\n\
             stops,stop_name,ja,始発,1,\nstops,stop_name,ar,النهاية,,Last"
                .into(),
        );
        let read_file = |path: PathBuf| Ok(files[path.file_name().unwrap().to_str().unwrap()].clone());
        let mut output = Vec::new();
        let args = ["--translations", "feed"].into_iter().map(OsString::from);
        run(args, read_file, &mut output).unwrap();
        let network: Network = serde_json::from_slice(&output).unwrap();
        assert_eq!(network.stations[0].names["ja"], "始発");
        assert_eq!(network.stations[1].names["ar"], "النهاية");
    }

    #[test]
    fn frequencies_flag_discounts_a_rare_branch_unless_requested() {
        let mut files = feed();
        files.get_mut("stops.txt").unwrap().push_str("\n3,Branch,0,2");
        files.get_mut("trips.txt").unwrap().push_str("\nM,branch");
        files.get_mut("stop_times.txt").unwrap().push_str("\nbranch,1,0\nbranch,3,1");
        files.insert("frequencies.txt".into(), "trip_id,start_time,end_time,headway_secs\nm,08:00:00,09:00:00,180".into());
        let read_file = |path: PathBuf| Ok(files[path.file_name().unwrap().to_str().unwrap()].clone());
        let mut output = Vec::new();
        let args = ["--agency", "A", "--frequencies", "feed"].into_iter().map(OsString::from);
        run(args, read_file, &mut output).unwrap();
        let network: Network = serde_json::from_slice(&output).unwrap();
        assert_eq!(network.lines[0].paths, [["1", "2"]]);

        let mut output = Vec::new();
        let args = ["--agency", "A", "--frequencies", "--keep-branches", "feed"].into_iter().map(OsString::from);
        run(args, read_file, &mut output).unwrap();
        let network: Network = serde_json::from_slice(&output).unwrap();
        assert_eq!(network.lines[0].paths, [["1", "2"], ["1", "3"]]);
    }

    #[test]
    fn modes_and_agencies_intersect_and_credit_only_retained_operators() {
        check_selection(&["feed", "--mode", "rail"], &[("R", Mode::Rail), ("X", Mode::Rail)], "Alpha, Gamma");
        check_selection(&["--mode", "monorail", "feed"], &[("S", Mode::Monorail)], "Beta");
        check_selection(&["feed", "--agency", "A"], &[("M", Mode::Metro)], "Alpha");
        check_selection(&["--mode", "tram", "feed", "--mode", "metro"], &[("M", Mode::Metro), ("T", Mode::Tram)], "Alpha, Gamma");
        check_selection(
            &["--agency", "A", "--mode", "rail", "feed", "--agency", "B", "--mode", "monorail"],
            &[("R", Mode::Rail), ("S", Mode::Monorail)],
            "Alpha, Beta",
        );
        check_selection(&["feed", "--mode", "rail", "--agency", "B"], &[], "");
    }

    #[test]
    fn rail_replaces_the_default_modes() {
        let mut output = Vec::new();
        let args = ["--mode", "rail", "tests/feed"].into_iter().map(OsString::from);
        run(args, fs::read_to_string, &mut output).unwrap();
        let network: Network = serde_json::from_slice(&output).unwrap();
        assert!(network.lines.is_empty());
        assert!(network.stations.is_empty());
        assert!(network.attribution.is_empty());
    }

    #[test]
    fn invalid_arguments_write_nothing() {
        for args in [
            &[][..],
            &["--mode", "rail"],
            &["feed", "feed"],
            &["feed", "--mode", "bus"],
            &["feed", "--mode"],
            &["feed", "--agency"],
            &["feed", "--agency", ""],
            &["feed", "--agency", "--mode"],
            &["feed", "--date"],
            &["feed", "--date", "20230229"],
            &["feed", "--date", "2024-02-29"],
            &["feed", "--date", "20240229", "--date", "20240301"],
            &["feed", "--unknown"],
            &["-x", "feed"],
        ] {
            let mut output = Vec::new();
            let result = run(args.iter().map(OsString::from), |_| panic!("unexpected file read for {args:?}"), &mut output);
            assert!(result.is_err(), "{args:?}");
            assert!(output.is_empty(), "{args:?}");
        }
    }
}
