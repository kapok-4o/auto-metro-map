use auto_metro_map::Network;
use auto_metro_map_gtfs::{read, read_with, Error, Pick, ReadOptions, ServiceDate};
use std::collections::BTreeMap;

type Files = BTreeMap<String, String>;

const WEEK: &str = "service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date";
const EXCEPTIONS: &str = "service_id,date,exception_type";

fn feed() -> Files {
    BTreeMap::from([
        ("routes.txt".into(), "route_id,route_type\nM,1\nS,1".into()),
        ("trips.txt".into(), "route_id,trip_id,service_id\nM,main,regular\nS,extra,special".into()),
        ("stops.txt".into(), "stop_id,stop_name,stop_lat,stop_lon\nA,One,0,0\nB,Two,0,1\nC,Three,0,2".into()),
        ("stop_times.txt".into(), "trip_id,stop_id,stop_sequence\nmain,A,1\nmain,B,2\nextra,A,1\nextra,C,2".into()),
        (
            "calendar.txt".into(),
            format!("{WEEK}\nregular,0,0,0,1,0,0,1,20240229,20240303\nspecial,0,0,0,0,0,1,0,20240229,20240303"),
        ),
    ])
}

fn on(files: &Files, date: &str) -> Result<Network, Error> {
    read_with(files, &Pick::default(), &ReadOptions { date: Some(date.parse().unwrap()), ..ReadOptions::default() })
}

fn lines(files: &Files, date: &str) -> Vec<String> {
    on(files, date).unwrap().lines.into_iter().map(|line| line.id).collect()
}

#[test]
fn weekdays_and_inclusive_bounds_span_leap_day() {
    let files = feed();
    assert!(lines(&files, "20240222").is_empty()); // Previous Thursday
    assert_eq!(lines(&files, "20240229"), ["M"]);
    assert!(lines(&files, "20240301").is_empty());
    assert_eq!(lines(&files, "20240302"), ["S"]);
    assert_eq!(lines(&files, "20240303"), ["M"]);
    assert!(lines(&files, "20240310").is_empty()); // Following Sunday
}

#[test]
fn a_single_day_can_run_on_a_century_leap_day() {
    let mut files = feed();
    files.insert("calendar.txt".into(), format!("{WEEK}\nregular,0,1,0,0,0,0,0,20000229,20000229"));
    assert_eq!(lines(&files, "20000229"), ["M"]); // Tuesday
}

#[test]
fn exceptions_override_weekdays_and_can_supply_the_entire_schedule() {
    let mut files = feed();
    files.insert(
        "calendar_dates.txt".into(),
        format!("{EXCEPTIONS}\nregular,20240229,2\nspecial,20240229,1\nregular,20240303,2\nregular,20240304,1"),
    );
    assert_eq!(lines(&files, "20240229"), ["S"]);
    assert_eq!(lines(&files, "20240302"), ["S"]);
    let closed = on(&files, "20240303").unwrap();
    assert!(closed.lines.is_empty() && closed.stations.is_empty());
    assert_eq!(lines(&files, "20240304"), ["M"]);

    files.remove("calendar.txt");
    assert_eq!(lines(&files, "20240229"), ["S"]);
    assert!(lines(&files, "20240302").is_empty());
    assert_eq!(lines(&files, "20240304"), ["M"]);
}

#[test]
fn conflicting_exceptions_report_both_physical_lines() {
    for (first, second) in [(1, 2), (2, 1)] {
        let mut files = feed();
        files.insert(
            "calendar_dates.txt".into(),
            format!("{EXCEPTIONS}\r\nregular,20240229,{first}\r\n\r\nregular,20240301,2\r\nregular,20240229,{second}"),
        );
        let err = on(&files, "20240229").unwrap_err();
        assert_eq!((err.file, err.line), ("calendar_dates.txt", 5));
        assert!(err.message.contains("conflict") && err.message.contains("line 2"), "{err}");
    }
}

