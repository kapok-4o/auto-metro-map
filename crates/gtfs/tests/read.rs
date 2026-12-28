use auto_metro_map_gtfs::{read, Mode, Pick};
use std::collections::BTreeMap;
use std::fmt::Write;

type Files = BTreeMap<String, String>;

fn feed() -> Files {
    [
        ("agency.txt", include_str!("feed/agency.txt")),
        ("routes.txt", include_str!("feed/routes.txt")),
        ("trips.txt", include_str!("feed/trips.txt")),
        ("stops.txt", include_str!("feed/stops.txt")),
        ("stop_times.txt", include_str!("feed/stop_times.txt")),
    ]
    .into_iter()
    .map(|(name, data)| (name.into(), data.into()))
    .collect()
}

#[test]
fn interleaved_trips_merge_at_stations_and_nearby_namesakes() {
    let network = read(&feed(), &Pick::default()).unwrap();
    assert_eq!(network.attribution, "City, \"Rail\"");
    assert_eq!(network.lines.len(), 1);
    let line = &network.lines[0];
    assert_eq!(line.paths, [["A", "b", "d"]]);
    assert_eq!(line.color, "#c3110f");
    assert_eq!(line.name, "Main Line");
    assert_eq!(line.short, "M1");
    assert_eq!(network.stations.len(), 3);
    assert_eq!(network.stations[0].name, "Town, Centre");
    assert_eq!(network.stations[0].lat, 51.5101);
}

#[test]
fn sort_calls_before_combining_consecutive_platforms() {
    let mut files = feed();
    files.insert("stop_times.txt".into(), "trip_id,stop_id,stop_sequence\none,b,20\none,a1,0\none,d,30\none,a2,3\n".into());
    let network = read(&files, &Pick::default()).unwrap();
    assert_eq!(network.lines[0].paths, [["A", "b", "d"]]);
}

#[test]
fn bom_quoted_newlines_and_spare_columns() {
    let mut files = feed();
    files.insert(
        "routes.txt".into(),
        "\u{feff}extra,route_type,route_id,route_long_name\r\n\
        \"one,\r\ntwo\",1,\"M\",\"River\r\n\"\"Express\"\"\"\r\n,3,B,Buses"
            .into(),
    );
    let network = read(&files, &Pick::default()).unwrap();
    assert_eq!(network.lines[0].name, "River\r\n\"Express\"");
    assert_eq!(network.lines[0].short, "M");
    assert_eq!(network.lines[0].color.len(), 7);
    assert_eq!(network.lines[0].color.as_bytes()[0], b'#');
}

#[test]
fn select_modes_and_agencies() {
    let mut files = feed();
    files.insert("agency.txt".into(), "agency_id,agency_name\nA,Alpha\nB,Beta".into());
    let mut routes = "route_id,route_type,agency_id\n".to_owned();
    let mut trips = "trip_id,route_id\n".to_owned();
    let mut times = "trip_id,stop_id,stop_sequence\n".to_owned();
    for kind in [0, 1, 2, 3, 12, 109, 400, 401, 402, 403, 404, 405, 700, 900, 901] {
        let agency = if kind < 100 { "A" } else { "B" };
        writeln!(routes, "{kind},{kind},{agency}").unwrap();
        writeln!(trips, "{kind},{kind}").unwrap();
        writeln!(times, "{kind},a1,20\n{kind},d,5").unwrap();
    }
    files.insert("routes.txt".into(), routes);
    files.insert("trips.txt".into(), trips);
    files.insert("stop_times.txt".into(), times);

    let network = read(&files, &Pick::default()).unwrap();
    let ids: Vec<_> = network.lines.iter().map(|l| l.id.as_str()).collect();
    assert_eq!(ids, ["0", "1", "12", "400", "401", "402", "403", "404", "405", "900", "901"]);
    assert_eq!(network.lines[8].mode, Mode::Monorail);
    assert_eq!(network.lines[9].mode, Mode::Tram);
    assert_eq!(network.attribution, "Alpha, Beta");
    let pick = Pick { modes: vec![Mode::Rail], agencies: vec!["B".into()] };
    let network = read(&files, &pick).unwrap();
    assert_eq!(network.attribution, "Beta");
    assert_eq!(network.lines.len(), 1);
    assert_eq!(network.lines[0].mode, Mode::Rail);
    assert_eq!(network.lines[0].name, "109");
    assert_eq!(network.lines[0].short, "109");
}

fn service(paths: &[&str]) -> Files {
    let mut files = feed();
    let mut trips = "route_id,trip_id\n".to_owned();
    let mut times = "stop_id,trip_id,stop_sequence\n".to_owned();
    for (i, path) in paths.iter().enumerate() {
        writeln!(trips, "M,{i}").unwrap();
        for (j, stop) in path.char_indices().rev() {
            let stop = if stop == 'A' { "a1".to_owned() } else { stop.to_string() };
            writeln!(times, "{stop},{i},{j}").unwrap();
        }
    }
    files.insert("trips.txt".into(), trips);
    files.insert("stop_times.txt".into(), times);
    files
}

