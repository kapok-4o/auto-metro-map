use auto_metro_map::{
    graph, lay_out_detailed,
    model::{Line, Station},
    quality, svg, Network, Options,
};
use std::{collections::BTreeSet, f64::consts::TAU};

fn stop(net: &mut Network, id: &str, x: f64, y: f64) {
    net.stations.push(Station { id: id.into(), name: id.into(), lon: x * 0.01, lat: y * 0.01, ..Default::default() });
}

fn service(net: &mut Network, path: Vec<String>) {
    let colors = ["#12618a", "#e86223", "#9352ab", "#179474", "#d13457", "#eca900", "#3063b4"];
    let id = (net.lines.len() + 1).to_string();
    net.lines.push(Line {
        name: format!("Line {id}"),
        id,
        color: colors[net.lines.len() % colors.len()].into(),
        paths: vec![path],
        ..Default::default()
    });
}

fn spokes(net: &mut Network, hub: &str, x: f64, n: usize, phase: f64) {
    stop(net, hub, x, 0.);
    for i in 0..n {
        let angle = (i as f64 + phase) * TAU / n as f64;
        let id = format!("{}{}", &hub[..1], i);
        stop(net, &id, x + auto_metro_map::math::cos(angle), auto_metro_map::math::cos(angle - TAU / 4.));
        service(net, vec![hub.into(), id]);
    }
}

fn star(n: usize) -> Network {
    let mut net = Network::default();
    spokes(&mut net, "Central", 0., n, 0.);
    net
}