#[test]
fn date_filter_precedes_frequency_weights_and_the_branch_cutoff_in_both_orders() {
    let mut files = feed();
    files.insert("trips.txt".into(), "route_id,trip_id,service_id\nM,main,regular\nM,extra,special\nM,branch,regular".into());
    let options = ReadOptions { date: Some("20240229".parse().unwrap()), frequencies: true, ..ReadOptions::default() };
    for (end, paths) in [("24:19:00", 2), ("24:20:00", 1)] {
        // Only the regular main departures count alongside the one branch trip.
        // At 1/20 the branch survives, at 1/21 it drops out.
        files.insert(
            "frequencies.txt".into(),
            format!(
                "trip_id,start_time,end_time,headway_secs\nmain,24:00:00,{end},60\nextra,00:00:00,24:00:00,1\nextra,broken,row,0"
            ),
        );
        let mut outputs = Vec::new();
        for calls in [
            "main,A,1\nmain,B,2\nextra,A,1\nextra,B,2\nbranch,A,1\nbranch,C,2",
            "main,A,1\nextra,A,1\nbranch,A,1\nmain,B,2\nbranch,C,2\nextra,B,2",
        ] {
            files.insert("stop_times.txt".into(), format!("trip_id,stop_id,stop_sequence\n{calls}"));
            let network = read_with(&files, &Pick::default(), &options).unwrap();
            assert_eq!(network.lines[0].paths.len(), paths);
            assert_eq!(network.lines[0].paths[0], ["A", "B"]);
            outputs.push(serde_json::to_vec(&network).unwrap());
        }
        assert_eq!(outputs[0], outputs[1]);
    }
}

#[test]
fn no_date_ignores_calendar_files_and_service_ids() {
    let mut files = feed();
    let pick = Pick::default();
    let original = serde_json::to_vec(&read(&files, &pick).unwrap()).unwrap();
    files.insert("trips.txt".into(), "route_id,trip_id\nM,main\nS,extra".into());
    files.insert("calendar.txt".into(), "broken".into());
    files.insert("calendar_dates.txt".into(), "broken".into());
    assert_eq!(serde_json::to_vec(&read(&files, &pick).unwrap()).unwrap(), original);
    assert_eq!(serde_json::to_vec(&read_with(&files, &pick, &ReadOptions::default()).unwrap()).unwrap(), original);
}

#[test]
fn dates_require_eight_digits_and_a_real_gregorian_day() {
    for date in [
        "",
        "2024029",
        "202402290",
        "2024-02-29",
        "2024x229",
        "00000101",
        "19000229",
        "20230229",
        "20240431",
        "20240001",
        "20241301",
        "20240100",
    ] {
        assert!(date.parse::<ServiceDate>().is_err(), "{date}");
    }
    assert!("20000229".parse::<ServiceDate>().is_ok());
}

#[test]
fn missing_inputs_and_bad_values_identify_the_record() {
    for (file, text, line, field) in [
        ("trips.txt", "route_id,trip_id\nM,main".into(), 1, "service_id"),
        ("trips.txt", "route_id,trip_id,service_id\nM,main,".into(), 2, "service_id"),
        ("calendar.txt", format!("{WEEK}\nregular,1,1,1,1,1,1,1,20230229,20240303"), 2, "start_date"),
        ("calendar.txt", format!("{WEEK}\nregular,1,1,1,1,1,1,1,20240303,20240229"), 2, "end_date"),
        ("calendar.txt", format!("{WEEK}\nregular,1,1,1,2,1,1,1,20240229,20240303"), 2, "thursday"),
        ("calendar_dates.txt", format!("{EXCEPTIONS}\nregular,20240230,1"), 2, "date"),
        ("calendar_dates.txt", format!("{EXCEPTIONS}\nregular,20240229,3"), 2, "exception_type"),
    ] {
        let mut files = feed();
        files.insert(file.into(), text);
        let err = on(&files, "20240229").unwrap_err();
        assert_eq!((err.file, err.line), (file, line), "{err}");
        assert!(err.message.contains(field), "{err}");
    }
    let mut files = feed();
    files.remove("calendar.txt");
    let err = on(&files, "20240229").unwrap_err();
    assert_eq!((err.file, err.line), ("calendar.txt", 1));
}