#[test]
fn rotated_and_reversed_rings_collapse_and_repeat_the_first_station() {
    let files = service(&["AbdA", "dAbd", "bdAb", "AdbA", "Ab", "Ad"]);
    let network = read(&files, &Pick::default()).unwrap();
    assert_eq!(network.lines[0].paths, [["A", "b", "d", "A"]]);
}

#[test]
fn count_rotations_together_before_filtering_even_with_repeated_stops() {
    let mut paths = vec!["Abd"; 38];
    paths.extend(["AbAdAeA", "dAbAeAd"]);
    let network = read(&service(&paths), &Pick::default()).unwrap();
    assert_eq!(network.lines[0].paths[0], ["A", "b", "A", "d", "A", "e", "A"]);
}

#[test]
fn a_ring_can_be_split_across_services_but_needs_a_real_closing_hop() {
    let ring = read(&service(&["Abd", "Aed"]), &Pick::default()).unwrap();
    assert_eq!(ring.lines[0].paths, [["A", "b", "d", "e", "A"]]);
    let open = read(&service(&["Abd", "de"]), &Pick::default()).unwrap();
    assert_eq!(open.lines[0].paths.len(), 2);
}

#[test]
fn excluded_stops_do_not_supply_a_station_id() {
    let mut files = feed();
    files.get_mut("stops.txt").unwrap().push_str("00,51.53,North,,0,0\n");
    files.get_mut("stop_times.txt").unwrap().push_str("00,3,bus,08:30:00,08:30:00\n");
    let network = read(&files, &Pick::default()).unwrap();
    assert_eq!(network.lines[0].paths, [["A", "b", "d"]]);
}

#[test]
fn two_shorter_services_can_cover_more_than_the_longest_and_one_other() {
    // Both outer branches are necessary. Choosing the trunk first would
    // require three paths even though these two also cover the entire trunk.
    let mut files = service(&["Abdef", "gAbd", "defh"]);
    files.get_mut("stops.txt").unwrap().push_str("f,51.56,F,,0,0\ng,51.57,G,,0,0\nh,51.58,H,,0,0\n");
    let network = read(&files, &Pick::default()).unwrap();
    assert_eq!(network.lines[0].paths, [["d", "b", "A", "g"], ["d", "e", "f", "h"]]);
}

#[test]
fn a_branch_at_the_cutoff_survives_and_longer_covers_win_ties() {
    let mut paths = vec!["Abd"; 18];
    paths.extend(["Abe", "be"]);
    let network = read(&service(&paths), &Pick::default()).unwrap();
    assert_eq!(network.lines[0].paths, [["A", "b", "d"], ["A", "b", "e"]]);
}

#[test]
fn skip_diversions_but_keep_branches_and_remove_short_workings() {
    let mut paths = vec!["Abd"; 18];
    paths.extend(["dbA", "Ab", "Abe", "ebA", "Ade"]);
    let files = service(&paths);
    let network = read(&files, &Pick::default()).unwrap();
    assert_eq!(network.lines[0].paths, [["A", "b", "d"], ["A", "b", "e"]]);
    assert_eq!(
        serde_json::to_string(&network).unwrap(),
        serde_json::to_string(&read(&files, &Pick::default()).unwrap()).unwrap()
    );
}

#[test]
fn errors_use_physical_record_lines() {
    for (file, contents, line, detail) in [
        ("routes.txt", "route_id,route_type\nM,1,extra", 2, "fields"),
        ("routes.txt", "route_id,route_type\n\"東\"x,1", 2, "quote"),
        ("routes.txt", "route_id,route_type\nM,1\nM,1", 3, "duplicate"),
        ("stops.txt", "stop_id,stop_name,stop_lat,stop_lon,parent_station\nz,Z,0,0,z", 2, "parent_station"),
        ("stops.txt", "stop_id,stop_name,stop_lat,stop_lon,parent_station\nz,Z,0,0,x", 2, "parent_station"),
        ("stop_times.txt", "trip_id,stop_id,stop_sequence\none,b,-1", 2, "stop_sequence"),
        ("routes.txt", "route_id,route_type\n\"M\n1\",1\nB,bus", 4, "route_type"),
        ("routes.txt", "route_id,route_type\r\n\"M,1", 2, "quote"),
        ("stops.txt", "stop_id,stop_name,stop_lat,stop_lon\nz,Z,NaN,0", 2, "stop_lat"),
        ("trips.txt", "route_id,trip_id\nX,0", 2, "route_id"),
        ("stop_times.txt", "trip_id,stop_id,stop_sequence\none,d,1\none,b,1", 3, "stop_sequence"),
        ("stop_times.txt", "trip_id,stop_id,stop_sequence\none,z,0", 2, "stop_id"),
        ("stop_times.txt", "trip_id,stop_id\none,d", 1, "stop_sequence"),
    ] {
        let mut files = feed();
        files.insert(file.into(), contents.into());
        let err = read(&files, &Pick::default()).unwrap_err();
        assert_eq!((err.file, err.line), (file, line), "{err}");
        assert!(err.to_string().contains(detail), "{err}");
    }
}
