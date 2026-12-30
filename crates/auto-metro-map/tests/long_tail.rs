use auto_metro_map::{
    lay_out_detailed, math,
    model::{Line, Point, Station},
    Map, Network, Options,
};
use std::collections::BTreeMap;

fn trunk(mut seed: u32, ratio: u32) -> Network {
    let mut draw = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        seed >> 16
    };
    let central_hops = 6 + draw() % 5;
    let total_hops = central_hops + 2 + draw() % 3;
    // Draw station numbers without replacement so sorting IDs cannot recover the path.
    let mut numbers: Vec<_> = (1..=total_hops + 1).collect();
    let mut stations = Vec::new();
    for i in 0..=total_hops {
        let number = numbers.swap_remove(draw() as usize % numbers.len());
        // Only the eastern tail has longer hops. A binary step keeps the ratio exact after translation.
        let distance = i.min(central_hops) + i.saturating_sub(central_hops) * ratio;
        stations.push(Station {
            id: format!("s{number}"),
            name: format!("Stop {number}"),
            lon: 12.0 + f64::from(distance) / 1024.0,
            lat: 45.0,
            ..Station::default()
        });
    }
    let line = Line {
        id: "T".into(),
        name: "Trunk".into(),
        color: "#006699".into(),
        paths: vec![stations.iter().map(|s| s.id.clone()).collect()],
        ..Line::default()
    };
    Network { name: "Long tail".into(), stations, lines: vec![line], ..Network::default() }
}

fn check_route(map: &Map, path: &[String], case: &str) {
    let station_at = |point: &Point| {
        let station = map.stations.iter().find(|s| s.at == *point);
        station.unwrap_or_else(|| panic!("{case}, no station at {point:?}")).id.as_str()
    };
    let mut neighbors = BTreeMap::<&str, Vec<&str>>::new();
    for track in &map.tracks {
        let [start, .., end] = track.points.as_slice() else {
            panic!("{case}, incomplete track {:?}", track.points);
        };
        let (a, b) = (station_at(start), station_at(end));
        let length: f64 = track.points.array_windows().map(|&[[x, y], [u, v]]| math::hypot(u - x, v - y)).sum();
        assert!(length.is_finite() && length > 0.0, "{case}, hop {a}-{b} has length {length}");
        neighbors.entry(a).or_default().push(b);
        neighbors.entry(b).or_default().push(a);
    }

    let mut previous = None;
    let mut current = path[0].as_str();
    for expected in &path[1..] {
        let mut onward = neighbors.remove(current).unwrap_or_default();
        onward.retain(|&id| Some(id) != previous);
        assert_eq!(onward, [expected.as_str()], "{case}, hop {current}-{expected}");
        previous = Some(current);
        current = onward[0];
    }
    assert_eq!(map.tracks.len(), path.len() - 1, "{case}, extra track after reaching {current}");
}

fn check_layout(network: &Network, seed: u32, ratio: u32, variant: &str) {
    let path = &network.lines[0].paths[0];
    let case = format!("seed={seed}, ratio={ratio}, {variant}, path={}", path.join("-"));
    let layout = lay_out_detailed(network, &Options::default()).unwrap_or_else(|e| panic!("{case}, {e}"));
    let map = &layout.map;
    assert_eq!(map.stations.len(), path.len(), "{case}");
    assert_eq!(layout.station_of.len(), network.stations.len(), "{case}");
    for (i, station) in network.stations.iter().enumerate() {
        let placed = layout.station_of[i].and_then(|index| map.stations.get(index));
        assert_eq!(placed.map(|s| &s.id), Some(&station.id), "{case}, station_of[{i}]");
    }
    check_route(map, path, &case);

    let report = &layout.report;
    assert_eq!(report.stations, path.len(), "{case}, reported stations");
    assert_eq!(report.hops, path.len() - 1, "{case}, reported hops");
    assert_eq!(report.missing_stations, 0, "{case}, missing stations");
    assert_eq!(report.missing_hops, 0, "{case}, missing hops");
    assert_eq!(report.extra_hops, 0, "{case}, extra hops");
    assert_eq!(report.wrong_station_order, 0, "{case}, wrong station order");
}

#[test]
fn long_tail_preserves_station_order() {
    for seed in [1701, 5, 777] {
        for ratio in [1, 30, 300] {
            let mut network = trunk(seed, ratio);
            check_layout(&network, seed, ratio, "original");

            network.stations.reverse();
            for station in &mut network.stations {
                station.lon += 1.0;
            }
            check_layout(&network, seed, ratio, "reversed and shifted");
        }
    }
}
