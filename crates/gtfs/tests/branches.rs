use auto_metro_map::Network;
use auto_metro_map_gtfs::{read, read_with, Pick, ReadOptions};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

fn feed(paths: &[impl AsRef<str>]) -> BTreeMap<String, String> {
    let mut trips = String::from("route_id,trip_id,service_id\n");
    let mut times = String::from("trip_id,stop_id,stop_sequence\n");
    let mut stations = BTreeSet::new();
    for (trip, path) in paths.iter().enumerate() {
        writeln!(trips, "M,{trip},daily").unwrap();
        for (seq, id) in path.as_ref().split_whitespace().enumerate() {
            stations.insert(id);
            writeln!(times, "{trip},{id},{seq}").unwrap();
        }
    }
    let mut stops = String::from("stop_id,stop_name,stop_lat,stop_lon\n");
    for id in stations {
        writeln!(stops, "{id},{id},0,0").unwrap();
    }
    BTreeMap::from([
        ("routes.txt".into(), "route_id,route_type\nM,1".into()),
        ("stops.txt".into(), stops),
        ("trips.txt".into(), trips),
        ("stop_times.txt".into(), times),
    ])
}

fn paths(network: &Network) -> Vec<String> {
    network.lines[0].paths.iter().map(|p| p.join(" ")).collect()
}

#[test]
fn rare_branches_outnumber_mask_bits_without_repeating_short_turns_or_loops() {
    let branches: Vec<_> = (0..40).map(|i| format!("A B T{i:02}")).collect();
    let mut trips = vec!["A B C"; 100];
    trips.extend(["A B"; 20]); // A second frequent pattern exercises the minimum cover search.
    trips.extend(branches.iter().map(String::as_str));
    trips.extend(["T39 B A", "B A", "C B", "B T39", "B X Y B", "X Y B X", "Y X B Y", "Y B"]);
    let files = feed(&trips);
    let pick = Pick::default();
    let default = read(&files, &pick).unwrap();
    assert_eq!(default.lines[0].paths, [["A", "B", "C"]]);
    let trunk = read(&feed(&["A B C"]), &pick).unwrap();
    assert_eq!(serde_json::to_vec(&default).unwrap(), serde_json::to_vec(&trunk).unwrap());

    let options = ReadOptions { keep_branches: true, ..ReadOptions::default() };
    let network = read_with(&files, &pick, &options).unwrap();
    assert_eq!(network.stations.len(), branches.len() + 5); // A, B, C, X, Y and each terminus.
    let mut expected = vec!["A B C", "B X Y B", "A B T39"];
    expected.extend(branches[..39].iter().map(String::as_str));
    assert_eq!(paths(&network), expected);
    let again = read_with(&files, &pick, &options).unwrap();
    assert_eq!(serde_json::to_vec(&network).unwrap(), serde_json::to_vec(&again).unwrap());
}

#[test]
fn all_rare_patterns_keep_the_original_representative_first() {
    let mut branches: Vec<_> = (0..33).map(|i| format!("A T{i:02}")).collect();
    let files = feed(&branches);
    let pick = Pick::default();
    assert_eq!(paths(&read(&files, &pick).unwrap()), ["A T32"]);

    let options = ReadOptions { keep_branches: true, ..ReadOptions::default() };
    branches.rotate_right(1);
    assert_eq!(paths(&read_with(&files, &pick, &options).unwrap()), branches);
}

#[test]
fn active_departures_rank_branches_after_the_original_ring() {
    let mut files = feed(&["A B C", "C D A", "C E", "B G H", "A C", "A D", "B G"]);
    files.get_mut("trips.txt").unwrap().push_str("M,extra,holiday\n");
    files.get_mut("stop_times.txt").unwrap().push_str("extra,C,0\nextra,H,1\n");
    files.insert("calendar_dates.txt".into(), "service_id,date,exception_type\ndaily,20240229,1".into());
    files.insert(
        "frequencies.txt".into(),
        "trip_id,start_time,end_time,headway_secs\n\
         0,08:00:00,09:00:00,60\n1,08:00:00,09:00:00,60\n2,08:00:00,09:00:00,1200"
            .into(),
    );
    let options = ReadOptions { frequencies: true, date: Some("20240229".parse().unwrap()), ..ReadOptions::default() };
    let pick = Pick::default();
    assert_eq!(paths(&read_with(&files, &pick, &options).unwrap()), ["A B C D A"]);

    // C E runs more often than B G H. A C adds a hop between existing stops.
    let options = ReadOptions { keep_branches: true, ..options };
    let network = read_with(&files, &pick, &options).unwrap();
    assert_eq!(paths(&network), ["A B C D A", "C E", "B G H", "A C"]);
}
