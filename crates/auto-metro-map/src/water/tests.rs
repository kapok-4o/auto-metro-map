use super::*;
use crate::{lay_out, svg};

#[test]
fn touches_are_not_crossings() {
    let track = [[0., 0.], [4., 0.]];
    assert!(!parity(&track, &[[1., 1.], [2., 0.], [3., 1.]]));
    assert!(parity(&track, &[[1., 1.], [2., 0.], [3., -1.]]));
}

#[test]
#[ignore = "release timing and local water fixtures"]
fn city_report() {
    let classic = ["london", "vienna", "chengdu", "berlin", "guangzhou", "paris", "tokyo"];
    let transit = ["guangzhou", "london", "newyork", "vienna"];
    let cases = classic.into_iter().map(|city| (city, Options::default()));
    for (city, options) in cases.chain(transit.map(|city| (city, Options::transit()))) {
        let Ok(bytes) = std::fs::read(format!("../../tools/cache/water-test/{city}.json"))
            .or_else(|_| std::fs::read(format!("../../examples/{city}.json")))
        else {
            continue;
        };
        let mut net: Network = serde_json::from_slice(&bytes).unwrap();
        let input = std::mem::take(&mut net.water);
        let mut map = lay_out(&net, &options).unwrap();
        let dry = svg::render(&map, &svg::Theme::light());
        let graph = crate::graph::build(&net).unwrap();
        net.water = input;
        let mut samples = Vec::new();
        for _ in 0..7 {
            let start = std::time::Instant::now();
            let features = place(&net, &graph, &map, &options);
            samples.push(start.elapsed());
            if !map.water.is_empty() {
                assert_eq!(serde_json::to_vec(&map.water).unwrap(), serde_json::to_vec(&features).unwrap());
            }
            map.water = features;
        }
        samples.sort();
        let time = samples[3];
        println!("{city} range {:.2?} to {:.2?}", samples[0], samples[6]);
        let svg = svg::render(&map, &svg::Theme::light());
        if let Some((before, water)) = svg.split_once(r#"<g id="water""#) {
            let (_, after) = water.split_once("</g>").unwrap();
            assert!(format!("{before}{after}") == dry, "{city} foreground changed");
        } else {
            assert!(svg == dry);
        }
        let labels = svg.split_once("id=\"water\"").map_or("", |(_, s)| s.split_once("</g>").unwrap().0);
        println!("{city} {time:.2?} {}/{} items {} names", map.water.len(), net.water.len(), labels.matches("<text ").count());
        let frame = Frame::new(&net, &graph, &map).unwrap();
        assert_eq!(map.water.len(), net.water.len(), "{city}");
        let mut previous = Vec::new();
        for f in &map.water {
            if let Geometry::River { points, .. } = &f.geometry {
                let input = net.water.iter().find(|w| w.name == f.name).unwrap();
                let Geometry::River { points: geo, .. } = &input.geometry else { unreachable!() };
                let source: Vec<_> = geo.iter().map(|&p| frame.project(p).unwrap()).collect();
                let span = sub(source[source.len() - 1], source[0]);
                let axis = usize::from(span[1].abs() > span[0].abs());
                let bank = |p: Point, line: &[Point]| {
                    let mut q = p;
                    q[1 - axis] = -1e9;
                    let between = (p[axis] - line[0][axis]) * (p[axis] - line[line.len() - 1][axis]) < 0.;
                    (between, parity(&[p, q], line))
                };
                let mut count = 0;
                let mut wrong = 0;
                for (node, &at) in graph.nodes.iter().zip(&frame.at) {
                    let (ok, b) = bank(node.at, &source);
                    let (ok2, x) = bank(at, points);
                    if ok && ok2 && node.station.is_some() {
                        count += 1;
                        wrong += usize::from(x != b);
                    }
                }
                octilinear(points);
                assert_eq!(wrong, 0, "{city} {}", f.name);
                check_hops(&net, &frame, &source, points);
                let d = points
                    .windows(2)
                    .flat_map(|e| frame.at.iter().map(move |&p| distance(p, nearest(p, e[0], e[1]))))
                    .fold(f64::INFINITY, f64::min);
                let extra = previous
                    .iter()
                    .flat_map(|line: &&[Point]| line.windows(2))
                    .map(|e| {
                        points
                            .windows(2)
                            .filter(|v| {
                                let a = sub(e[1], e[0]);
                                let b = sub(v[1], v[0]);
                                cross(a, sub(v[0], e[0])) * cross(a, sub(v[1], e[0])) < -1e-8
                                    && cross(b, sub(e[0], v[0])) * cross(b, sub(e[1], v[0])) < -1e-8
                            })
                            .count()
                    })
                    .sum::<usize>();
                assert_eq!(extra, 0, "{city} {}", f.name);
                let title = river_title(&f.name, &map.water);
                assert_eq!(labels.matches(&format!(">{title}</text>")).count(), 1, "{city}");
                previous.push(points.as_slice());
                let crossings = map.tracks.iter().filter(|t| parity(&t.points, points)).count();
                let sharp = points.windows(3).filter(|w| turn(sub(w[1], w[0]), sub(w[2], w[1])) > 2.).count();
                println!(
                    "  {} {} runs banks {wrong}/{count} {:.1} cells min {:.2} crossings {crossings} extra {extra} sharp {sharp} label {}",
                    f.name,
                    points.len() - 1,
                    length(points),
                    d,
                    labels.contains(&f.name)
                );
            }
        }
    }
}

