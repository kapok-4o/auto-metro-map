use auto_metro_map::Network;
use auto_metro_map_gtfs::{read_with, Pick, ReadOptions};
use std::collections::BTreeMap;

type Files = BTreeMap<String, String>;

const FRIDAY: &str = "20250411";
const SATURDAY: &str = "20250412";
const SUNDAY: &str = "20250413";
const NEXT_SATURDAY: &str = "20250419";

const TRIPS: [&str; 3] = ["west,main,w", "east,main,e", "east,branch,dock"];

fn branch_closure(date: &str) -> String {
    format!("service_id,date,exception_type\nbranch,{date},2")
}

fn feed(trips: &[&str]) -> Files {
    BTreeMap::from([
        ("agency.txt".into(), "agency_id,agency_name\nb,Bay Transit".into()),
        (
            "routes.txt".into(),
            "route_id,agency_id,route_type,route_color,route_short_name\nwest,b,1,3286AB,Bay-W\neast,b,1,3286AB,Bay-E".into(),
        ),
        ("trips.txt".into(), format!("route_id,service_id,trip_id\n{}", trips.join("\n"))),
        ("stops.txt".into(), "stop_id,stop_name,stop_lat,stop_lon\nA,Arch,0,2\nJ,Junction,0,1\nC,Cove,0,0\nD,Dock,1,0".into()),
        (
            "stop_times.txt".into(),
            "trip_id,stop_id,stop_sequence\n\
             w,A,1\nw,J,2\nw,C,3\n\
             e,C,1\ne,J,2\ne,A,3\n\
             dock,D,1\ndock,J,2\ndock,A,3"
                .into(),
        ),
        (
            "calendar.txt".into(),
            "service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date\n\
             main,1,1,1,1,1,1,0,20250401,20250430\n\
             branch,0,0,0,0,0,1,0,20250401,20250430"
                .into(),
        ),
        ("calendar_dates.txt".into(), branch_closure(NEXT_SATURDAY)),
    ])
}

fn on(files: &Files, date: &str) -> Network {
    let options = ReadOptions { date: Some(date.parse().unwrap()), ..ReadOptions::default() };
    read_with(files, &Pick::default(), &options).unwrap()
}

fn station_ids(net: &Network) -> Vec<&str> {
    let mut ids: Vec<_> = net.stations.iter().map(|station| station.id.as_str()).collect();
    ids.sort_unstable();
    ids
}

fn assert_merged(net: &Network) {
    assert_eq!(net.lines.len(), 1);
    let line = &net.lines[0];
    assert_eq!(line.id, "west");
    // Dropping the eastbound trips would leave the first route named Bay-W.
    assert_eq!(line.short, "Bay");
    assert_eq!(line.paths, [["A", "J", "C"]]);
    assert_eq!(station_ids(net), ["A", "C", "J"]);
    assert_eq!(net.attribution, "Bay Transit");
}

fn assert_split(net: &Network) {
    let ids: Vec<_> = net.lines.iter().map(|line| line.id.as_str()).collect();
    assert_eq!(ids, ["west", "east"]);
    assert_eq!(net.lines[0].paths, [["A", "J", "C"]]);
    let mut east = net.lines[1].paths.clone();
    east.sort_unstable();
    assert_eq!(east, [["A", "J", "C"], ["A", "J", "D"]]);
    assert_eq!(station_ids(net), ["A", "C", "D", "J"]);
    assert_eq!(net.attribution, "Bay Transit");
}

#[test]
fn group_complete_paths_for_each_service_day_in_either_trip_order() {
    let mut reversed = TRIPS;
    reversed.reverse();
    for trips in [TRIPS, reversed] {
        let files = feed(&trips);
        assert_merged(&on(&files, FRIDAY));
        assert_split(&on(&files, SATURDAY));

        let closed = on(&files, SUNDAY);
        assert!(closed.lines.is_empty());
        assert!(closed.stations.is_empty());
        assert!(closed.links.is_empty());
        assert!(closed.attribution.is_empty());
        assert_eq!(closed.name, "GTFS");

        assert_merged(&on(&files, FRIDAY));
    }
}

#[test]
fn cancelling_the_saturday_branch_merges_the_directions() {
    let mut files = feed(&TRIPS);
    assert_split(&on(&files, SATURDAY));
    files.insert("calendar_dates.txt".into(), branch_closure(SATURDAY));
    assert_merged(&on(&files, SATURDAY));
}
