use auto_metro_map::Network;
use auto_metro_map_gtfs::{read, Pick};
use std::collections::BTreeMap;
use std::fmt::Write;

// Each row describes a route and a list of trips. Repeating a trip changes
// the ordering of equally long paths without changing the line it serves.
fn network(rows: &[(&str, &[&str])]) -> Network {
    let mut files = BTreeMap::new();
    files.insert("agency.txt".into(), "agency_id,agency_name\na,North Rail\nb,City Rail".into());
    files.insert(
        "stops.txt".into(),
        "stop_id,stop_name,stop_lon,stop_lat\nA,Park,1,1\nB,Square,1,2\nC,Hill,1,3\nD,Lake,1,4".into(),
    );
    let mut routes = String::from("route_id,agency_id,route_type,route_color,route_short_name,route_long_name\n");
    let mut trips = String::from("route_id,trip_id\n");
    let mut times = String::from("trip_id,stop_id,stop_sequence\n");
    for (row, paths) in rows {
        writeln!(routes, "{row}").unwrap();
        let id = row.split(',').next().unwrap();
        for (i, path) in paths.iter().enumerate() {
            writeln!(trips, "{id},{id}-{i}").unwrap();
            for (j, stop) in path.chars().enumerate() {
                writeln!(times, "{id}-{i},{stop},{j}").unwrap();
            }
        }
    }
    files.insert("routes.txt".into(), routes);
    files.insert("trips.txt".into(), trips);
    files.insert("stop_times.txt".into(), times);
    read(&files, &Pick::default()).unwrap()
}

#[test]
fn merge_all_directions_even_if_paths_rank_differently() {
    let net = network(&[
        ("out,a,1,19AB77,Jade-S,Jade Line - Southbound", &["ABC", "ABC", "ABD"]),
        ("back,a,401,19ab77,Jade-N,Jade Line - Northbound", &["DBA", "CBA", "DBA"]),
        ("extra,a,1,#19ab77,Jade-W,Jade Line - Westbound", &["ABC", "ABD"]),
    ]);
    assert_eq!(net.lines.len(), 1);
    let line = &net.lines[0];
    assert_eq!(line.id, "out");
    assert_eq!(line.short, "Jade");
    assert_eq!(line.name, "Jade Line");
    assert_eq!(line.paths, [["A", "B", "C"], ["A", "B", "D"]]);
    assert_eq!(net.stations.len(), 4);
}

#[test]
fn compare_whole_paths_and_respect_agency_mode_and_color() {
    let net = network(&[
        ("one,a,1,112233,Q-N,Park to Hill", &["ABC"]),
        ("two,a,1,112233,Q-S,Hill to Park", &["CBA"]),
        ("branch,a,1,112233,Q-E,Park to Lake", &["ABC", "ABD"]),
        ("order,a,1,112233,Q-W,Park to Square", &["ACB"]),
        ("operator,b,1,112233,Q-N,Park to Hill", &["ABC"]),
        ("tram,a,0,112233,Q-N,Park to Hill", &["ABC"]),
        ("other,a,1,223344,Q-N,Park to Hill", &["ABC"]),
    ]);
    let ids: Vec<_> = net.lines.iter().map(|l| l.id.as_str()).collect();
    assert_eq!(ids, ["one", "branch", "order", "operator", "tram", "other"]);
    assert_eq!(net.lines[0].short, "Q");
    assert_eq!(net.lines[0].name, "Park to Hill");
    assert_eq!(net.lines[1].short, "Q-E");
    assert_eq!(net.attribution, "City Rail, North Rail");
}

#[test]
fn the_same_hops_can_be_split_into_different_services() {
    let net = network(&[("one,a,1,112233,One,Main", &["ABC", "BD"]), ("two,a,1,112233,Two,Branch", &["ABD", "BC"])]);
    assert_eq!(net.lines.len(), 2);
    assert_ne!(net.lines[0].paths, net.lines[1].paths);
}

#[test]
fn remove_direction_tokens_before_looking_for_a_shared_prefix() {
    let net = network(&[
        ("one,a,1,112233,Coast-NE,Coast Line – Northeast", &["ABC"]),
        ("two,a,1,112233,Coast-NW,Coast Line – Northwest", &["CBA"]),
    ]);
    assert_eq!(net.lines[0].short, "Coast");
    assert_eq!(net.lines[0].name, "Coast Line");
}

#[test]
fn matching_initials_do_not_make_a_station_name() {
    let net = network(&[
        ("one,a,1,112233,D-N,Docks to Downtown", &["ABC"]),
        ("two,a,1,112233,D-S,Downtown to Docks", &["CBA"]),
        ("east,a,1,332211,R-E,River Park to Lake", &["ABC"]),
        ("west,a,1,332211,R-W,River Pier to Hill", &["CBA"]),
    ]);
    assert_eq!(net.lines[0].short, "D");
    assert_eq!(net.lines[0].name, "Docks to Downtown");
    assert_eq!(net.lines[1].name, "River");
}

#[test]
fn names_use_the_whole_group_and_preserve_unicode() {
    let net = network(&[
        ("one,a,1,224466,湖线–NE,湖线（北行）", &["ABCA"]),
        ("two,a,1,224466,湖线–NW,湖线（南行）", &["BACB"]),
        ("three,a,1,990099,Alpha,Eastbound", &["ABC"]),
        ("four,a,1,990099,Beta,Westbound", &["CBA"]),
    ]);
    assert_eq!(net.lines.len(), 2);
    assert_eq!(net.lines[0].short, "湖线");
    assert_eq!(net.lines[0].name, "湖线");
    assert_eq!(net.lines[1].short, "Alpha");
    assert_eq!(net.lines[1].name, "Eastbound");
}

#[test]
fn invalid_and_missing_colors_never_merge_by_palette_coincidence() {
    let net = network(&[
        ("A,a,1,,Empty,", &["ABC"]),
        ("I,a,1,,Other,", &["ABC"]),
        ("Q,a,1,wrong,Broken,", &["ABC"]),
        ("Y,a,1,12💚,Broken again,", &["ABC"]),
        ("Z,a,1,FFFFFF,Pale-N,", &["ABC"]),
        ("X,a,1,ffffff,Pale-S,", &["CBA"]),
        ("K,a,1,FFEE33,Gold,", &["ABC"]),
    ]);
    assert_eq!(net.lines.len(), 6);
    for line in &net.lines {
        assert!(line.color.starts_with('#'));
        assert_eq!(line.color.len(), 7);
        assert!(line.color[1..].bytes().all(|b| b.is_ascii_hexdigit()));
        assert_ne!(line.color, "#ffffff");
    }
    assert_eq!(net.lines[4].short, "Pale");
    assert_eq!(net.lines[5].color, "#ffee33");
}