fn check(net: &Network, groups: &[(&str, usize)]) {
    let options = Options::default();
    let result = lay_out_detailed(net, &options).unwrap();
    let map = &result.map;
    let graph = graph::build(net).unwrap();
    let report = quality::measure_network(net, &graph, map);
    assert_eq!(report.hard_violations, 0, "{report:?}");
    assert_eq!((report.stations, report.missing_stations, report.false_crossings), (net.stations.len(), 0, 0));
    assert_eq!((report.missing_hops, report.extra_hops), (0, 0));
    // These fixtures have one service per track and no geographic crossings.
    let pair = |a: &str, b: &str, id: &str| (a.min(b).to_string(), a.max(b).to_string(), id.to_string());
    let expected: BTreeSet<_> = net
        .lines
        .iter()
        .flat_map(|l| l.paths.iter().flat_map(|p| p.windows(2)).map(move |w| pair(&w[0], &w[1], &l.id)))
        .collect();
    let at = |p| &map.stations.iter().find(|s| s.at == p).unwrap().id;
    let actual: BTreeSet<_> = map
        .tracks
        .iter()
        .map(|t| {
            assert_eq!(t.lines.len(), 1);
            pair(at(t.points[0]), at(*t.points.last().unwrap()), &map.lines[t.lines[0]].id)
        })
        .collect();
    assert_eq!(actual, expected);
    assert_eq!(map.tracks.len(), expected.len());
    for (index, station) in net.stations.iter().enumerate() {
        assert_eq!(map.stations[result.station_of[index].unwrap()].id, station.id);
    }
    let lists = &map.station_groups;
    assert_eq!(lists.len(), groups.len());
    assert_eq!(report.split_stations, groups.len());
    assert_eq!(report.station_markers, result.report.station_markers);
    // The graph-only checker expects station and line indices in map order.
    let mut canonical = net.clone();
    canonical.stations.sort_by(|a, b| a.id.cmp(&b.id));
    canonical.lines.sort_by(|a, b| a.id.cmp(&b.id));
    assert_eq!(quality::measure(&graph::build(&canonical).unwrap(), map).hard_violations, 0);
    let bytes = serde_json::to_vec(map).unwrap();
    let restored: auto_metro_map::Map = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(serde_json::to_vec(&restored).unwrap(), bytes);
    let svg = svg::render(map, &svg::Theme::light());
    assert!(svg.contains(r#"id="station-connectors""#));
    let desc = svg.split_once("<desc>").unwrap().1.split_once("</desc>").unwrap().0;
    for &(name, count) in groups {
        let station = net.stations.iter().position(|s| s.id == name).unwrap();
        let list = lists.iter().find(|l| l[0] == result.station_of[station].unwrap()).unwrap();
        assert_eq!(list.len(), count);
        assert_eq!(report.station_markers[name], count);
        for (i, line) in net.lines.iter().enumerate() {
            if line.paths.iter().any(|p| p.first() == p.last() && p[0] == name) {
                assert_eq!(list.iter().filter(|&&v| map.stations[v].lines.contains(&result.line_of[i])).count(), 1);
            }
        }
        assert_eq!(map.labels.iter().filter(|l| l.station == name).count(), 1);
        assert_eq!(desc.matches(name).count(), 1);
        for (i, &v) in list.iter().enumerate() {
            let marker = &map.stations[v];
            assert_eq!(marker.id, name);
            let degree = map.tracks.iter().filter(|t| t.points.contains(&marker.at)).count();
            assert!(degree + usize::from(i > 0) + usize::from(i + 1 < count) <= 8);
        }
        for &[a, b] in list.array_windows() {
            assert!(map.links.contains(&[a, b]));
            let [p, q] = [a, b].map(|i| map.stations[i].at);
            let d = auto_metro_map::math::hypot(p[0] - q[0], p[1] - q[1]);
            assert!((0.4..=1.5).contains(&d), "{d}");
            for segment in map.tracks.iter().flat_map(|t| t.points.array_windows::<2>()) {
                let [u, v] = *segment;
                let side = |a: [f64; 2], b: [f64; 2], c: [f64; 2]| (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
                assert!(side(p, q, u) * side(p, q, v) >= -1e-8 || side(u, v, p) * side(u, v, q) >= -1e-8);
                if side(p, q, u).abs() + side(p, q, v).abs() < 1e-8 {
                    let along = |w: [f64; 2]| ((w[0] - p[0]) * (q[0] - p[0]) + (w[1] - p[1]) * (q[1] - p[1])) / d;
                    assert!(along(u).max(along(v)) <= 1e-8 || along(u).min(along(v)) >= d - 1e-8);
                }
            }
        }
    }
    let mut other = net.clone();
    other.stations.reverse();
    other.lines.reverse();
    let reversed = lay_out_detailed(&other, &options).unwrap();
    assert_eq!(serde_json::to_vec(map).unwrap(), serde_json::to_vec(&reversed.map).unwrap());
    for (i, s) in other.stations.iter_mut().enumerate() {
        s.lon += (i % 5) as f64 * 0.000001;
        s.lat -= (i % 3) as f64 * 0.000001;
    }
    let jitter = lay_out_detailed(&other, &Options::transit()).unwrap();
    assert_eq!(jitter.report.hard_violations, 0);
    assert_eq!(jitter.report.station_markers, report.station_markers);
    assert_eq!(quality::measure_network(&other, &graph::build(&other).unwrap(), &jitter.map).hard_violations, 0);
}

#[test]
fn nine() {
    check(&star(9), &[("Central", 2)]);
}
#[test]
fn ten() {
    check(&star(10), &[("Central", 2)]);
}
#[test]
fn twelve() {
    check(&star(12), &[("Central", 2)]);
}
#[test]
fn nearly_full_pair_of_markers() {
    let mut net = star(13);
    for (i, line) in net.lines.iter_mut().enumerate() {
        line.id = format!("Test{}", i + 1);
    }
    let result = lay_out_detailed(&net, &Options::transit()).unwrap();
    assert_eq!(result.report.station_markers["Central"], 2);
    assert_eq!(result.report.hard_violations, 0);
}

#[test]
fn sixteen() {
    check(&star(16), &[("Central", 3)]);
}
#[test]
fn adjacent() {
    let mut net = Network::default();
    spokes(&mut net, "West", -1.2, 8, 0.5);
    spokes(&mut net, "East", 1.2, 8, 0.5);
    service(&mut net, vec!["West".into(), "East".into()]);
    check(&net, &[("West", 2), ("East", 2)]);
}
#[test]
fn on_ring() {
    let mut net = Network::default();
    stop(&mut net, "Central", 0., 0.);
    for i in 0..7 {
        let id = format!("S{i}");
        let angle = (i as f64 - 3.) * TAU / 10.;
        stop(&mut net, &id, auto_metro_map::math::cos(angle), auto_metro_map::math::cos(angle - TAU / 4.));
        service(&mut net, vec!["Central".into(), id]);
    }
    let mut ring = vec!["Central".to_owned()];
    for i in 1..8 {
        let angle = i as f64 * TAU / 8.;
        let id = format!("R{i}");
        stop(&mut net, &id, 2. * (auto_metro_map::math::cos(angle) - 1.), 2. * auto_metro_map::math::cos(angle - TAU / 4.));
        ring.push(id);
    }
    ring.push("Central".into());
    service(&mut net, ring);
    check(&net, &[("Central", 2)]);
}
#[test]
fn through_trains() {
    let mut net = star(10);
    net.lines.clear();
    for i in 0..3 {
        service(&mut net, vec![format!("C{i}"), "Central".into(), format!("C{}", i + 5)]);
    }
    for i in [3, 4, 8, 9] {
        service(&mut net, vec!["Central".into(), format!("C{i}")]);
    }
    check(&net, &[("Central", 2)]);
    let map = lay_out_detailed(&net, &Options::default()).unwrap().map;
    for i in 0..3 {
        let ends: Vec<_> = map
            .tracks
            .iter()
            .filter(|t| t.lines.contains(&i))
            .flat_map(|t| &t.points)
            .filter(|p| map.stations.iter().any(|s| s.id == "Central" && s.at == **p))
            .collect();
        assert_eq!(ends.len(), 2);
        assert_eq!(ends[0], ends[1]);
    }
}

#[test]
fn eight_ports_can_carry_more_than_eight_lines() {
    let mut net = star(8);
    service(&mut net, vec!["Central".into(), "C0".into()]);
    let layout = lay_out_detailed(&net, &Options::default()).unwrap();
    assert_eq!(layout.map.stations.len(), 9);
    assert_eq!(layout.report.hops, 8);
    assert!(serde_json::to_value(layout.map).unwrap().get("station_groups").is_none());
}

#[test]
fn shared_express_chord_does_not_consume_an_extra_port() {
    let mut net = star(8);
    stop(&mut net, "Far", 2., 0.);
    net.lines[0].paths[0].push("Far".into());
    service(&mut net, vec!["Central".into(), "Far".into()]);
    let layout = lay_out_detailed(&net, &Options::default()).unwrap();
    assert!(layout.map.station_groups.is_empty());
    assert_eq!(layout.report.hard_violations, 0);
}

#[test]
fn crossing_beyond_a_split_and_merged_platforms_keep_their_identities() {
    let mut net = star(9);
    stop(&mut net, "North", 0.7, 0.2);
    stop(&mut net, "South", 0.7, -0.2);
    service(&mut net, vec!["South".into(), "North".into()]);
    let mut platform = net.stations[0].clone();
    platform.id = "annex".into();
    platform.lon += 0.00001;
    net.stations.push(platform);
    net.lines[1].paths[0][0] = "annex".into();
    let graph = graph::build(&net).unwrap();
    assert_eq!(graph.nodes.iter().filter(|n| n.station.is_none()).count(), 1);
    let layout = lay_out_detailed(&net, &Options::default()).unwrap();
    assert_eq!(layout.station_of[0], *layout.station_of.last().unwrap());
    assert_eq!(layout.station_of[0], Some(layout.map.station_groups[0][0]));
    let report = quality::measure_network(&net, &graph, &layout.map);
    assert_eq!((report.stations, report.hops, report.hard_violations), (12, 10, 0), "{report:?}");
}

#[test]
fn a_connector_cannot_hide_a_bad_hop_or_a_bad_drawing() {
    let net = star(9);
    let graph = graph::build(&net).unwrap();
    let map = lay_out_detailed(&net, &Options::default()).unwrap().map;
    let measure = |m: &auto_metro_map::Map| quality::measure_network(&net, &graph, m);
    let [a, b] = map.links[0];
    let [p, q] = [a, b].map(|i| map.stations[i].at);
    let mut bad = map.clone();
    bad.links.clear();
    assert_eq!(measure(&bad).invalid_station_groups, 1);
    bad = map.clone();
    bad.stations[b].at[0] += 10.;
    assert_eq!(measure(&bad).long_connectors, 1);
    bad = map.clone();
    let middle = [(p[0] + q[0]) / 2., (p[1] + q[1]) / 2.];
    bad.stations.iter_mut().find(|s| s.id != "Central").unwrap().at = middle;
    assert_eq!(measure(&bad).connector_hits, 1);
    bad = map.clone();
    bad.tracks.push(auto_metro_map::model::Track { points: vec![p, q], lines: vec![0] });
    let report = measure(&bad);
    assert_eq!((report.connector_hits, report.extra_hops), (1, 1));
    bad = map.clone();
    let [x, y] = [p[1] - q[1], q[0] - p[0]];
    bad.tracks[0].points = vec![[middle[0] + x, middle[1] + y], [middle[0] - x, middle[1] - y]];
    assert_eq!(measure(&bad).connector_hits, 1);
    bad = map.clone();
    let removed = bad.tracks.iter().position(|t| t.points.contains(&q)).unwrap();
    let track = bad.tracks.remove(removed);
    assert_eq!(measure(&bad).missing_hops, 1);
    bad.tracks.extend([track.clone(), track]);
    assert_eq!(measure(&bad).extra_hops, 1);
    bad = map.clone();
    bad.station_groups[0][1] = usize::MAX;
    assert!(measure(&bad).invalid_station_groups > 0);
    bad = map.clone();
    bad.station_groups.clear();
    assert_eq!(measure(&bad).duplicate_stations, 1);
    bad = map.clone();
    bad.stations[b].lines.push(map.stations[a].lines[0]);
    assert!(measure(&bad).wrong_station_lines > 0);
    bad = map.clone();
    bad.stations[b].lines.pop();
    assert!(measure(&bad).wrong_station_lines > 0);
}
