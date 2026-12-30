use auto_metro_map::Network;
use auto_metro_map_gtfs::{read, read_with, Error, ImportOptions, Pick};
use std::collections::BTreeMap;

type Files = BTreeMap<String, String>;

fn feed(interleaved: bool) -> Files {
    let calls =
        if interleaved { "main,A,1\nbranch,A,1\nmain,B,2\nbranch,C,2" } else { "main,A,1\nmain,B,2\nbranch,A,1\nbranch,C,2" };
    BTreeMap::from([
        ("routes.txt".into(), "route_id,route_type\nM,1\nB,3".into()),
        ("trips.txt".into(), "route_id,trip_id\nM,main\nM,branch\nB,bus".into()),
        ("stops.txt".into(), "stop_id,stop_name,stop_lat,stop_lon\nA,One,0,0\nB,Two,0,1\nC,Three,0,2".into()),
        ("stop_times.txt".into(), format!("trip_id,stop_id,stop_sequence\n{calls}")),
    ])
}

fn weighted(files: &Files) -> Result<Network, Error> {
    read_with(files, &Pick::default(), &ImportOptions { frequencies: true })
}

fn frequencies(files: &mut Files, rows: &str) {
    files.insert("frequencies.txt".into(), format!("trip_id,start_time,end_time,headway_secs\n{rows}"));
}

#[test]
fn half_open_periods_replace_the_template_in_both_stop_orders() {
    for interleaved in [false, true] {
        let mut files = feed(interleaved);
        // Ten departures before midnight and nine after. One scheduled
        // branch trip is exactly 5% until the tenth late departure runs.
        for (end, expected) in [("24:08:01", 2), ("24:09:01", 1)] {
            frequencies(&mut files, &format!("main,24:00:00,{end},60\nmain,23:50:00,24:00:00,60"));
            let network = weighted(&files).unwrap();
            assert_eq!(network.lines[0].paths.len(), expected, "{interleaved} {end}");
            assert_eq!(network.lines[0].paths[0], ["A", "B"]);
            assert_eq!(network.stations.len(), expected + 1);
        }
    }
}

#[test]
fn opposite_directions_count_together_before_filtering() {
    let mut files = feed(true);
    files.get_mut("trips.txt").unwrap().push_str("\nM,back\nM,single");
    files.get_mut("stop_times.txt").unwrap().push_str("\nback,C,1\nback,A,2\nsingle,A,1");
    // A scheduled trip and a short period in the other direction contribute
    // one branch departure each. Neither the bus nor the single stop counts.
    for (end, expected) in [("24:08:00", 2), ("24:09:00", 1)] {
        frequencies(
            &mut files,
            &format!(
                "main,23:30:00,{end},60\nback,23:30:00,23:30:01,300\n\
                 bus,23:30:00,24:00:00,1\nsingle,23:30:00,24:00:00,1"
            ),
        );
        assert_eq!(weighted(&files).unwrap().lines[0].paths.len(), expected);
    }
}

#[test]
fn large_weights_rank_paths_without_expanding_departures() {
    let mut files = feed(false);
    // Two periods for the last trip sum to u32::MAX departures. The route
    // total exceeds that, and both paths still have a share above 5%.
    frequencies(&mut files, "branch,00:00:00,24:00:00,1\nmain,00:00:00,1193046:28:15,2\nbranch,24:00:00,1193046:28:15,1");
    assert_eq!(weighted(&files).unwrap().lines[0].paths, [["A", "C"], ["A", "B"]]);
}

#[test]
fn default_import_ignores_even_invalid_frequencies_and_missing_file_is_optional() {
    let mut files = feed(false);
    let pick = Pick::default();
    let original = serde_json::to_vec(&read(&files, &pick).unwrap()).unwrap();
    assert_eq!(serde_json::to_vec(&weighted(&files).unwrap()).unwrap(), original);
    frequencies(&mut files, "unknown,broken,row,0");
    assert_eq!(serde_json::to_vec(&read(&files, &pick).unwrap()).unwrap(), original);
    assert_eq!(serde_json::to_vec(&read_with(&files, &pick, &ImportOptions::default()).unwrap()).unwrap(), original);
}

#[test]
fn bad_frequencies_identify_the_offending_record() {
    let mut files = feed(false);
    for (row, detail) in [
        ("main,9:00:00,10:00:00,0", "headway_secs"),
        ("main,9:00:00,10:00:00,-1", "headway_secs"),
        ("main,9:00:00,10:00:00,18446744073709551616", "headway_secs"),
        ("main,8:59:59,10:00:00,60", "overlap"),
        ("main,7:30:00,08:00:01,60", "overlap"),
        ("main,8:00:00,09:00:00,60", "overlap"),
        ("main,9:00:00,08:00:00,60", "end_time"),
        ("main,9:00:00,09:00:00,60", "end_time"),
        ("main,9:60:00,10:00:00,60", "start_time"),
        ("main,9:00:00,10:00:60,60", "end_time"),
        ("main,9:00:00,1193046:28:16,60", "end_time"),
        ("main,9:00:00,1193047:00:00,60", "end_time"),
        ("main,9:00:00,18446744073709551615:00:00,60", "end_time"),
        ("missing,9:00:00,10:00:00,60", "unknown trip_id"),
    ] {
        frequencies(&mut files, &format!("main,08:00:00,09:00:00,60\r\n\r\n{row}"));
        let err = weighted(&files).unwrap_err();
        assert_eq!((err.file, err.line), ("frequencies.txt", 4), "{err}");
        assert!(err.message.contains(detail), "{err}");
    }
}
