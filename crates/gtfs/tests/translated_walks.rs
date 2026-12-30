use auto_metro_map_gtfs::{read_with, Pick, ReadOptions};
use std::collections::BTreeMap;

type Files = BTreeMap<String, String>;

fn feed() -> Files {
    [
        ("routes.txt", "route_id,route_type\nM,1"),
        ("trips.txt", "route_id,trip_id\nM,out\nM,back"),
        (
            "stops.txt",
            "stop_id,stop_name,stop_lat,stop_lon,location_type,parent_station\n\
             A,East Market,35.000,139.000,1,\n\
             a1,East 1,35.000,139.000,0,A\n\
             a2,East 2,35.000,139.000,0,A\n\
             B,West Market,35.000,138.999,1,\n\
             b1,West 1,35.000,138.999,0,B\n\
             b2,West 2,35.000,138.999,0,B\n\
             C,Harbor,35.010,139.000,0,",
        ),
        (
            "stop_times.txt",
            "trip_id,stop_id,stop_sequence\n\
             out,a1,1\nout,C,2\nout,b1,3\n\
             back,b2,1\nback,C,2\nback,a2,3",
        ),
    ]
    .into_iter()
    .map(|(name, data)| (name.into(), data.into()))
    .collect()
}

fn row_orders(rows: &[&str]) -> [String; 2] {
    [rows.join("\n"), rows.iter().rev().copied().collect::<Vec<_>>().join("\n")]
}

fn check_imports(files: &Files, walks: &[[&str; 2]]) {
    let empty = BTreeMap::new();
    let market = BTreeMap::from([("ja".to_owned(), "市場".to_owned())]);
    for (translations, transfers) in [(false, false), (true, false), (false, true), (true, true)] {
        let options = ReadOptions { translations, transfers, ..ReadOptions::default() };
        let network = read_with(files, &Pick::default(), &options).unwrap();
        let names = if translations { &market } else { &empty };
        assert_eq!(network.stations.len(), 3, "{options:?}");
        for (id, name, expected) in [("A", "East Market", names), ("B", "West Market", names), ("C", "Harbor", &empty)] {
            let station = network.stations.iter().find(|s| s.id == id).unwrap();
            assert_eq!(station.name, name, "{id}, {options:?}");
            assert_eq!(&station.names, expected, "{id}, {options:?}");
        }

        assert_eq!(network.lines.len(), 1, "{options:?}");
        assert_eq!(network.lines[0].id, "M", "{options:?}");
        assert_eq!(network.lines[0].paths, [["A", "C", "B"]], "{options:?}");
        assert_eq!(network.links, if transfers { walks } else { &[] }, "{options:?}");
    }
}

fn check_row_orders(transfers: &[&str], walks: &[[&str; 2]]) {
    let mut files = feed();
    for names in row_orders(&["stops,stop_name,ja,市場,A", "stops,stop_name,ja,市場,B"]) {
        files.insert("translations.txt".into(), format!("table_name,field_name,language,translation,record_id\n{names}"));
        for rules in row_orders(transfers) {
            files.insert("transfers.txt".into(), format!("from_stop_id,to_stop_id,transfer_type\n{rules}"));
            check_imports(&files, walks);
        }
    }
}

#[test]
fn identical_translations_keep_the_walk_between_distinct_parents() {
    check_row_orders(&["a1,b1,0", "b2,a2,1"], &[["A", "B"]]);
}

#[test]
fn a_one_way_ban_on_another_platform_pair_vetoes_only_the_walk() {
    check_row_orders(&["a1,b1,0", "b2,a2,1", "a1,b2,3"], &[]);
}
