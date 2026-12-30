use auto_metro_map::Network;
use auto_metro_map_gtfs::{read, Error, Pick};
use std::collections::BTreeMap;
use std::fmt::Write;

fn import(trips: &str, times: &str) -> Result<Network, Error> {
    let files = BTreeMap::from([
        ("agency.txt".into(), include_str!("feed/agency.txt").into()),
        ("routes.txt".into(), include_str!("feed/routes.txt").into()),
        ("stops.txt".into(), include_str!("feed/stops.txt").into()),
        ("trips.txt".into(), trips.into()),
        ("stop_times.txt".into(), times.into()),
    ]);
    read(&files, &Pick::default())
}

fn check_orders<const N: usize>(calls: &[[&str; N]], expected: &[&[&str]]) -> Vec<u8> {
    assert!(calls.len() >= 2 && N >= 2);
    let mut trips = String::from("route_id,trip_id\n");
    let mut grouped = String::new();
    let mut rounds = vec![String::new(); N];
    let mut late = String::new();
    let mut tail = String::new();
    for (trip, stops) in calls.iter().enumerate() {
        writeln!(trips, "M,{trip}").unwrap();
        for (i, stop) in stops.iter().enumerate() {
            let row = format!("{trip},{stop}\n");
            grouped.push_str(&row);
            rounds[i].push_str(&row);
            // Interrupt only the penultimate trip, after one call that cannot form a path.
            if trip == calls.len() - 2 && i > 0 {
                tail.push_str(&row);
            } else {
                late.push_str(&row);
            }
        }
    }
    late.push_str(&tail);

    let bytes = |order: &str, rows: &str| {
        let network = import(&trips, &format!("trip_id,stop_id,stop_sequence\n{rows}")).unwrap();
        assert_eq!(network.lines.len(), 1, "{order}");
        assert_eq!(network.lines[0].paths, expected, "{order}");
        serde_json::to_vec(&network).unwrap()
    };
    let original = bytes("grouped", &grouped);
    for (order, rows) in [("round robin", rounds.concat()), ("late interleaving", late)] {
        assert_eq!(bytes(order, &rows), original, "{order}");
    }
    original
}

#[test]
fn rereading_counts_the_prefix_once_on_both_sides_of_the_branch_cutoff() {
    let original = import(include_str!("feed/trips.txt"), include_str!("feed/stop_times.txt")).unwrap();
    let trunk = ["c,10", "a1,2", "d,30"];
    let branch = ["c,10", "a1,2", "e,30"];

    // Always encounter b before its nearby namesake c, even in round-robin order.
    // Counting the trunk prefix twice would hide the branch at exactly 1/20.
    let mut trips = [trunk; 20];
    trips[0][0] = "b,10";
    trips[18] = branch;
    check_orders(&trips, &[&["A", "b", "d"], &["A", "b", "e"]]);

    // This time the branch is in the 19-trip prefix. Counting it twice would
    // promote it from 1/21 to 2/40 and add Market to the original network.
    let mut trips = [trunk; 21];
    trips[0] = branch;
    trips[0][0] = "b,10";
    let bytes = check_orders(&trips, &[&["A", "b", "d"]]);
    assert_eq!(bytes, serde_json::to_vec(&original).unwrap());
}

#[test]
fn numeric_order_merges_adjacent_platforms_but_keeps_a_return_visit() {
    // Adjacent in the file, the two a1 calls are separated by b in sequence order.
    let trips = [["b,10", "a2,3", "d,100", "a1,2", "a1,20"], ["c,10", "a2,3", "e,100", "a1,2", "a1,20"]];
    check_orders(&trips, &[&["A", "b", "A", "d"], &["A", "b", "A", "e"]]);
}

fn check_error(call: &str, message: &str) {
    // With trip 1 present, the valid return to trip 0 triggers a reread before the bad row.
    for (other, line) in [("", 6), ("1,e,2,\n", 7)] {
        let mut times = format!(
            "trip_id,stop_id,stop_sequence,note\n\
             0,d,30,\"two\nlines\"\n\
             {other}0,a1,2,\n\
             \n\
             0,{call},\"bad\nstop\"\n"
        );
        // Keep the error away from EOF and give the unstable sort more than a short run of calls.
        for sequence in (31..=64).rev() {
            writeln!(times, "0,e,{sequence},").unwrap();
        }
        let error = import("route_id,trip_id\nM,0\nM,1\n", &times).unwrap_err();
        assert_eq!(error, Error { file: "stop_times.txt", line, message: message.into() });
    }
}

#[test]
fn unknown_stop_reports_the_original_record_start_even_after_reopening() {
    check_error("missing,10", "unknown stop_id missing");
    check_error(",10", "empty stop_id");
}

#[test]
fn duplicate_sequence_reports_the_later_physical_record_before_merging_platforms() {
    check_error("b,030", "duplicate stop_sequence 30");
    check_error("a2,02", "duplicate stop_sequence 2");
}
