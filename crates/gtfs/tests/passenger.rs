use auto_metro_map::{lay_out, Network, Options};
use auto_metro_map_gtfs::{read, read_with, Error, Pick, ReadOptions};
use std::collections::BTreeMap;

const HEADER: &str = "trip_id,stop_id,stop_sequence,pickup_type,drop_off_type";

fn feed(times: &str) -> BTreeMap<String, String> {
    BTreeMap::from([
        ("routes.txt".into(), include_str!("feed/routes.txt").into()),
        ("trips.txt".into(), include_str!("feed/trips.txt").into()),
        ("stops.txt".into(), include_str!("feed/stops.txt").into()),
        ("stop_times.txt".into(), times.into()),
    ])
}

fn passenger_network(times: &str) -> Result<Network, Error> {
    read_with(&feed(times), &Pick::default(), &ReadOptions { passenger_only: true, ..ReadOptions::default() })
}

#[test]
fn connects_pickup_only_to_drop_off_only_across_a_pass_through() {
    let network = passenger_network(&format!("{HEADER}\none,d,30,1,0\none,b,10,1,1\none,a1,2,0,1")).unwrap();
    assert_eq!(network.lines[0].paths, [["A", "d"]]);
    assert_eq!(network.stations.len(), 2);
}

#[test]
fn request_stops_and_empty_fields_allow_passengers() {
    for fields in ["2,1", "1,2", "3,1", "1,3", ",1", "1,", ","] {
        let times = format!("{HEADER}\none,a1,0,0,0\none,b,1,{fields}\none,d,2,0,0");
        let network = passenger_network(&times).unwrap();
        assert_eq!(network.lines[0].paths, [["A", "b", "d"]], "{fields}");
    }
}

#[test]
fn missing_columns_default_to_regular_service() {
    for (columns, values) in [("", ""), (",pickup_type", ",1"), (",drop_off_type", ",1")] {
        let times = format!("trip_id,stop_id,stop_sequence{columns}\none,a1,0{values}\none,d,1{values}");
        assert_eq!(passenger_network(&times).unwrap().lines[0].paths, [["A", "d"]], "{columns}");
    }
}

#[test]
fn trips_with_fewer_than_two_stations_after_filtering_disappear() {
    for calls in ["one,a1,0,0,0", "one,a1,0,1,1", "one,a1,0,0,0\none,a2,2,0,0"] {
        let network = passenger_network(&format!("{HEADER}\n{calls}\none,b,1,1,1")).unwrap();
        assert!(network.lines.is_empty(), "{calls}");
        assert!(network.stations.is_empty(), "{calls}");
    }
}

#[test]
fn skipped_platform_cannot_represent_a_nearby_namesake_in_either_order() {
    // b and c share a name and are within 150 metres. Only c serves passengers.
    let grouped = "one,b,10,1,1\none,a1,0,0,1\none,d,30,1,0\ntwo,c,20,3,1\ntwo,e,10,1,1\ntwo,a2,0,0,1";
    let interleaved = "one,b,10,1,1\none,a1,0,0,1\ntwo,c,20,3,1\none,d,30,1,0\ntwo,e,10,1,1\ntwo,a2,0,0,1";
    let grouped = passenger_network(&format!("{HEADER}\n{grouped}")).unwrap();
    let interleaved = passenger_network(&format!("{HEADER}\n{interleaved}")).unwrap();
    assert_eq!(grouped.lines[0].paths, [["A", "c"], ["A", "d"]]);
    assert_eq!(serde_json::to_vec(&interleaved).unwrap(), serde_json::to_vec(&grouped).unwrap());
}

#[test]
fn invalid_types_report_the_field_and_first_physical_line_after_rereading() {
    for (fields, message) in [("4,0", "invalid pickup_type"), ("0,bad", "invalid drop_off_type")] {
        let times = format!(
            "{HEADER},note\n\
             one,a1,0,0,0,\"two\nlines\"\n\
             two,d,0,0,0,\n\
             one,d,2,0,0,\n\n\
             two,e,1,{fields},\"more\ntext\""
        );
        let error = passenger_network(&times).unwrap_err();
        assert_eq!(error, Error { file: "stop_times.txt", line: 7, message: message.into() });
    }
}

#[test]
fn excluded_trips_do_not_require_valid_passenger_fields() {
    let times = format!("{HEADER}\nbus,b,0,bad,4\none,a1,0,0,1\none,c,1,1,0");
    assert_eq!(passenger_network(&times).unwrap().lines[0].paths, [["A", "c"]]);
}

#[test]
fn disabled_filter_ignores_both_fields_and_preserves_network_and_map_bytes() {
    let pick = Pick::default();
    let original = read(&feed("trip_id,stop_id,stop_sequence\none,a1,0\none,b,1\none,d,2"), &pick).unwrap();
    let map = |network: &Network| serde_json::to_vec(&lay_out(network, &Options::default()).unwrap()).unwrap();
    let original_map = map(&original);
    for fields in ["1,1", "bad,4"] {
        let files = feed(&format!("{HEADER}\none,a1,0,0,1\none,b,1,{fields}\none,d,2,1,0"));
        let network = read_with(&files, &pick, &ReadOptions::default()).unwrap();
        assert_eq!(serde_json::to_vec(&network).unwrap(), serde_json::to_vec(&original).unwrap());
        assert_eq!(map(&network), original_map);
    }
}
