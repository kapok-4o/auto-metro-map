use auto_metro_map::{
    graph,
    model::{Line, Map, MapLine, MapStation, Network, Options, Point, Station, Track},
    water::{self, Geometry, Water},
};
use std::collections::BTreeMap;

const WEST: f64 = 2.;
const EAST: f64 = 14.;

// Each cut fixes x (axis 0) or y (axis 1) and returns the other coordinate
// along the drawn river. Half-open intervals count a crossing at a bend once.
fn cuts(river: &[Point], axis: usize, value: f64) -> impl Iterator<Item = f64> + '_ {
    river.array_windows().filter_map(move |&[a, b]| {
        if (a[axis] > value) == (b[axis] > value) {
            return None;
        }
        let t = (value - a[axis]) / (b[axis] - a[axis]);
        let other = 1 - axis;
        Some(a[other] + t * (b[other] - a[other]))
    })
}

fn rectangle(meridian: f64, reverse: bool) -> (Network, graph::Graph, Map) {
    let longitude = |offset: f64| {
        let lon = meridian + offset;
        if lon > 180. {
            lon - 360.
        } else {
            lon
        }
    };
    let stops = [
        ("NW", -0.012, 0.008, [WEST, 2.]),
        ("NE", 0.012, 0.008, [EAST, 2.]),
        ("SE", 0.012, -0.008, [EAST, 10.]),
        ("SW", -0.012, -0.008, [WEST, 10.]),
    ];
    let mut points = vec![[longitude(-0.020), 0.], [longitude(0.020), 0.]];
    if reverse {
        points.reverse();
    }
    let network = Network {
        stations: stops.map(|(id, x, lat, _)| Station { id: id.into(), lon: longitude(x), lat, ..Station::default() }).into(),
        lines: vec![Line {
            id: "Loop".into(),
            paths: vec![["NW", "NE", "SE", "SW", "NW"].map(String::from).to_vec()],
            ..Line::default()
        }],
        water: vec![Water {
            name: "River".into(),
            names: Default::default(),
            geometry: Geometry::River { points, width_m: None },
        }],
        ..Network::default()
    };
    let graph = graph::build(&network).unwrap();
    let stations: Vec<_> = graph
        .nodes
        .iter()
        .map(|node| {
            let (id, _, _, at) = stops[node.station.unwrap()];
            MapStation { id: id.into(), at, lines: node.lines.clone() }
        })
        .collect();
    let tracks =
        graph.edges.iter().map(|e| Track { points: e.ends.map(|i| stations[i].at).to_vec(), lines: e.lines.clone() }).collect();
    let lines = vec![MapLine { id: "Loop".into(), ..MapLine::default() }];
    (network, graph, Map { stations, tracks, lines, ..Map::default() })
}

fn track_parity(track: &Track, river: &[Point]) -> bool {
    let mut odd = false;
    for &[a, b] in track.points.array_windows() {
        let axis = usize::from(a[0] != b[0]);
        assert_eq!(a[axis], b[axis], "expected an axis-aligned track");
        for hit in cuts(river, axis, a[axis]) {
            odd ^= (a[1 - axis] > hit) != (b[1 - axis] > hit);
        }
    }
    odd
}

fn check_rectangle(meridian: f64, reverse: bool) -> [bool; 4] {
    let case = format!("meridian {meridian}, reverse {reverse}");
    let (network, graph, map) = rectangle(meridian, reverse);
    let water = water::place(&network, &graph, &map, &Options::default());
    let [Water { geometry: Geometry::River { points: river, .. }, .. }] = water.as_slice() else {
        panic!("{case}: expected one river, got {water:?}");
    };
    assert!(river.len() >= 2 && river.iter().flatten().all(|v| v.is_finite()), "{case}: {river:?}");
    // The reach extends a third of the rectangle's width past each side.
    // Allow a full width, but catch a wraparound even if it still crosses both tracks.
    let width = EAST - WEST;
    let local = WEST - width..=EAST + width;
    assert!(river.iter().all(|[x, _]| local.contains(x)), "{case}: river spans too far: {river:?}");

    let mut crossings = BTreeMap::new();
    for (edge, track) in graph.edges.iter().zip(&map.tracks) {
        let mut ids = edge.ends.map(|i| map.stations[i].id.as_str());
        ids.sort_unstable();
        crossings.insert(ids, track_parity(track, river));
    }
    assert_eq!(
        crossings,
        BTreeMap::from([(["NE", "NW"], false), (["NE", "SE"], true), (["NW", "SW"], true), (["SE", "SW"], false)]),
        "{case}: {river:?}"
    );

    // Cast north from each station independently of the track crossings.
    // Map y increases southwards, so an odd count means the south bank.
    let mut south = BTreeMap::new();
    let (start, end) = (river[0][0], river.last().unwrap()[0]);
    for station in &map.stations {
        let [x, y] = station.at;
        assert!(start.min(end) < x && x < start.max(end), "{case}: river ends short of {}", station.id);
        let mut odd = false;
        for height in cuts(river, 0, x) {
            assert_ne!(height, y, "{case}: river passes through {}", station.id);
            odd ^= height < y;
        }
        south.insert(station.id.as_str(), odd);
    }
    for [a, b] in [["NW", "NE"], ["SW", "SE"]] {
        assert_eq!(south[a], south[b], "{case}: {a} and {b} should share a bank");
    }
    for a in ["NW", "NE"] {
        for b in ["SW", "SE"] {
            assert_ne!(south[a], south[b], "{case}: {a} and {b} should be on opposite banks");
        }
    }
    ["NW", "NE", "SE", "SW"].map(|id| south[id])
}

#[test]
fn dateline_and_reversed_river_preserve_banks_and_crossings() {
    let reference = check_rectangle(0., false);
    assert_eq!(reference, [false, false, true, true], "south bank at Greenwich in NW, NE, SE, SW order");
    for (meridian, reverse) in [(0., true), (180., false), (180., true)] {
        assert_eq!(check_rectangle(meridian, reverse), reference, "meridian {meridian}, reverse {reverse}");
    }
}