// A rectangular line with one stop pushed south of its geographic bank.
fn rectangle() -> (Network, Graph, Map) {
    use crate::model::{Line, MapStation, Station, Track};
    let mut net = Network::default();
    for (i, [x, y]) in [[0., 0.], [10., 0.], [10., 10.], [0., 10.], [5., 4.]].into_iter().enumerate() {
        net.stations.push(Station { id: i.to_string(), lon: x * 0.002, lat: -y * 0.002, ..Station::default() });
    }
    net.lines.push(Line {
        id: "1".into(),
        paths: vec![[0, 1, 2, 3, 0].map(|i| i.to_string()).to_vec(), [0, 4, 2].map(|i| i.to_string()).to_vec()],
        ..Line::default()
    });
    let graph = crate::graph::build(&net).unwrap();
    let at = [[0., 0.], [10., 0.], [10., 10.], [0., 10.], [5., 6.]];
    let mut map = Map::default();
    for (i, &p) in at.iter().enumerate() {
        map.stations.push(MapStation { id: i.to_string(), at: p, ..MapStation::default() });
    }
    for e in &graph.edges {
        map.tracks.push(Track { points: e.ends.map(|n| at[n]).to_vec(), lines: vec![0] });
    }
    (net, graph, map)
}

fn river() -> Water {
    serde_json::from_str(r#"{"name":"River","names":{"de":"A&B"},"kind":"river","points":[[-0.005,-0.01],[0.025,-0.01]]}"#)
        .unwrap()
}

fn measured_river(width: f64) -> Water {
    let mut item = river();
    let Geometry::River { width_m, .. } = &mut item.geometry else { unreachable!() };
    *width_m = Some(width);
    item
}

fn octilinear(line: &[Point]) {
    for e in line.windows(2) {
        let [x, y] = sub(e[0], e[1]).map(f64::abs);
        assert!(x.max(y) > 1e-8 && (x.min(y) < 1e-8 || (x - y).abs() < 1e-8));
    }
}

#[test]
fn distant_water_does_not_expand_the_canvas() {
    let (_, _, mut map) = rectangle();
    let theme = svg::Theme::light();
    let dry = svg::render(&map, &theme);
    let mut feature = river();
    feature.geometry = Geometry::River { points: vec![[-1000., 1000.], [0., 0.], [1000., 0.]], width_m: None };
    map.water.push(feature);
    let wet = svg::render(&map, &theme);
    assert_eq!(wet.split_once('>').unwrap().0, dry.split_once('>').unwrap().0);
    assert!(wet.contains(r#"clip-path="url(#water-clip)""#));
    assert!(wet.contains(r#"<clipPath id="water-clip"><rect "#));
}

#[test]
fn change_the_river_bank_without_moving_the_station() {
    let (mut net, g, mut map) = rectangle();
    let before = serde_json::to_string(&map).unwrap();
    assert!(!before.contains("water"));
    assert!(!serde_json::to_string(&net).unwrap().contains("water"));
    net.water.push(river());
    let options = Options { language: "de".into(), ..Options::default() };
    map.water = place(&net, &g, &map, &options);
    let Geometry::River { points, .. } = &map.water[0].geometry else { unreachable!() };
    octilinear(points);
    for station in &map.stations {
        let [x, y] = station.at;
        assert_eq!(parity(&[[x, y], [x, 20.]], points), matches!(station.id.as_str(), "0" | "1" | "4"));
    }
    let light = svg::render(&map, &svg::Theme::light());
    let dark = svg::render(&map, &svg::Theme::dark());
    for s in [light, dark] {
        assert_eq!(s.matches(">A&amp;B</text>").count(), 1);
        assert!(s.find("id=\"water\"").unwrap() < s.find("id=\"tracks\"").unwrap());
    }
    map.water.clear();
    assert_eq!(before, serde_json::to_string(&map).unwrap());
}

#[test]
fn lake_contains_the_same_station_and_omits_slivers() {
    let (mut net, g, map) = rectangle();
    net.water.push(
        serde_json::from_str(
            r#"{"kind":"area","name":"Lake","rings":[
        [[0.004,-0.004],[0.016,-0.004],[0.016,-0.016],[0.004,-0.016]],
        [[0,0],[0.0001,0],[0.0001,0.0001]],[],[[0,0]]
    ]}"#,
        )
        .unwrap(),
    );
    let features = place(&net, &g, &map, &Options::default());
    let Geometry::Area { rings } = &features[0].geometry else { unreachable!() };
    assert_eq!(rings.len(), 1);
    let ring = &rings[0];
    octilinear(ring);
    assert_eq!(ring.first(), ring.last());
    for station in &map.stations {
        assert_eq!(inside(station.at, ring), station.id == "4");
    }
}

#[test]
fn the_point_limit_counts_duplicates_before_closing_the_ring() {
    let (net, graph, map) = rectangle();
    let frame = Frame::new(&net, &graph, &map).unwrap();
    let [a, b, c] = [[0.004, -0.004], [0.016, -0.004], [0.016, -0.016]];
    let [p, q, r] = [a, b, c].map(|point| frame.project(point).unwrap());
    let mut points = vec![a; 512 - 2];
    points.extend([b, c]);
    assert_eq!(frame.project_line(&points, false).unwrap(), [p, q, r]);
    assert_eq!(frame.project_line(&points, true).unwrap(), [p, q, r, p]);
    assert_eq!(frame.project_line(&[a, b, c, a], true).unwrap(), [p, q, r, p]);

    points.push(c);
    assert!(frame.project_line(&points, false).is_none());
    assert!(frame.project_line(&points, true).is_none());
}

#[test]
fn rivers_below_eight_metres_leave_all_six_drawing_slots_free() {
    let (mut net, graph, map) = rectangle();
    let options = Options::default();
    net.water.push(measured_river(8.0_f64.next_down()));
    assert!(place(&net, &graph, &map, &options).is_empty());

    let river = measured_river(8.);
    for name in ["A", "B", "C", "D", "E", "F", "G"] {
        net.water.push(Water { name: name.into(), ..river.clone() });
    }
    let drawn = place(&net, &graph, &map, &options);
    let names: Vec<_> = drawn.iter().map(|w| w.name.as_str()).collect();
    assert_eq!(names, ["A", "B", "C", "D", "E", "F"]);
    for item in drawn {
        assert!(matches!(item.geometry, Geometry::River { points, width_m: Some(8.) } if points.len() >= 2));
    }
}

#[test]
fn a_lake_with_two_rings_leaves_room_for_four_rivers() {
    let (mut net, graph, map) = rectangle();
    let shore = vec![[-0.005, 0.005], [0.025, 0.005], [0.025, -0.025], [-0.005, -0.025]];
    let island = vec![[0.004, -0.004], [0.016, -0.004], [0.016, -0.016], [0.004, -0.016]];
    net.water.push(Water {
        name: "Lake".into(),
        names: BTreeMap::new(),
        geometry: Geometry::Area { rings: vec![shore, island] },
    });
    net.water.extend(vec![river(); 6]);
    let drawn = place(&net, &graph, &map, &Options::default());
    let (lake, rivers) = drawn.split_first().unwrap();
    assert!(matches!(&lake.geometry, Geometry::Area { rings } if rings.len() == 2));
    assert_eq!(rivers.len(), 4);
    assert!(rivers.iter().all(|w| matches!(w.geometry, Geometry::River { .. })));
}

#[test]
fn filtered_rivers_count_towards_the_first_32_inputs_without_changing_the_map() {
    use crate::model::{Label, MapLine};
    let (mut net, graph, mut map) = rectangle();
    map.lines.push(MapLine { id: "1".into(), color: "#336699".into(), ..MapLine::default() });
    map.labels.push(Label { station: "0".into(), text: vec!["North".into()], at: [0., -0.6], ..Label::default() });
    let options = Options::default();
    let theme = svg::Theme::light();
    let original = serde_json::to_vec(&map).unwrap();
    let drawing = svg::render(&map, &theme);

    let valid = measured_river(8.);
    net.water.push(valid.clone());
    let reference = place(&net, &graph, &map, &options);
    assert_eq!(reference.len(), 1);

    net.water = vec![measured_river(8.0_f64.next_down()); 33];
    net.water[31] = valid;
    map.water = place(&net, &graph, &map, &options);
    assert_eq!(serde_json::to_vec(&map.water).unwrap(), serde_json::to_vec(&reference).unwrap());
    let wet = svg::render(&map, &theme);
    let (before, layer) = wet.split_once(r#"<g id="water""#).unwrap();
    let (_, after) = layer.split_once("</g>").unwrap();
    assert_eq!(format!("{before}{after}"), drawing);
    map.water.clear();
    assert_eq!(serde_json::to_vec(&map).unwrap(), original);

    net.water.swap(31, 32);
    map.water = place(&net, &graph, &map, &options);
    assert!(map.water.is_empty());
    assert_eq!(serde_json::to_vec(&map).unwrap(), original);
    assert_eq!(svg::render(&map, &theme), drawing);
}

#[test]
fn reject_bad_input_and_limit_the_background() {
    let (mut net, g, map) = rectangle();
    for points in
        [vec![], vec![[0., 0.]; 3], vec![[f64::NAN, 0.], [0., 0.]], vec![[1., 91.], [2., 0.]], vec![[1., 1.]; MAX_POINTS + 1]]
    {
        net.water.push(Water { geometry: Geometry::River { points, width_m: None }, ..river() });
    }
    net.water.push(Water {
        geometry: Geometry::River { points: vec![[-0.005, -0.01], [0.025, -0.01]], width_m: Some(3.) },
        ..river()
    });
    assert!(place(&net, &g, &map, &Options::default()).is_empty());
    net.water.extend(vec![river(); LIMIT + 2]);
    assert_eq!(place(&net, &g, &map, &Options::default()).len(), LIMIT);
}

// Express services can span several edges. Follow the service from each
// stop to its next call and compare with the original station chord.
fn check_hops(net: &Network, frame: &Frame<'_>, source: &[Point], path: &[Point]) {
    let graph = frame.graph;
    let ids: BTreeMap<_, _> = net.stations.iter().enumerate().map(|(i, s)| (&s.id, graph.node_of[i])).collect();
    for (line, l) in net.lines.iter().enumerate() {
        let mut adjacent = vec![Vec::new(); graph.nodes.len()];
        for (e, t) in graph.edges.iter().zip(&frame.map.tracks) {
            if e.lines.contains(&line) {
                let [a, b] = e.ends;
                let odd = parity(&t.points, path);
                adjacent[a].push((b, odd));
                adjacent[b].push((a, odd));
            }
        }
        for hop in l.paths.iter().flat_map(|p| p.windows(2)) {
            let a = ids[&hop[0]].unwrap();
            let b = ids[&hop[1]].unwrap();
            let mut seen = vec![None; graph.nodes.len()];
            seen[a] = Some(false);
            let mut queue = std::collections::VecDeque::from([a]);
            while let Some(i) = queue.pop_front() {
                if i == b {
                    break;
                }
                for &(j, odd) in &adjacent[i] {
                    if seen[j].is_none() {
                        seen[j] = Some(seen[i].unwrap() ^ odd);
                        queue.push_back(j);
                    }
                }
            }
            assert_eq!(seen[b], Some(parity(&[graph.nodes[a].at, graph.nodes[b].at], source)), "{} {hop:?}", net.name);
        }
    }
}

fn channels(lines: &[&[Point]]) -> Vec<Vec<Point>> {
    let (mut net, graph, map) = rectangle();
    for line in lines {
        let points = line.iter().map(|&[x, y]| [x * 0.002, -y * 0.002]).collect();
        net.water.push(Water {
            geometry: Geometry::Channel { points, width: Width::Wide, source_index: None, trim: None },
            ..river()
        });
    }
    let result = place(&net, &graph, &map, &Options::default());
    assert_eq!(result.len(), lines.len());
    let frame = Frame::new(&net, &graph, &map).unwrap();
    let mut paths = Vec::new();
    for (input, output) in net.water.iter().zip(result) {
        let Geometry::Channel { points, .. } = output.geometry else { unreachable!() };
        let Geometry::Channel { points: geo, .. } = &input.geometry else { unreachable!() };
        let source = frame.project_line(geo, false).unwrap();
        octilinear(&points);
        for (node, &p) in graph.nodes.iter().zip(&frame.at) {
            let (a, v) = foot(node.at, &source).unwrap();
            let (b, u) = foot(p, &points).unwrap();
            assert!(distance(p, b) > 0.2);
            assert_eq!(cross(v, sub(node.at, a)) > 0., cross(u, sub(p, b)) > 0.);
        }
        for (e, t) in graph.edges.iter().zip(&map.tracks) {
            let geographic = e.ends.map(|n| graph.nodes[n].at);
            let count = |track: &[Point], line: &[Point]| line.windows(2).filter(|w| parity(track, w)).count();
            assert_eq!(count(&geographic, &source), count(&t.points, &points));
        }
        paths.push(points);
    }
    paths
}

#[test]
fn straight_channel_avoids_a_displaced_stop() {
    channels(&[&[[-3., 5.], [13., 5.]]]);
}

#[test]
fn bent_channel_leaves_on_the_adjacent_side() {
    let paths = channels(&[&[[-3., 2.], [7., 2.], [7., 13.]]]);
    assert!(paths[0].len() >= 3);
}

#[test]
fn two_branches_share_a_fork() {
    let paths = channels(&[&[[-2., 4.5], [12., 2.]], &[[-2., 4.5], [12., 8.]]]);
    assert_ne!(paths[0], paths[1]);
}

#[test]
fn island_station_stays_between_channels() {
    channels(&[&[[-2., 5.], [2., 2.], [8., 2.], [12., 5.]], &[[-2., 5.], [2., 8.], [8., 8.], [12., 5.]]]);
}

#[test]
fn one_hop_crosses_the_same_channel_twice() {
    let paths = channels(&[&[[13., 2.], [8., 2.], [8., 7.], [13., 7.]]]);
    let edge = [[10., 0.], [10., 10.]];
    assert_eq!(paths[0].windows(2).filter(|w| parity(&edge, w)).count(), 2);
}

#[test]
fn channel_arcs_are_tangent_and_reject_a_short_return() {
    let line = [[0., 0.], [3., 0.], [3., 3.]];
    let turns = ribbon::bends(&line, 0.5).unwrap();
    assert_eq!(turns[1].enter, [2.5, 0.]);
    assert_eq!(turns[1].exit, [3., 0.5]);
    assert!(ribbon::bends(&[[0., 0.], [3., 0.], [3., 0.7], [1., 0.7]], 0.5).is_none());
}

#[test]
fn shared_river_name_is_printed_once_at_station_scale() {
    let mut map = Map { style: crate::Style::Schematic, ..Default::default() };
    map.labels.push(crate::model::Label { font_scale: Some(1.25), ..Default::default() });
    for (i, name) in ["珠江前航道", "珠江西航道", "珠江黄埔航道分叉", "珠江西航道支叉2", "小河支叉3", "River Thames", "River Lee"]
        .into_iter()
        .enumerate()
    {
        let y = 5. * i as f64;
        map.water.push(Water {
            name: name.into(),
            names: Default::default(),
            geometry: Geometry::Channel {
                points: vec![[0., y], [30., y]],
                width: Width::Wide,
                source_index: Some(i),
                trim: None,
            },
        });
    }
    let layer = render(&map, [40., 6.4, 12., -100., -100., 1300., 1500.], false, str::to_owned, |_, _| true, &mut vec![]);
    assert_eq!(layer.matches(">珠江</text>").count(), 1);
    assert!(layer.contains("font-size=\"18.0000\""));
    assert!(!layer.contains("航道") && !layer.contains("叉"));
    assert!(layer.contains(">River Thames<") && layer.contains(">River Lee<"));
}
