use auto_metro_map::{lay_out, Network, Options};
use auto_metro_map_gtfs::{read, read_with, Error, ImportOptions, Pick, ReadOptions};
use std::collections::BTreeMap;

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

fn import(files: &Files) -> Result<Network, Error> {
    read_with(files, &Pick::default(), &ReadOptions { transfers: true, ..ReadOptions::default() })
}

fn transfers(files: &mut Files, rows: &str) {
    files.insert("transfers.txt".into(), format!("from_stop_id,to_stop_id,transfer_type\n{rows}"));
}

#[test]
fn walks_use_retained_stations_and_have_stable_order() {
    let mut files = feed();
    // 'near' shares a name and coordinates with b but only appears in transfers.
    // 'other' is a known station without a retained line.
    files.get_mut("stops.txt").unwrap().push_str("near,51.53,North,,0,0\nother,51.55,Other,,0,1\n");
    let mut expected = read(&files, &Pick::default()).unwrap();
    expected.links = vec![["A".into(), "b".into()], ["b".into(), "d".into()]];
    let rows = [
        // Repeated directions through different platforms of A and b.
        "d,c,2",
        "c,d,0",
        "b,d,2",
        "a1,c,0",
        "b,a2,1",
        "A,b,0",
        // Self-loops after grouping.
        "a1,a2,0",
        "a2,a1,1",
        "b,c,0",
        "c,b,0",
        // Excluded stops cannot add a link or cancel an allowed one.
        "e,d,0",
        "d,e,0",
        "A,other,0",
        "other,A,0",
        "near,A,3",
    ];
    for order in [rows.join("\n"), rows.into_iter().rev().collect::<Vec<_>>().join("\n")] {
        transfers(&mut files, &order);
        assert_eq!(serde_json::to_vec(&import(&files).unwrap()).unwrap(), serde_json::to_vec(&expected).unwrap());
    }
}

#[test]
fn one_way_permissions_and_conflicting_platform_rules_never_make_a_walk() {
    let mut files = feed();
    for rows in [
        "a1,b,0\na2,c,1",
        "d,A,2",
        "A,d,0\nd,a2,3",
        "a1,b,0\nc,a2,1\nA,c,3",
        "b,A,3\na1,c,2\nb,a2,1",
        "A,d,0\nd,A,4\nb,d,5\nd,b,1",
    ] {
        transfers(&mut files, rows);
        assert!(import(&files).unwrap().links.is_empty(), "{rows}");
    }
}

#[test]
fn route_and_trip_rules_neither_allow_nor_forbid_station_walks() {
    let mut files = feed();
    for field in ["from_route_id", "to_route_id", "from_trip_id", "to_trip_id"] {
        let id = if field.contains("route") { "M" } else { "one" };
        files.insert(
            "transfers.txt".into(),
            format!("transfer_type,{field},to_stop_id,from_stop_id\n0,{id},b,A\n0,,A,b\n0,,d,b\n1,,b,d\n3,{id},b,d"),
        );
        assert_eq!(import(&files).unwrap().links, [["b", "d"]], "{field}");
    }
}

#[test]
fn bad_references_and_types_report_the_first_physical_line_of_the_record() {
    let mut files = feed();
    for (row, detail) in [
        ("missing,b,1", "missing"),
        ("e,absent,0", "absent"),
        ("A,b,6", "transfer_type"),
        ("A,b,bad", "transfer_type"),
        ("A,b,", "transfer_type"),
    ] {
        files.insert(
            "transfers.txt".into(),
            format!("from_stop_id,to_stop_id,transfer_type,note\r\nA,b,0,\"two\r\nlines\"\r\n\r\n{row},\"more\ntext\""),
        );
        let err = import(&files).unwrap_err();
        assert_eq!((err.file, err.line), ("transfers.txt", 5), "{err}");
        assert!(err.message.contains(detail), "{err}");
    }
}

#[test]
fn disabled_or_missing_transfers_preserve_network_and_map_bytes() {
    let mut files = feed();
    let pick = Pick::default();
    let original = read(&files, &pick).unwrap();
    let map = |network: &Network| serde_json::to_vec(&lay_out(network, &Options::default()).unwrap()).unwrap();
    let check = |network: Network| {
        assert!(network.links.is_empty());
        assert_eq!(serde_json::to_vec(&network).unwrap(), serde_json::to_vec(&original).unwrap());
        assert_eq!(map(&network), map(&original));
    };
    check(import(&files).unwrap());
    for rows in ["a1,d,0\nd,a2,1", "\"broken"] {
        transfers(&mut files, rows);
        check(read(&files, &pick).unwrap());
        check(read_with(&files, &pick, &ReadOptions::default()).unwrap());
    }
    transfers(&mut files, "a1,d,0\nd,a2,1");
    let network = read_with(&files, &pick, &ImportOptions::default().with_transfers()).unwrap();
    assert_eq!(network.links, [["A", "d"]]);
}
