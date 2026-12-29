use super::*;
use crate::{
    graph::{self, Edge, Node},
    model::{Map, Network},
    quality, shape,
};
use std::time::Instant;

fn diff(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}
fn det(a: Point, b: Point) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}
fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

// Parameterise both segments independently of the integer grid search.
fn intersection(a: Point, b: Point, c: Point, d: Point) -> Option<(f64, f64)> {
    let (u, v, w) = (diff(b, a), diff(d, c), diff(c, a));
    let den = det(u, v);
    (den.abs() > 1e-10).then(|| (det(w, v) / den, det(w, u) / den))
}

fn on(p: Point, a: Point, b: Point) -> bool {
    det(diff(p, a), diff(b, a)).abs() < 1e-8 && dot(diff(p, a), diff(p, b)) < 1e-8
}

// Check the public output, including bends and contacts at fractional stops.
fn check(g: &Graph, r: &Routed) {
    check_geometry(g, r, true, true);
}

fn check_geometry(g: &Graph, r: &Routed, integer: bool, shortest: bool) {
    assert_eq!(g.nodes.len(), r.at.len());
    assert_eq!(g.edges.len(), r.paths.len());
    let mut incident = vec![Vec::new(); g.nodes.len()];
    for (i, e) in g.edges.iter().enumerate() {
        let p = &r.paths[i];
        let [a, b] = e.ends;
        assert!(p.len() >= 2 && (!shortest || p.len() <= 3));
        assert_eq!([p[0], p[p.len() - 1]], [r.at[a], r.at[b]]);
        incident[a].push((i, b, p[1]));
        incident[b].push((i, a, p[p.len() - 2]));
        for s in p.windows(2) {
            let [x, y] = diff(s[0], s[1]).map(f64::abs);
            assert!(x.max(y) > 1e-8 && (x < 1e-8 || y < 1e-8 || (x - y).abs() < 1e-8));
            for (v, &q) in r.at.iter().enumerate() {
                assert!(e.ends.contains(&v) || !on(q, s[0], s[1]), "edge {i} touches node {v}");
            }
            for (j, q) in r.paths[..i].iter().enumerate() {
                for t in q.windows(2) {
                    if let Some((u, v)) = intersection(s[0], s[1], t[0], t[1]) {
                        let closed = -1e-8..=1. + 1e-8;
                        if closed.contains(&u) && closed.contains(&v) {
                            assert!(
                                e.ends
                                    .iter()
                                    .any(|&h| g.edges[j].ends.contains(&h) && s.contains(&r.at[h]) && t.contains(&r.at[h])),
                                "edges {i} and {j} meet at {s:?} and {t:?}"
                            );
                        }
                    } else {
                        for v in [s, t] {
                            let w = if v == s { t } else { s };
                            for &q in v {
                                if on(q, w[0], w[1]) {
                                    assert!(
                                        e.ends.iter().any(|&h| g.edges[j].ends.contains(&h) && r.at[h] == q),
                                        "overlap at {i} and {j}"
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
        for turn in p.windows(3) {
            assert!(dot(diff(turn[0], turn[1]), diff(turn[2], turn[1])) <= 1e-8, "sharp path turn");
        }
        if shortest && p.len() == 3 {
            let (u, v) = (diff(p[0], p[1]), diff(p[2], p[1]));
            assert!(det(u, v).abs() > 1e-9 && (dot(u, v) + det(u, v).abs()).abs() < 1e-8);
        }
    }
    for (i, edges) in incident.iter().enumerate() {
        let p = r.at[i];
        assert!(p.iter().all(|x| x.is_finite()) && !r.at[..i].contains(&p));
        if integer && (edges.len() != 2 || g.nodes[i].lines.len() > 1 || g.nodes[i].station.is_none()) {
            assert_eq!(p, p.map(f64::round));
        }
        let ordered = |actual: bool| {
            let mut list: Vec<_> = edges
                .iter()
                .map(|&(e, b, q)| {
                    let [x, y] = if actual { diff(q, p) } else { diff(g.nodes[b].at, g.nodes[i].at) };
                    (e, crate::math::atan2(y, x))
                })
                .collect();
            list.sort_by(|a, b| a.1.total_cmp(&b.1));
            let mut ids: Vec<_> = list.iter().map(|&(e, _)| e).collect();
            if let Some(index) = ids.iter().enumerate().min_by_key(|(_, x)| *x).map(|(index, _)| index) {
                ids.rotate_left(index);
            }
            ids
        };
        assert_eq!(ordered(true), ordered(false), "rotation at {i}");
        for (j, &(a, _, q)) in edges.iter().enumerate() {
            for &(b, _, s) in &edges[..j] {
                let follows = edges.len() == 2
                    || g.edges[a].lines.iter().any(|l| {
                        g.edges[b].lines.contains(l)
                            && edges.iter().filter(|&&(k, _, _)| g.edges[k].lines.contains(l)).count() == 2
                    });
                if follows {
                    assert!(dot(diff(q, p), diff(s, p)) <= 1e-8, "sharp turn at {i}");
                }
            }
        }
    }
}

#[test]
fn bad_inputs() {
    let mut g = Graph::default();
    let options = Options::default();
    assert!(lay_out(&g, &[], &options).is_ok());
    g.nodes.push(Node::default());
    assert!(lay_out(&g, &[], &options).is_err());
    assert!(lay_out(&g, &[[f64::NAN, 0.]], &options).is_err());
    g.edges.push(Edge { ends: [0, usize::MAX], lines: vec![] });
    assert!(lay_out(&g, &[[0., 0.]], &options).is_err());
}
#[test]
fn regular_ring_and_fractional_stops() {
    let mut g = Graph::default();
    let octagon = [[1., 0.], [4., 0.], [5., 1.], [5., 4.], [4., 5.], [1., 5.], [0., 4.], [0., 1.]];
    let mut targets = Vec::new();
    for (i, p) in octagon.iter().enumerate() {
        targets.push(*p);
        targets.push(std::array::from_fn(|k| (p[k] + octagon[(i + 1) % 8][k]) * 0.5));
    }
    for (i, &at) in targets.iter().enumerate() {
        g.nodes.push(Node { at, station: Some(i), lines: vec![0] });
        g.edges.push(Edge { ends: [(i + 1) % targets.len(), i], lines: vec![0] });
    }
    let result = lay_out(&g, &targets, &Options::default()).unwrap();
    check(&g, &result);
    assert_eq!(result.at, targets);
    assert!(result.paths.iter().all(|p| p.len() == 2));
}

#[test]
fn crowded_chain_and_isolates() {
    let mut g = Graph::default();
    for i in 0..12 {
        g.nodes.push(Node { station: Some(i), at: [i as f64, 0.], lines: vec![0] });
        if (1..9).contains(&i) {
            g.edges.push(Edge { ends: [i, i - 1], lines: vec![0] });
        }
    }
    let res = lay_out(&g, &[[0.; 2]; 12], &Options::default()).unwrap();
    check(&g, &res);
    for w in res.at[..9].windows(3) {
        assert!((shape::distance(w[0], w[1]) - shape::distance(w[1], w[2])).abs() < 1e-8);
    }
}
#[test]
fn regular_circle() {
    let mut g = Graph::default();
    for i in 0..24 {
        let a = std::f64::consts::TAU * (i as f64) / 24.;
        g.nodes.push(Node { station: Some(i), at: [4. * crate::math::cos(a), 4. * crate::math::sin(a)], lines: vec![0] });
        g.edges.push(Edge { ends: [i, (i + 1) % 24], lines: vec![0] });
    }
    let targets: Vec<_> = g.nodes.iter().map(|n| n.at).collect();
    let r = lay_out(&g, &targets, &Options::default()).unwrap();
    check(&g, &r);
    for i in 0..12 {
        for k in 0..2 {
            assert!((r.at[i][k] + r.at[i + 12][k] - r.at[0][k] - r.at[12][k]).abs() < 1e-8);
        }
    }
    assert!(r.paths.iter().all(|p| p.len() == 2));
}

#[test]
fn disconnected_lines() {
    let mut g = Graph::default();
    let mut targets = Vec::new();
    for i in 0..400 {
        let line = i / 20;
        let at = [(i % 20) as f64, 4. * line as f64];
        targets.push(at);
        g.nodes.push(Node { at, station: Some(i), lines: vec![line] });
        if i % 20 != 0 {
            g.edges.push(Edge { ends: [i - 1, i], lines: vec![line] });
        }
    }
    let r = lay_out(&g, &targets, &Options::default()).unwrap();
    check(&g, &r);
    assert_eq!(r.at, targets);
}

#[test]
fn dense_grid() {
    let mut g = Graph::default();
    for i in 0..400 {
        let (x, y) = (i % 20, i / 20);
        g.nodes.push(Node { at: [x as f64, y as f64], station: Some(i), lines: vec![x, 20 + y] });
        if x > 0 {
            g.edges.push(Edge { ends: [i - 1, i], lines: vec![20 + y] });
        }
        if y > 0 {
            g.edges.push(Edge { ends: [i - 20, i], lines: vec![x] });
        }
    }
    let targets: Vec<_> = g.nodes.iter().map(|v| v.at).collect();
    let r = lay_out(&g, &targets, &Options::default()).unwrap();
    check(&g, &r);
    assert_eq!(r.at, targets);

    // Leave a small displacement at every junction so the timing
    // includes the search, not just verification of a perfect grid.
    let offset: Vec<_> = targets.iter().map(|&[x, y]| [x + 0.2 * crate::math::cos(y), y + 0.2 * crate::math::sin(x)]).collect();
    let start = Instant::now();
    let r = lay_out(&g, &offset, &Options::default()).unwrap();
    eprintln!("400-node displaced grid {:?}", start.elapsed());
    check(&g, &r);
}

#[test]
fn cut_open_grid() {
    let mut g = Graph::default();
    for v in 0..81 {
        g.nodes.push(Node { at: [(v % 9) as f64, (v / 9) as f64], station: Some(v), lines: vec![] });
        if v % 9 > 0 {
            g.edges.push(Edge { ends: [v, v - 1], lines: vec![v / 9] });
        }
        if v >= 9 {
            g.edges.push(Edge { ends: [v - 9, v], lines: vec![9 + v % 9] });
        }
    }
    let t = vec![[0.; 2]; g.nodes.len()];
    let r = unfold(&g, &rotation(&g, &t).unwrap());
    check_geometry(&g, &r, true, false);
}

#[test]
fn all_ports_in_separate_components() {
    let mut g = Graph::default();
    for i in 0..2 {
        let v = g.nodes.len();
        g.nodes.push(Node { at: [i as f64 * 4., 0.], ..Node::default() });
        for j in 0..8 {
            let angle = j as f64 * std::f64::consts::FRAC_PI_4;
            let at = [g.nodes[v].at[0] + crate::math::cos(angle), crate::math::sin(angle)];
            g.edges.push(Edge { ends: [v, g.nodes.len()], lines: vec![j % 4] });
            g.nodes.push(Node { at, station: Some(g.nodes.len()), ..Node::default() });
        }
    }
    let targets = vec![[0.; 2]; g.nodes.len()];
    let adj = rotation(&g, &targets).unwrap();
    let r = unfold(&g, &adj);
    check_geometry(&g, &r, true, false);
    assert_eq!(r.paths, unfold(&g, &adj).paths);
}

#[test]
fn too_many_tracks_for_eight_directions() {
    let mut g = Graph::default();
    g.nodes.push(Node::default());
    for v in 1..=9 {
        let a = (v as f64) * std::f64::consts::TAU / 9.;
        g.nodes.push(Node { at: [crate::math::cos(a), crate::math::sin(a)], ..Node::default() });
        g.edges.push(Edge { ends: [v, 0], ..Edge::default() });
    }
    let targets: Vec<_> = g.nodes.iter().map(|v| v.at).collect();
    assert!(matches!(lay_out(&g, &targets, &Options::default()), Err(Error::NoLayout)));
}

#[test]
fn crossing_and_reversed_edges() {
    let mut g = Graph::default();
    let targets = [[0., 0.], [-1., 0.], [1., 0.], [0., -1.], [0., 1.]];
    for (i, &at) in targets.iter().enumerate() {
        g.nodes.push(Node { at, station: (i != 0).then_some(i), ..Node::default() });
        if i != 0 {
            g.edges.push(Edge { ends: if i % 2 == 0 { [i, 0] } else { [0, i] }, lines: vec![(i - 1) / 2] });
        }
    }
    let r = lay_out(&g, &[[0., 0.]; 5], &Options::default()).unwrap();
    check(&g, &r);
}

// Follow each service through unmarked crossings before looking up a
// scheduled hop. An express can also pass stations on a local track.
fn sharp_turns(net: &Network, g: &Graph, r: &Routed) -> usize {
    use std::collections::{BTreeMap, VecDeque};
    let index: BTreeMap<_, _> = net.stations.iter().zip(&g.node_of).filter_map(|(s, &n)| Some((&s.id, n?))).collect();
    let mut adj = BTreeMap::new();
    for (e, edge) in g.edges.iter().enumerate() {
        for &v in &edge.ends {
            if g.nodes[v].station.is_none() {
                continue;
            }
            for &line in &edge.lines {
                let (mut w, mut f) = (other(g, e, v), e);
                let mut left = g.edges.len();
                while g.nodes[w].station.is_none() {
                    assert!(left > 0, "cycle without a station");
                    left -= 1;
                    f = g.straight_on(w, f, line).expect("broken crossing");
                    w = other(g, f, w);
                }
                adj.entry((line, v)).or_insert_with(Vec::new).push((w, e));
            }
        }
    }
    let mut sharp = 0;
    for (line, service) in net.lines.iter().enumerate() {
        for path in &service.paths {
            let mut visits: Vec<_> = path.iter().map(|s| index[s]).collect();
            visits.dedup();
            if visits.len() > 2 && visits.first() == visits.last() {
                visits.push(visits[1]);
            }
            for stops in visits.windows(3) {
                let [a, b, c] = [stops[0], stops[1], stops[2]];
                if a == c {
                    continue;
                }
                let next = |goal| {
                    let mut queue = VecDeque::from([(b, None)]);
                    let mut seen = vec![false; g.nodes.len()];
                    seen[b] = true;
                    while let Some((v, first)) = queue.pop_front() {
                        for &(w, e) in &adj[&(line, v)] {
                            let start = first.unwrap_or(e);
                            if w == goal {
                                let p = &r.paths[start];
                                return diff(p[if g.edges[start].ends[0] == b { 1 } else { p.len() - 2 }], r.at[b]);
                            }
                            if !seen[w] && !visits.contains(&w) {
                                seen[w] = true;
                                queue.push_back((w, Some(start)));
                            }
                        }
                    }
                    panic!("missing track on line {line} from {b} to {goal}")
                };
                if dot(next(a), next(c)) > 1e-8 {
                    sharp += 1;
                }
            }
        }
    }
    sharp
}

fn hits_walk(map: &Map, [a, b]: [usize; 2]) -> bool {
    let [p, q] = [a, b].map(|v| map.stations[v].at);
    map.stations.iter().enumerate().any(|(i, s)| i != a && i != b && on(s.at, p, q))
        || map.tracks.iter().any(|track| {
            if track.points.contains(&p) && track.points.contains(&q) {
                return false;
            }
            track.points.windows(2).any(|s| {
                if let Some((t, u)) = intersection(p, q, s[0], s[1]) {
                    (1e-8..1. - 1e-8).contains(&t) && (-1e-8..=1. + 1e-8).contains(&u)
                } else {
                    s.iter().any(|&x| x != p && x != q && on(x, p, q))
                }
            })
        })
}

// With the cyclic order at each junction fixed, a walk between
// stations on different faces has to cross track. Trace both sides
// of each edge, independently of the positions in the finished map.
fn faces(g: &Graph) -> Vec<Vec<usize>> {
    let points: Vec<_> = g.nodes.iter().map(|v| v.at).collect();
    let adj = rotation(g, &points).unwrap();
    let mut seen = std::collections::BTreeSet::new();
    let mut faces = vec![Vec::new(); adj.len()];
    for (start, edges) in adj.iter().enumerate() {
        for &first in edges {
            let id = seen.len();
            let (mut v, mut e) = (start, first);
            while seen.insert((v, e)) {
                faces[v].push(id);
                v = other(g, e, v);
                let row = &adj[v];
                let slot = row.iter().position(|&f| f == e).unwrap();
                e = row[(slot + 1) % row.len()];
            }
        }
    }
    faces
}

#[test]
fn walk_contacts() {
    let walk = [[0, 0], [2, 0]];
    assert!(blocks(walk, Path::new([1, -1], [1, 1], 0, false)));
    assert!(blocks(walk, Path::new([0, 0], [1, 0], 0, false)));
    assert!(!blocks(walk, Path::new([0, 0], [0, 1], 0, false)));
    assert!(!blocks(walk, Path::new([2, 0], [0, 0], 0, false)));
}

#[test]
fn walking_transfers() {
    for name in ["berlin", "chengdu", "guangzhou", "london", "paris", "tokyo", "vienna"] {
        let bytes = match std::fs::read(format!("../../examples/{name}.json")) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            result => result.unwrap(),
        };
        let network: Network = serde_json::from_slice(&bytes).unwrap();
        let g = graph::build(&network).unwrap();
        let options = Options::default();
        let start = Instant::now();
        let map = crate::lay_out(&network, &options).unwrap();
        let elapsed = start.elapsed();
        let report = quality::measure_network(&network, &g, &map);
        let mut sum = 0.;
        let mut max = 0f64;
        let mut min = f64::INFINITY;
        let mut crosses = 0;
        let mut outside = 0;
        assert_eq!(map.links.len(), g.links.len());
        // Compare finished maps, since making room for names moves
        // stations again. Bounds record the remaining long walks too.
        let (baseline, mean_limit, longest, blocked) = match name {
            "berlin" => (16, 0., 0., 0),
            "chengdu" => (89, 1.5, 2., 0),
            "guangzhou" => (90, 0., 0., 0),
            "london" => (166, 2.25, 4.8, 2),
            "paris" => (107, 1.9, 2.5, 0),
            "tokyo" => (118, 1.9, 2.9, 0),
            "vienna" => (8, 0., 0., 0),
            _ => unreachable!(),
        };
        // A terminal fold can introduce one bend after the walking
        // transfer layout has already met its own bend budget.
        assert!(report.bends.saturating_sub(1) * 100 <= baseline * 105, "{name} bends: {}", report.bends);
        let faces = faces(&g);
        for (&[a, b], &[v, w]) in map.links.iter().zip(&g.links) {
            let d = shape::distance(map.stations[a].at, map.stations[b].at);
            let hit = hits_walk(&map, [a, b]);
            assert!(
                !map.stations
                    .iter()
                    .enumerate()
                    .any(|(i, s)| i != a && i != b && on(s.at, map.stations[a].at, map.stations[b].at)),
                "{name}: station on {a}-{b}"
            );
            assert!(!hit || faces[v].iter().all(|id| !faces[w].contains(id)), "{name}: avoidable crossing on {a}-{b}");
            crosses += usize::from(hit);
            outside += usize::from(!(1. - 1e-7..=2. + 1e-7).contains(&d));
            sum += d;
            max = max.max(d);
            min = min.min(d);
            eprintln!("  {name} {a}-{b} {d:.2} hit={hit}");
            assert!(d.is_finite() && d > 0. && d <= longest, "{name} {a}-{b} length {d}");
        }
        if map.links.is_empty() {
            min = 0.;
        }
        let mean = sum / map.links.len().max(1) as f64;
        eprintln!(
            "MAP {name} {} {:.3} {mean:.3}/{max:.3} min{min:.2} out{outside} cross{crosses} {elapsed:.2?} hard{} ring{:.2}",
            report.bends, report.direction_error, report.hard_violations, report.ring_error
        );
        let outside_limit = match name {
            "london" => 18,
            "paris" => 2,
            "chengdu" => 2,
            "tokyo" => 6,
            _ => 0,
        };
        assert!(outside <= outside_limit, "{name}: {outside} walks outside one to two cells");
        assert!(mean <= mean_limit && crosses <= blocked, "{name}: {mean} cells, {crosses} blocked");
        assert_eq!(report.hard_violations, 0, "{name}");
    }
}

#[test]
fn cities() {
    for name in ["tiny", "vienna", "berlin", "chengdu", "guangzhou", "london", "paris", "tokyo"] {
        let path = format!("../../examples/{name}.json");
        let bytes = match std::fs::read(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            result => result.unwrap(),
        };
        let network = crate::canonical_network(serde_json::from_slice(&bytes).unwrap());
        let g = graph::build(&network).unwrap();
        let options = Options::default();
        let targets = shape::plan(&g, &options);
        let start = Instant::now();
        let res = lay_out(&g, &targets, &options);
        let elapsed = start.elapsed();
        let r = res.unwrap_or_else(|_| panic!("{name}: no layout"));
        let rings = circuits(&g);
        let mut checked = 0;
        for ring in rings {
            let n = ring.len();
            if n < 8 {
                continue;
            }
            let mut directions = Vec::new();
            let mut lengths = Vec::new();
            let mut d = 0.;
            for i in 0..n {
                let (a, b) = (ring[i], ring[(i + 1) % n]);
                let e = g.edges.iter().position(|e| e.ends.contains(&a) && e.ends.contains(&b)).unwrap();
                let mut p = r.paths[e].clone();
                if p[0] != r.at[a] {
                    p.reverse();
                }
                for s in p.windows(2) {
                    d += shape::distance(s[0], s[1]);
                    let dir = ((angle(s[0], s[1]) / std::f64::consts::FRAC_PI_4).round() as i32).rem_euclid(8);
                    if directions.last() != Some(&dir) {
                        directions.push(dir);
                    }
                }
                if g.nodes[b].station.is_some() {
                    lengths.push(d);
                    d = 0.;
                }
            }
            lengths[0] += d;
            if directions.first() == directions.last() {
                directions.pop();
            }
            assert_eq!(directions.len(), 8, "{name} ring corners");
            let step = (directions[1] - directions[0]).rem_euclid(8);
            assert!(matches!(step, 1 | 7));
            for i in 0..8 {
                assert_eq!((directions[(i + 1) % 8] - directions[i]).rem_euclid(8), step);
                assert_eq!((directions[(i + 4) % 8] - directions[i]).rem_euclid(8), 4);
            }
            let spread = lengths.iter().copied().fold(0., f64::max) - lengths.iter().copied().fold(f64::INFINITY, f64::min);
            assert!(spread < 1e-8, "{name} uneven ring: {spread}");
            checked += 1;
        }
        if matches!(name, "chengdu" | "guangzhou" | "london" | "tokyo") {
            assert_eq!(checked, 1, "{name}");
        }
        check_geometry(&g, &r, checked == 0, true);
        assert_eq!(sharp_turns(&network, &g, &r), 0, "sharp service turns in {name}");
        let order: Vec<_> = g.edges.iter().map(|e| e.lines.clone()).collect();
        let map = Map::assemble(&network, &g, &r, &order, Vec::new());
        let report = quality::measure_network(&network, &g, &map);
        // The quality check counts the ends of through tracks at
        // skipped stops even when their markers are offset in the SVG.
        let passed = g
            .edges
            .iter()
            .map(|e| {
                e.ends
                    .iter()
                    .filter(|&&v| {
                        let node = &g.nodes[v];
                        node.station.is_some() && e.lines.iter().any(|l| !node.lines.contains(l))
                    })
                    .count()
            })
            .sum::<usize>();
        assert!(report.station_hits <= passed, "{name}");
        assert_eq!(report.hard_violations, report.station_hits, "{name}");
        let limits = match name {
            "vienna" => Some((11, 1.0, 14.7)),
            "berlin" => Some((22, 1.0, 21.5)),
            "chengdu" => Some((113, 1.41, 18.3)),
            "london" => Some((184, 1.41, 22.6)),
            "paris" => Some((128, 1.05, 16.6)),
            "tokyo" => Some((123, 1.24, 17.9)),
            _ => None,
        };
        if let Some((bends, detour, direction)) = limits {
            assert!(
                report.bends <= bends && report.worst_detour <= detour + 1e-8 && report.direction_error <= direction,
                "{name} {report:?}"
            );
        }
        eprintln!(
            "{name} bends={} detour={:.4} direction={:.3} ring={:.2} spacing={:.3} elapsed={elapsed:?}",
            report.bends, report.worst_detour, report.direction_error, report.ring_error, report.spacing
        );
    }
}

#[test]
fn opposite_rays_on_different_lines_do_not_make_a_straight_crossing() {
    let row = Junction { crossing: true, ends: vec![End::default(); 4], ..Junction::default() };
    assert_eq!(row.cost([1, 2, 4, 5, 0, 0, 0, 0], Stage::Detail).faults, 1);
    assert_eq!(row.cost([1, 2, 5, 7, 0, 0, 0, 0], Stage::Detail).faults, 0);
}

#[test]
fn return_loop_at_a_fork_reserves_a_right_angle() {
    let mut g = Graph::default();
    for at in [[0., 0.], [3., 0.], [4., 1.], [3., 2.], [-2., 0.]] {
        g.nodes.push(Node { station: Some(g.nodes.len()), at, lines: vec![0] });
    }
    for ends in [[0, 1], [1, 2], [2, 3], [3, 0], [0, 4]] {
        g.edges.push(Edge { ends, lines: vec![0] });
    }
    let t: Vec<_> = g.nodes.iter().map(|n| n.at).collect();
    let adj = rotation(&g, &t).unwrap();
    let m = Mesh::new(&g, &t, &adj, &[], 1.);
    let row = &m.junctions[0];
    assert_eq!(row.returns[1] & 1, 1);
    let a = lay_out(&g, &t, &Options::default()).unwrap();
    let b = lay_out(&g, &t, &Options::default()).unwrap();
    assert_eq!(a.paths, b.paths);
    assert!(dot(diff(a.paths[0][1], a.at[0]), diff(a.paths[3][a.paths[3].len() - 2], a.at[0])) <= 1e-8);
}

#[test]
fn circular_service_with_two_spurs_is_still_a_ring() {
    let mut g = Graph::default();
    for i in 0..16 {
        let t = i as f64 * std::f64::consts::TAU / 16.;
        g.nodes.push(Node { station: Some(i), at: [crate::math::cos(t), crate::math::sin(t)], lines: vec![0] });
        g.edges.push(Edge { ends: [i, (i + 1) % 16], lines: vec![0] });
    }
    for (i, x) in [(0, 2.), (8, -2.)] {
        g.edges.push(Edge { ends: [i, g.nodes.len()], lines: vec![0] });
        g.nodes.push(Node { station: Some(g.nodes.len()), at: [x, 0.], lines: vec![0] });
    }
    assert_eq!(circuits(&g).iter().map(Vec::len).collect::<Vec<_>>(), [16]);
}
