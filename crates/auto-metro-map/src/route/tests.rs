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
fn short_rings_keep_eight_balanced_sides() {
    for spur in [true, false] {
        let mut g = Graph::default();
        let mut targets = Vec::new();
        for i in 0..8 {
            let (y, x) = crate::math::sin_cos(i as f64 * std::f64::consts::FRAC_PI_4);
            let at = [3. * x, 1.5 * y];
            targets.push(at);
            g.nodes.push(Node { at, station: Some(i), lines: vec![0] });
            g.edges.push(Edge { ends: [i, (i + 1) % 8], lines: vec![0] });
        }
        if spur {
            let at = [5., 0.];
            targets.push(at);
            g.nodes[0].lines.push(1);
            g.nodes.push(Node { at, station: Some(8), lines: vec![1] });
            g.edges.push(Edge { ends: [0, 8], lines: vec![1] });
        }
        let r = lay_out(&g, &targets, &Options::default()).unwrap();
        check_geometry(&g, &r, false, true);
        let mut sides = [0.; 8];
        for path in &r.paths[..8] {
            for &[a, b] in path.array_windows() {
                let heading = (angle(a, b) / std::f64::consts::FRAC_PI_4).round() as i32;
                sides[heading.rem_euclid(8) as usize] += shape::distance(a, b);
            }
        }
        let longest = sides.into_iter().fold(0., f64::max);
        let shortest = sides.into_iter().fold(f64::INFINITY, f64::min);
        assert!(longest < 2. * shortest, "spur={spur}, {sides:?}");
    }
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
fn parallel_diagonals_keep_a_cell_normal_to_the_track() {
    let points = [[0., 0.], [1., 1.], [2., 2.], [0., 1.], [1., 2.], [2., 3.]];
    let mut g = station_graph(&points, []);
    add_line(&mut g, 0, &[0, 1, 2]);
    add_line(&mut g, 1, &[3, 4, 5]);
    let routed = lay_out(&g, &points, &Options::default()).unwrap();
    check(&g, &routed);
    assert!(routed.paths.iter().all(|p| p.len() == 2));
    let offsets = routed.at.iter().map(|[x, y]| (y - x) / SQRT_2).collect::<Vec<_>>();
    for line in offsets.as_chunks::<3>().0 {
        assert!(line.iter().all(|&d| (d - line[0]).abs() < 1e-8));
    }
    assert!((offsets[3] - offsets[0]).abs() >= 1., "{offsets:?}");
}

#[test]
fn parallel_tracks_open_after_spacing_without_changing_bearings() {
    let points = [[0., 0.], [2., 0.], [1., 0.75], [1., 2.], [3., 0.75]];
    let mut g = station_graph(&points, []);
    add_line(&mut g, 0, &[0, 1]);
    add_line(&mut g, 1, &[4, 2, 3]);
    let r = Routed { at: points.to_vec(), paths: g.edges.iter().map(|e| e.ends.map(|v| points[v]).to_vec()).collect() };
    let open = repair_folds(&g, &r, false, false).expect("overlapping projections require a full cell");
    check_geometry(&g, &open, false, true);
    assert!(open.at[2][1] - open.at[0][1] >= 1.);
    assert_eq!(open.at[2][0], open.at[3][0]);
    assert!(repair_folds(&g, &open, false, false).is_none());

    // Moving these same tracks would lengthen an already long transfer.
    g.links.push([0, 4]);
    assert!(repair_folds(&g, &r, false, false).is_none());
}

#[test]
fn parallel_clearance_needs_both_a_gap_and_a_shared_interval() {
    let run = [[0., 0.], [2., 0.]];
    for other in [[[2., 0.5], [3., 0.5]], [[1., 0.], [3., 0.]], [[1., 1.], [3., 1.]], [[1., 0.5], [2., -0.5]]] {
        assert_eq!(parallel_gap(run, other), None);
    }
    assert_eq!(parallel_gap(run, [[3., -0.5], [1., -0.5]]), Some(([0., 1.], -0.5)));
}

#[test]
fn oblique_crossing_keeps_clear_of_the_preceding_station() {
    let points = [[0., -2.], [0., -0.8], [0., 2.], [2., -2.], [-2., 2.], [0., 0.]];
    let mut g = station_graph(&points, []);
    add_line(&mut g, 0, &[0, 1, 5, 2]);
    add_line(&mut g, 1, &[3, 5, 4]);
    g.nodes[5].station = None;
    let r = Routed { at: points.to_vec(), paths: g.edges.iter().map(|e| e.ends.map(|v| points[v]).to_vec()).collect() };
    let open = repair_folds(&g, &r, false, false).expect("diagonal approaches the station before the crossing");
    check_geometry(&g, &open, false, true);
    assert!((open.at[5][1] - open.at[1][1]) / SQRT_2 >= 1.);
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

fn reversed_edges(g: &Graph) -> Graph {
    let mut reversed = g.clone();
    for edge in &mut reversed.edges {
        edge.ends.reverse();
    }
    reversed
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
    for graph in [&g, &reversed_edges(&g)] {
        assert!(matches!(rotation(graph, &targets), Err(Error::NoLayout)));
    }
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

fn station_graph(points: &[Point], tracks: impl IntoIterator<Item = [usize; 2]>) -> Graph {
    Graph {
        nodes: points.iter().enumerate().map(|(i, &at)| Node { at, station: Some(i), ..Node::default() }).collect(),
        edges: tracks.into_iter().map(|ends| Edge { ends, ..Edge::default() }).collect(),
        ..Graph::default()
    }
}

fn add_line(g: &mut Graph, line: usize, stops: &[usize]) {
    for &v in stops {
        g.nodes[v].lines.push(line);
    }
    for pair in stops.windows(2) {
        g.edges.push(Edge { ends: [pair[0], pair[1]], lines: vec![line] });
    }
}

#[test]
fn shared_stops_stay_on_one_axis_through_an_offset() {
    // Moving a single stop only trades one turn for another. Both
    // services can share a straight run if the approaches move together.
    let points = [[0., 0.], [1., 0.], [2., 0.], [3., 1.], [4., 1.], [5., 1.]];
    let mut g = station_graph(&points, []);
    add_line(&mut g, 0, &[0, 1, 2, 3, 4, 5]);
    for node in &mut g.nodes {
        node.lines.push(1);
    }
    for edge in &mut g.edges {
        edge.lines.push(1);
    }
    for graph in [&g, &reversed_edges(&g)] {
        let routed = lay_out(graph, &points, &Options::default()).unwrap();
        check(graph, &routed);
        assert!(routed.paths.iter().all(|p| p.len() == 2));
        assert!(routed.at.iter().all(|p| p[1] == routed.at[0][1]), "{:?}", routed.at);
    }
}

fn station_fold(blocked: bool) -> (Graph, Map) {
    let mut g = station_graph(&[[0., 0.], [2., 0.], [5.5, 0.5]], []);
    add_line(&mut g, 0, &[0, 1, 2]);
    if blocked {
        g.nodes.push(Node { at: [4., 0.], station: Some(3), ..Node::default() });
        add_line(&mut g, 1, &[1, 3]);
    }
    // Store the folded track backwards. Its short diagonal ends at stop 1.
    g.edges[1].ends.reverse();
    let tracks = g
        .edges
        .iter()
        .map(|e| crate::model::Track { points: e.ends.map(|v| g.nodes[v].at).to_vec(), lines: e.lines.clone() })
        .collect();
    let mut map = Map { tracks, ..Map::default() };
    map.tracks[1].points.insert(1, [2.5, 0.5]);
    (g, map)
}

#[test]
fn station_fold_merges_a_short_return_into_the_through_track() {
    let (g, map) = station_fold(false);
    let r = open_folds(&g, &map, false).expect("straighten the short diagonal at the stop");
    check_geometry(&g, &r, false, true);
    assert_eq!(r.paths[1].len(), 2);
    assert!((r.at[0][1] - r.at[2][1]).abs() < 1e-8);
}

#[test]
fn station_fold_keeps_a_straight_service_on_a_shared_approach() {
    let (mut g, mut map) = station_fold(false);
    // Merging the short diagonal would straighten line 0 but put
    // the bend back at the interchange for line 1.
    g.nodes.push(Node { at: [0., -2.], station: Some(3), ..Node::default() });
    add_line(&mut g, 1, &[3, 1]);
    g.nodes[2].lines.push(1);
    g.edges[1].lines.push(1);
    map.tracks[1].lines.push(1);
    map.tracks.push(crate::model::Track { points: vec![g.nodes[3].at, g.nodes[1].at], lines: vec![1] });
    let r = open_folds(&g, &map, false).expect("open the shared diagonal");
    check_geometry(&g, &r, false, true);
    assert_eq!(r.paths[1].len(), 3);
    let incoming = diff(r.at[1], r.at[3]);
    let outgoing = diff(r.paths[1][1], r.at[1]);
    assert!(det(incoming, outgoing).abs() < 1e-8 && dot(incoming, outgoing) > 0.);
}

#[test]
fn station_fold_opens_to_one_pitch_when_the_straight_port_is_taken() {
    let (g, map) = station_fold(true);
    let r = open_folds(&g, &map, false).expect("open the diagonal without overlapping the other line");
    check_geometry(&g, &r, false, true);
    assert_eq!(r.paths[1].len(), 3);
    assert!(shape::distance(r.at[1], r.paths[1][1]) >= 2.);
}

#[test]
fn station_fold_slides_a_short_arm_without_stretching_the_hop() {
    let (g, mut map) = station_fold(false);
    // A horizontal arrival continues straight for a quarter cell.
    map.tracks[1].points = vec![[3.25, 1.], [2.25, 0.], [2., 0.]];
    let r = open_folds(&g, &map, false).expect("slide the corner");
    check_geometry(&g, &r, false, true);
    let path = &r.paths[1];
    assert_eq!(path.len(), 3);
    let lengths: Vec<_> = path.array_windows().map(|&[a, b]| shape::distance(a, b)).collect();
    assert!(lengths.iter().all(|&d| d >= 0.5));
    assert!((lengths.iter().sum::<f64>() - (SQRT_2 + 0.25)).abs() < 1e-8);
}

#[test]
fn station_fold_leaves_long_turns_and_compaction_ports_alone() {
    let (g, mut map) = station_fold(false);
    assert!(open_folds(&g, &map, true).is_none());
    map.tracks[1].points = vec![[6., 3.], [5., 3.], [2., 0.]];
    assert!(open_folds(&g, &map, false).is_none());
}

#[test]
fn station_fold_counts_a_hop_through_a_crossing_once() {
    let mut g = station_graph(&[[-2., 0.], [0., 0.], [2.5, 0.5], [0.5, -1.], [0.5, 2.], [0.5, 0.5]], []);
    g.nodes[5].station = None;
    add_line(&mut g, 0, &[0, 1, 5, 2]);
    add_line(&mut g, 1, &[3, 5, 4]);
    let tracks = g
        .edges
        .iter()
        .map(|e| crate::model::Track { points: e.ends.map(|v| g.nodes[v].at).to_vec(), lines: e.lines.clone() })
        .collect();
    let r = open_folds(&g, &Map { tracks, ..Map::default() }, false).expect("keep the crossing and open the approach");
    check_geometry(&g, &r, false, true);
    // The three hops measure 2, 2 + sqrt(2)/2 and 3 cells.
    assert!(shape::distance(r.at[1], r.at[5]) >= 2. + SQRT_2 / 2.);
}

#[test]
fn station_fold_opens_a_whole_hop_if_another_line_occupies_the_exit() {
    let at = vec![[0., 0.], [2., 0.], [3., 1.], [5., 1.], [4., 0.]];
    let mut g = station_graph(&at, []);
    add_line(&mut g, 0, &[0, 1, 2, 3]);
    add_line(&mut g, 1, &[1, 4]);
    g.edges[1].ends.reverse();
    let paths = g.edges.iter().map(|edge| edge.ends.map(|v| at[v]).to_vec()).collect();
    let mut result = None;
    final_turns(&g, &Routed { at, paths }, |fixed| {
        result = Some(fixed.clone());
        true
    });
    let r = result.expect("separate the turns without rotating into the occupied exit");
    check_geometry(&g, &r, false, true);
    assert!(shape::distance(r.at[1], r.at[2]) >= 2.);
    assert!((r.at[1][1] - r.at[4][1]).abs() < 1e-8);
    assert!(r.at[2][1] > r.at[1][1]);
}

#[test]
fn station_fold_keeps_an_isolated_corner_inside_an_ordinary_chain() {
    let mut g = station_graph(&[[-2., 0.], [-1., 0.], [0., 0.], [1.25, 1.], [2.25, 2.], [3.25, 3.]], []);
    add_line(&mut g, 0, &[0, 1, 2, 3, 4, 5]);
    let mut tracks: Vec<_> = g
        .edges
        .iter()
        .map(|e| crate::model::Track { points: e.ends.map(|v| g.nodes[v].at).to_vec(), lines: e.lines.clone() })
        .collect();
    tracks[2].points.insert(1, [0.25, 0.]);
    assert!(open_folds(&g, &Map { tracks, ..Map::default() }, false).is_none());
}

fn assert_chains(g: &Graph, expected: &[&[usize]]) -> Mesh {
    let targets: Vec<_> = g.nodes.iter().map(|v| v.at).collect();
    let adj = rotation(g, &targets).unwrap();
    let mesh = Mesh::new(g, &targets, &adj, &[], 1.);
    let mut uses = vec![0; g.edges.len()];
    assert_eq!(mesh.chains.len(), expected.len());
    for chain in &mesh.chains {
        assert!(!chain.edges.is_empty());
        assert_eq!(chain.nodes.len(), chain.edges.len() + 1);
        for (&e, pair) in chain.edges.iter().zip(chain.nodes.windows(2)) {
            let [a, b] = g.edges[e].ends;
            assert!(pair == [a, b] || pair == [b, a], "edge {e} ({a}, {b}) at {pair:?}");
            uses[e] += 1;
        }
        assert!(
            expected.iter().any(|&nodes| chain.nodes == nodes || chain.nodes.iter().eq(nodes.iter().rev())),
            "unexpected chain {:?}",
            chain.nodes
        );
    }
    assert_eq!(uses, vec![1; g.edges.len()]);
    mesh
}

#[test]
fn long_approach_does_not_reverse_the_stops_after_a_turn() {
    let points = [[0., 0.], [8., 0.], [7.5, 1.], [7., 2.]];
    let mut g = station_graph(&points, []);
    add_line(&mut g, 0, &[0, 1, 2, 3]);
    for graph in [&g, &reversed_edges(&g)] {
        let routed = lay_out(graph, &points, &Options::default()).unwrap();
        check(graph, &routed);
        for (real, drawn) in points.windows(2).zip(routed.at.windows(2)) {
            let a = diff(real[1], real[0]);
            let b = diff(drawn[1], drawn[0]);
            assert!(dot(a, b) >= det(a, b).abs(), "more than one octant off: {a:?} vs {b:?}");
        }
    }
}

#[test]
fn pivot_only_the_free_tail_of_a_contracted_line() {
    let geo = [[0., 0.], [8., 0.], [8., 1.], [8., 2.]];
    let mut g = station_graph(&geo, []);
    add_line(&mut g, 0, &[0, 1, 2, 3]);
    let targets = [[0., 0.], [1., 0.], [2., 0.], [3., 0.]];
    let routed = lay_out(&g, &targets, &Options::default()).unwrap();
    check(&g, &routed);
    assert_eq!(routed.at, [[0., 0.], [1., 0.], [1., 1.], [1., 2.]]);

    // A walking connection at either end ties the line to its neighbours.
    g.links.push([0, 3]);
    let adj = rotation(&g, &targets).unwrap();
    let mesh = Mesh::new(&g, &targets, &adj, &[], 1.);
    let drawing = Drawing::new(&mesh, 1.);
    let mut linked = drawing.expand(&g);
    drawing.pivot_tail(&g, &mut linked);
    assert_eq!(linked.at, targets);
}

#[test]
fn straighten_a_transfer_after_a_long_diagonal_approach() {
    // The next interchange is one column off the diagonal. Moving it
    // together with its terminal arm keeps the second line straight.
    let targets =
        [[-4., -4.], [-3., -3.], [-2., -2.], [-1., -1.], [0., 0.], [0., 1.], [-1., 0.], [0., 2.], [0., 3.], [0., 4.], [-5., -4.]];
    let mut g = station_graph(&targets, []);
    add_line(&mut g, 0, &[0, 1, 2, 3, 4, 5]);
    add_line(&mut g, 1, &[4, 6]);
    add_line(&mut g, 2, &[5, 7, 8, 9]);
    add_line(&mut g, 3, &[10, 0]);
    let adj = rotation(&g, &targets).unwrap();
    let mesh = Mesh::new(&g, &targets, &adj, &[], 1.);
    let mut drawing = Drawing::new(&mesh, 1.);
    drawing.stage = Stage::Detail;
    drawing.refine(&g);
    let routed = drawing.expand(&g);
    check(&g, &routed);
    let incoming = diff(routed.at[4], routed.at[3]);
    let outgoing = diff(routed.at[5], routed.at[4]);
    assert!(det(incoming, outgoing).abs() < 1e-8 && dot(incoming, outgoing) > 0., "{:?}", routed.at);
    assert!(routed.paths.iter().all(|path| path.len() == 2));
}

#[test]
fn separate_two_adjacent_parallel_runs() {
    let targets = [[0., 0.], [2., 0.], [0., 1.], [2., 1.]];
    let mut g = station_graph(&targets, []);
    add_line(&mut g, 0, &[0, 1]);
    add_line(&mut g, 1, &[2, 3]);
    let adj = rotation(&g, &targets).unwrap();
    let mesh = Mesh::new(&g, &targets, &adj, &[], 1.);
    let mut drawing = Drawing::new(&mesh, 1.);
    drawing.stage = Stage::Detail;
    drawing.refine(&g);
    let routed = drawing.expand(&g);
    check(&g, &routed);
    for [a, b] in [[0, 1], [2, 3]] {
        assert_eq!(routed.at[a][1], routed.at[b][1]);
    }
    assert!((routed.at[0][1] - routed.at[2][1]).abs() > 1.);
}

#[test]
fn mesh_walk_keeps_both_stops_on_a_single_line() {
    let points: [_; 9] = std::array::from_fn(|i| [i as f64, 0.]);
    let stops = [0, 1, 2, 3, 4, 5, 6, 7, 8];
    let mut g = station_graph(&points, []);
    add_line(&mut g, 0, &stops);
    assert_chains(&g, &[&stops]);

    g.links.push([2, 6]);
    let split: &[&[usize]] = &[&[0, 1, 2], &[2, 3, 4, 5, 6], &[6, 7, 8]];
    let mesh = assert_chains(&g, split);
    assert_eq!(mesh.walks, [[2, 6]]);
    assert_eq!(mesh.walk_degree, [0, 0, 1, 0, 0, 0, 1, 0, 0]);
    for v in [2, 6] {
        assert!(mesh.active.contains(&v));
        assert_eq!(mesh.junctions[v].ends.len(), 2);
    }

    let n = g.nodes.len();
    g.links.extend([[1, 1], [n, 3], [5, n]]);
    assert_eq!(walks(&g).collect::<Vec<_>>(), [[2, 6]]);
    assert_chains(&g, split);
    g.links.remove(0);
    let mesh = assert_chains(&g, &[&stops]);
    assert!(mesh.walks.is_empty());
    assert_eq!(mesh.walk_degree, [0; 9]);
}

#[test]
fn mesh_keeps_non_stations_and_line_changes_at_degree_two() {
    let points: [_; 7] = std::array::from_fn(|i| [i as f64, 0.]);
    let mut g = station_graph(&points, []);
    add_line(&mut g, 0, &[0, 1, 2, 3, 4]);
    add_line(&mut g, 1, &[4, 5, 6]);
    g.nodes[2].station = None;
    g.nodes[2].lines.clear();
    assert_chains(&g, &[&[0, 1, 2], &[2, 3, 4], &[4, 5, 6]]);
}

#[test]
fn mesh_splits_and_expands_parallel_branches_in_both_directions() {
    // Two lines meet only at 0 and 4. Their midpoints are two and three hops away.
    let points = [[0., 0.], [1.5, -1.5], [3., -3.], [4.5, -1.5], [6., 0.], [5., 1.], [4., 2.], [3., 3.], [2., 2.], [1., 1.]];
    let mut g = station_graph(&points, []);
    add_line(&mut g, 0, &[0, 1, 2, 3, 4]);
    add_line(&mut g, 1, &[4, 5, 6, 7, 8, 9, 0]);
    let mut expected: Vec<&[usize]> = vec![&[0, 1, 2], &[2, 3, 4], &[4, 5, 6, 7], &[7, 8, 9, 0]];
    for graph in [&g, &reversed_edges(&g)] {
        let mesh = assert_chains(graph, &expected);
        let routed = Drawing::new(&mesh, 1.).expand(graph);
        check(graph, &routed);
        assert_eq!(routed.at, points);
    }

    // A direct track between the same stations has no interior stop to split at.
    add_line(&mut g, 2, &[0, 4]);
    expected.push(&[0, 4]);
    assert_chains(&g, &expected);
}

#[test]
fn mesh_rounds_cuts_on_a_return_loop_with_ten_edges() {
    let points = [[0., 0.], [1., 0.], [2., 0.], [3., 0.], [3., 1.], [3., 2.], [2., 2.], [1., 2.], [0., 2.], [0., 1.], [-1., 0.]];
    let g = station_graph(&points, (0..10).map(|i| [i, (i + 1) % 10]).chain([[0, 10]]));
    assert_chains(&g, &[&[0, 1], &[1, 2, 3], &[3, 4], &[4, 5], &[5, 6], &[6, 7, 8], &[8, 9], &[9, 0], &[0, 10]]);
}

fn assert_rotation(g: &Graph, targets: &[Point], expected: &[&[usize]]) {
    for graph in [g, &reversed_edges(g)] {
        let adj = rotation(graph, targets).unwrap();
        assert_eq!(adj.len(), expected.len());
        for (v, row) in adj.iter().enumerate() {
            let neighbors: Vec<_> = row
                .iter()
                .map(|&e| {
                    let ends = graph.edges[e].ends;
                    assert!(ends.contains(&v));
                    ends[usize::from(ends[0] == v)]
                })
                .collect();
            assert_eq!(neighbors, expected[v], "rotation at {v}");
        }
    }
}

fn face_count(incident: &[Vec<usize>]) -> usize {
    incident.iter().flatten().collect::<std::collections::BTreeSet<_>>().len()
}

#[test]
fn rotation_counts_faces_for_two_rings_a_tree_and_isolates() {
    let points = [
        [-2., 0.],
        // Triangle (1..4)
        [0., 0.],
        [2., 0.],
        [0., 2.],
        // Square (4..8)
        [4., 0.],
        [6., 0.],
        [6., 2.],
        [4., 2.],
        // Tree (8..12)
        [10., 1.],
        [9., 0.],
        [11., 0.],
        [10., 2.],
        [12., 0.],
    ];
    let tracks = [[3, 1], [2, 3], [1, 2], [4, 7], [5, 4], [7, 6], [6, 5], [11, 8], [8, 9], [10, 8]];
    let g = station_graph(&points, tracks);
    assert_rotation(
        &g,
        &points,
        &[&[], &[2, 3], &[3, 1], &[1, 2], &[5, 7], &[6, 4], &[5, 7], &[4, 6], &[9, 10, 11], &[8], &[8], &[8], &[]],
    );

    // Each ring has its own outer boundary. Both sides of every tree edge share one face.
    let incident = faces(&g);
    assert!(incident[0].is_empty() && incident[12].is_empty());
    assert_eq!(face_count(&incident[1..4]), 2);
    assert_eq!(face_count(&incident[4..8]), 2);
    assert_eq!(face_count(&incident[8..12]), 1);
    assert_eq!(face_count(&incident), 5);
    assert_eq!(incident.iter().map(Vec::len).sum::<usize>(), 2 * tracks.len());
}

#[test]
fn rotation_requires_an_explicit_crossing_in_k33() {
    // K3,3 with parts {0, 2, 4} and {1, 3, 5}. Only 0-5 and 1-4 cross, at (-2, -2).
    let points = [[-6., 0.], [0., -6.], [6., 0.], [0., 6.], [-3., 0.], [0., -3.], [-2., -2.]];
    let common = [[0, 1], [1, 2], [2, 3], [3, 0], [3, 4], [4, 5], [5, 2]];
    // Counting two isolated stations as vertices would mask the two missing faces.
    let with_isolates = [&points[..6], &[[8., 0.], [9., 0.]]].concat();
    for stations in [&points[..6], &with_isolates] {
        let unsplit = station_graph(stations, common.into_iter().chain([[0, 5], [1, 4]]));
        for graph in [&unsplit, &reversed_edges(&unsplit)] {
            assert!(matches!(rotation(graph, stations), Err(Error::NoLayout)));
        }
    }

    let mut split = station_graph(&points, common.into_iter().chain([[0, 6], [6, 5], [1, 6], [6, 4]]));
    split.nodes[6].station = None;
    assert_rotation(&split, &points, &[&[1, 6, 3], &[2, 6, 0], &[5, 1, 3], &[0, 4, 2], &[6, 5, 3], &[2, 4, 6], &[1, 5, 4, 0]]);
    assert_eq!(face_count(&faces(&split)), 6);
}

#[test]
fn rotation_uses_target_angles_only_for_tied_bearings() {
    let points = [[1., 1.], [2., 1.], [3., 1.], [4., 1.], [1., 0.], [1., 2.]];
    let g = station_graph(&points, [[0, 1], [5, 0], [0, 2], [4, 0], [3, 0]]);
    // Only 1, 2 and 3 lie on the same ray. The other targets deliberately disagree with geography.
    let mut targets = [[10., 10.], [11., 11.], [11., 9.], [11., 10.], [9., 10.], [9., 9.]];
    assert_rotation(&g, &targets, &[&[4, 2, 3, 1, 5], &[0], &[0], &[0], &[0], &[0]]);
    targets.swap(1, 2);
    assert_rotation(&g, &targets, &[&[4, 1, 3, 2, 5], &[0], &[0], &[0], &[0], &[0]]);
}

// Solve a + t(b - a) = c + s(d - c) using integer numerators for t and s.
// Both segments are nonempty, and the small grid keeps all products in range.
fn grid_segments_meet([a, b]: [Cell; 2], [c, d]: [Cell; 2]) -> bool {
    let vector = |p: Cell, q: Cell| [i64::from(q[0]) - i64::from(p[0]), i64::from(q[1]) - i64::from(p[1])];
    let det = |[x, y]: [i64; 2], [u, v]: [i64; 2]| x * v - y * u;
    let (u, v, w) = (vector(a, b), vector(c, d), vector(a, c));
    let den = det(u, v);
    if den != 0 {
        let closed = den.min(0)..=den.max(0);
        return closed.contains(&det(w, v)) && closed.contains(&det(w, u));
    }

    // Parallel segments must lie on the same line and overlap along it.
    let project = |[x, y]: [i64; 2]| x * u[0] + y * u[1];
    let (start, end) = (project(w), project(vector(a, d)));
    det(w, u) == 0 && start.min(end) <= project(u) && start.max(end) >= 0
}

fn grid_runs(path: Path) -> impl Iterator<Item = [Cell; 2]> {
    let [a, b] = path.ends;
    [[a, path.bend], [path.bend, b]].into_iter().filter(|[p, q]| p != q)
}

// In either orientation, ends[side] is the original departure point.
fn grid_track(a: Cell, b: Cell, diagonal_first: bool) -> [Path; 2] {
    [0, 1].map(|side| Path::new(a, b, side, diagonal_first))
}

fn assert_grid_hits(left: [Path; 2], right: [Path; 2], expected: bool) {
    for a in left {
        for b in right {
            assert_eq!(a.hits(b), expected, "{a:?} vs {b:?}");
            assert_eq!(b.hits(a), expected, "{b:?} vs {a:?}");
        }
    }
}

fn assert_grid_beyond(left: [Path; 2], right: [Path; 2], expected: bool) {
    for (i, a) in left.into_iter().enumerate() {
        for (j, b) in right.into_iter().enumerate() {
            assert_eq!(a.beyond(i, b, j), expected, "{a:?} from {i} vs {b:?} from {j}");
            assert_eq!(b.beyond(j, a, i), expected, "{b:?} from {j} vs {a:?} from {i}");
        }
    }
}

#[test]
fn route_grid_contacts_match_integer_segments() {
    let cells: Vec<_> = (-1..=1).flat_map(|x| (-1..=1).map(move |y| [x, y])).collect();
    let mut tracks = Vec::new();
    for &a in &cells {
        for &b in &cells {
            if a != b {
                let track = grid_track(a, b, true);
                tracks.push(track);
                if track[0].bend != b {
                    tracks.push(grid_track(a, b, false));
                }
            }
        }
    }

    for (index, &left) in tracks.iter().enumerate() {
        for &right in &tracks[index..] {
            let mut hit = false;
            let mut later = false;
            for (i, ab) in grid_runs(left[0]).enumerate() {
                for (j, cd) in grid_runs(right[0]).enumerate() {
                    if grid_segments_meet(ab, cd) {
                        hit = true;
                        // At a shared start only the first pair of runs is exempt.
                        later |= i != 0 || j != 0;
                    }
                }
            }
            assert_grid_hits(left, right, hit);
            // All ordered endpoints are enumerated, so every shared end occurs as a start.
            if left[0].ends[0] == right[0].ends[0] {
                assert_grid_beyond(left, right, later);
            }
        }
    }
}

#[test]
fn route_grid_half_cell_crossing_overlap_and_one_cell_gap() {
    assert_grid_hits(grid_track([0, 0], [1, 1], true), grid_track([0, 1], [1, 0], true), true);
    let line = grid_track([0, 0], [3, 0], false);
    assert_grid_hits(line, grid_track([1, 0], [4, 0], false), true);
    assert_grid_hits(line, grid_track([0, 1], [3, 1], false), false);
    assert_grid_hits(line, grid_track([4, 0], [5, 0], false), false);
}

#[test]
fn route_grid_shared_start_and_later_touch() {
    let line = grid_track([0, 0], [0, 2], false);
    let across = grid_track([0, 0], [2, 0], false);
    assert_grid_hits(line, across, true);
    assert_grid_beyond(line, across, false);
    assert_grid_beyond(line, grid_track([0, 0], [0, 3], false), false);
    // The second run begins exactly at the end of the straight track.
    assert_grid_beyond(line, grid_track([0, 0], [1, 3], false), true);
}

#[test]
fn route_grid_adjacent_departures_cross_after_both_bends() {
    // The tracks leave at 45 degrees, then cross at (3, 1) inside both final runs.
    let a = grid_track([0, 0], [4, 1], true);
    let b = grid_track([0, 0], [4, 2], false);
    assert_grid_beyond(a, b, true);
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
        let options = Options { fold_tails: false, ..Options::default() };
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
fn two_termini_do_not_pay_for_a_through_turn() {
    let points = [[0., 0.], [1., 0.], [0., 1.]];
    let mut g = station_graph(&points, []);
    add_line(&mut g, 0, &[1, 0]);
    add_line(&mut g, 1, &[0, 2]);
    let adj = rotation(&g, &points).unwrap();
    let mesh = Mesh::new(&g, &points, &adj, &[], 1.);
    let row = &mesh.junctions[0];
    let right_angle = row.placement_cost(row.preferred, Stage::Detail, false);
    assert!(row.cost(row.preferred, Stage::Detail).score() > right_angle.score());
    assert_eq!(right_angle.faults, 0);
    assert_eq!(right_angle.score(), 0.);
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

fn embedded_loop(n: usize, stretch: f64) -> (Graph, Vec<Point>) {
    let mut g = Graph::default();
    for i in 0..n {
        let (y, x) = crate::math::sin_cos(i as f64 * std::f64::consts::TAU / n as f64);
        g.nodes.push(Node { at: [stretch * x, 4. * y], station: Some(i), lines: vec![0] });
        g.edges.push(Edge { ends: [i, (i + 1) % n], lines: vec![0] });
    }
    // A radial line leaves the loop and continues into the suburbs.
    g.nodes[0].lines.push(1);
    for i in n..100 {
        g.nodes.push(Node { at: [stretch + (i - n + 1) as f64, 0.], station: Some(i), lines: vec![1] });
        g.edges.push(Edge { ends: [if i == n { 0 } else { i - 1 }, i], lines: vec![1] });
    }
    g.node_of = (0..g.nodes.len()).map(Some).collect();
    let targets = g.nodes.iter().map(|node| node.at).collect();
    (g, targets)
}

#[test]
fn large_network_return_loops_use_corners_between_stops() {
    for n in 4..8 {
        let (g, targets) = embedded_loop(n, 2.);
        let r = lay_out(&g, &targets, &Options::default()).unwrap();
        check_geometry(&g, &r, false, true);
        let mut sides = [0.; 8];
        for path in &r.paths[..n] {
            for &[a, b] in path.array_windows() {
                let d = (angle(a, b) / std::f64::consts::FRAC_PI_4).round() as i32;
                sides[d.rem_euclid(8) as usize] += shape::distance(a, b);
            }
        }
        for i in 0..4 {
            assert!(sides[i] > 0. && (sides[i] - sides[i + 4]).abs() < 1e-8, "{n} stops: {sides:?}");
        }
    }
}

#[test]
fn large_network_corners_favour_ordinary_stops() {
    let (mut g, targets) = embedded_loop(16, 7.);
    let ring: Vec<_> = (0..16).collect();
    for i in (1..16).step_by(2) {
        g.nodes[i].lines.push(2);
    }
    let adj = rotation(&g, &targets).unwrap();
    let mut p = targets.clone();
    let mut pins = vec![None; g.edges.len()];
    assert!(fit_ring(&g, &adj, &ring, &mut p, 2.5, &mut pins, RingFrame::single()));
    for i in (1..16).step_by(2) {
        let a = p[i].map(|x| (2.5 * x).round() as i32);
        let b = p[(i + 1) % 16].map(|x| (2.5 * x).round() as i32);
        let c = p[i - 1].map(|x| (2.5 * x).round() as i32);
        let incoming = Path::new(c, a, 0, pins[i - 1].unwrap() % 2 == 1);
        let outgoing = Path::new(a, b, 0, pins[i].unwrap() % 2 == 1);
        assert_eq!(gap(incoming.dirs[1], outgoing.dirs[0]), 4, "interchange {i}");
    }
}

#[test]
fn large_network_broad_return_loop_with_two_exits() {
    let (mut g, _) = embedded_loop(6, 4.);
    g.edges[6].lines[0] = 0;
    g.nodes.push(Node { at: [-5., 0.], station: Some(100), lines: vec![0] });
    g.edges.push(Edge { ends: [3, 100], lines: vec![0] });
    assert_eq!(circuits(&g).iter().map(Vec::len).collect::<Vec<_>>(), [6]);
}

#[test]
fn large_network_express_chord_clears_the_ring() {
    let (g, targets) = embedded_loop(24, 4.);
    let ring: Vec<_> = (0..24).collect();
    // An express line bypasses just one station. The perimeter must
    // turn between its platforms so that the chord can pass inside.
    for i in 0..22 {
        let mut g = g.clone();
        g.edges.push(Edge { ends: [i, i + 2], lines: vec![2] });
        let adj = rotation(&g, &targets).unwrap();
        let mesh = Mesh::new(&g, &targets, &adj, std::slice::from_ref(&ring), 2.5);
        let cell = |v: usize| mesh.targets[v].map(|x| (2.5 * x).round() as i32);
        let (a, b, c) = (cell(i), cell(i + 1), cell(i + 2));
        assert!(mesh.pinned && !on(point(b), point(a), point(c)), "chord {i}: {a:?} {b:?} {c:?}");
    }
}

#[test]
fn large_network_chord_keeps_a_pivot_between_fixed_stops() {
    let (mut g, mut targets) = embedded_loop(24, 4.);
    let ring: Vec<_> = (0..24).collect();
    g.nodes.push(Node { at: [2., 1.], station: Some(100), lines: vec![2] });
    targets.push([2., 1.]);
    for v in [2, 4] {
        g.edges.push(Edge { ends: [v, 100], lines: vec![2] });
    }
    let adj = rotation(&g, &targets).unwrap();
    let mesh = Mesh::new(&g, &targets, &adj, &[ring], 2.5);
    assert!(mesh.active.contains(&100));
}

#[test]
fn crowded_interchanges_settle_without_long_detours() {
    // Four lines leave each hub on the same two sides, so all eight ports
    // are taken and the arms can only turn together. A single hub with one
    // contact left used to discard the drawing of all the others.
    let (mut points, mut lines) = (Vec::new(), Vec::new());
    for hub in 0..8 {
        let centre = [(hub % 4) as f64 * 6., (hub / 4) as f64 * 6.];
        let node = points.len();
        points.push(centre);
        for line in 0..4 {
            let mut ends = [[0; 2]; 2];
            for (side, end) in ends.iter_mut().enumerate() {
                let turn = side as f64 * std::f64::consts::PI + line as f64 * 0.12 + ((7 * hub + 5 * line) % 11) as f64 * 0.01;
                let angle = hub as f64 * 2.4 + turn;
                let near = 0.7 + ((5 * hub + 3 * line + 2 * side) % 7) as f64 * 0.1;
                let far = 1.8 + ((3 * hub + 5 * line + side) % 7) as f64 * 0.1;
                *end = [near, far].map(|r| {
                    points.push([centre[0] + r * crate::math::cos(angle), centre[1] + r * crate::math::sin(angle)]);
                    points.len() - 1
                });
            }
            let [[a, b], [c, d]] = ends;
            lines.push([b, a, node, c, d]);
        }
    }
    let mut g = station_graph(&points, []);
    for (line, stops) in lines.iter().enumerate() {
        add_line(&mut g, line, stops);
    }
    // A single start still gives up, so that the others can compete first.
    assert!(trial(&g, &points, &Options::default(), 0).unwrap().paths.iter().any(|p| p.len() > 3));
    check(&g, &lay_out(&g, &points, &Options::default()).unwrap());
}

#[test]
fn ring_selection_keeps_the_inner_loop_when_outer_tracks_cross() {
    // Two outer circuits meet at crossings 30 and 31. The innermost
    // loop has no contested ports, even though it has fewer stops.
    let mut g = Graph::default();
    for i in 0..35 {
        g.nodes.push(Node { station: (i < 30).then_some(i), ..Node::default() });
    }
    let outer: Vec<_> = (0..12).chain(30..35).collect();
    let middle: Vec<_> = (12..22).chain(30..32).collect();
    let inner: Vec<_> = (22..30).collect();
    let mut rings = vec![outer, middle.clone(), inner.clone()];
    select_perimeters(&g, &mut rings);
    assert_eq!(rings, [middle, inner]);
}

#[test]
fn ring_with_one_or_two_spurs_has_a_symmetric_routed_outline() {
    // Initial smoothing treats the spurs as part of the trunk. The lattice
    // must recover the loop even when no ring was fixed during smoothing.
    let mut g = Graph::default();
    for i in 0..24 {
        let (y, x) = crate::math::sin_cos(std::f64::consts::TAU * i as f64 / 24.);
        g.nodes.push(Node { at: [x, y], station: Some(i), lines: vec![0] });
        g.edges.push(Edge { ends: [i, (i + 1) % 24], lines: vec![0] });
    }
    for (v, x) in [(0, 2.), (12, -2.)] {
        let tip = g.nodes.len();
        g.nodes.push(Node { at: [x, 0.], station: Some(tip), lines: vec![0] });
        g.edges.push(Edge { ends: [v, tip], lines: vec![0] });
        let opt = Options::default();
        let p = shape::plan(&g, &opt);
        let loops = circuits(&g);
        assert_eq!(loops.iter().map(Vec::len).collect::<Vec<_>>(), [24]);
        let m = Mesh::new(&g, &p, &rotation(&g, &p).unwrap(), &loops, 2.5);
        assert!(m.pins[..24].iter().all(Option::is_some));
        assert!(m.pins[24..].iter().all(Option::is_none));
        let r = lay_out(&g, &p, &opt).unwrap();
        check_geometry(&g, &r, false, true);
        let mut sides = [0.; 8];
        for path in &r.paths[..24] {
            for &[a, b] in path.array_windows() {
                let heading = (angle(a, b) / std::f64::consts::FRAC_PI_4).round() as i32;
                sides[heading.rem_euclid(8) as usize] += shape::distance(a, b);
            }
        }
        for i in 0..4 {
            assert!(sides[i] > 0. && (sides[i] - sides[i + 4]).abs() < 1e-7, "{sides:?}");
        }
    }
}

#[test]
fn a_triangular_branch_does_not_hide_the_longer_circuit() {
    let (mut g, _) = embedded_loop(13, 4.);
    // One extra path from the first station to its neighbour with a tail.
    let tip = g.nodes.len();
    for point in [[5., 1.], [6., 1.]] {
        g.nodes.push(Node { at: point, station: Some(g.nodes.len()), lines: vec![0] });
    }
    for w in [0, 1, tip + 1] {
        g.edges.push(Edge { ends: [tip, w], lines: vec![0] });
    }
    let loops = circuits(&g);
    assert_eq!(loops.len(), 1);
    assert_eq!(loops[0].len(), 13);
    assert!(!loops[0].contains(&tip));
}

#[test]
fn ring_frames_in_extended_networks() {
    for (city, minimum, limit) in [("moscow", 0.92, 0.12), ("beijing", 0.999, 0.08), ("hamburg", 0.9, 0.), ("oslo", 0.9, 0.)] {
        let bytes = match std::fs::read(format!("../../world/{city}.json")) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            result => result.unwrap(),
        };
        let net = crate::canonical_network(serde_json::from_slice(&bytes).unwrap());
        let opt = Options::default();
        let layout = crate::lay_out_detailed(&net, &opt).unwrap();
        let q = &layout.report;
        let mut shapes: Vec<_> = q.ring_shapes.iter().filter(|s| s.stops >= 8).collect();
        shapes.sort_by_key(|s| s.stops);
        assert_eq!(
            shapes.len(),
            match city {
                "moscow" => 3,
                "beijing" => 2,
                _ => 1,
            }
        );
        assert!(shapes.iter().all(|s| s.symmetry >= minimum), "{city} {shapes:?}");
        if let [inner, belt, ..] = shapes.as_slice() {
            assert!(shape::distance(inner.centre, belt.centre) <= inner.width * limit, "{city} {shapes:?}");
        }
        if city != "moscow" {
            continue;
        }
        let g = graph::build(&net).unwrap();
        let adj = rotation(&g, &shape::plan(&g, &opt)).unwrap();
        let mut crossings = 0;
        for (v, es) in adj.iter().enumerate() {
            if g.nodes[v].station.is_some() || !es.iter().all(|&e| shapes.iter().any(|s| g.edges[e].lines.contains(&s.line))) {
                continue;
            }
            crossings += 1;
            let directions: Vec<_> = es
                .iter()
                .map(|&e| {
                    let pts = &layout.map.tracks[e].points;
                    let (i, j) = if g.edges[e].ends[0] == v { (0, 1) } else { (pts.len() - 1, pts.len() - 2) };
                    (angle(pts[i], pts[j]) / std::f64::consts::FRAC_PI_4).round() as i32
                })
                .collect();
            assert_eq!(directions.len(), 4);
            for i in 0..2 {
                assert_eq!((directions[i] - directions[i + 2]).rem_euclid(8), 4);
            }
        }
        assert_eq!(crossings, 2);
    }
}
