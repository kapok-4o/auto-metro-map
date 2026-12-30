use auto_metro_map::{
    graph,
    model::{Line, Point, Station},
    shape, Network, Options,
};

fn parent(child: usize) -> usize {
    (child - 1) / 2
}

fn children(station: usize) -> [usize; 2] {
    [2 * station + 1, 2 * station + 2]
}

fn tree(depth: usize, seed: u32) -> Network {
    let mut state = seed;
    let mut sample = || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        f64::from(state) / f64::from(u32::MAX)
    };

    // Each row bisects the previous row's intervals. Keeping stops in the
    // middle quarter puts the two children strictly on opposite sides.
    let mut stations = Vec::new();
    let mut lat = 0.0;
    for level in 0..=depth {
        let count = 1 << level;
        let width = 0.08 / count as f64;
        for column in 0..count {
            let lon = width * (column as f64 + 0.375 + 0.25 * sample());
            // Reflect some trees across the diagonal to exercise both turn orders.
            let (lon, lat) = if seed & 1 == 0 { (lat, lon) } else { (lon, lat) };
            let id = stations.len().to_string();
            stations.push(Station { name: id.clone(), id, lon, lat, ..Station::default() });
        }
        lat -= 0.008 + 0.012 * sample();
    }

    // One service per leaf so each shared track carries all its through services.
    let mut lines = Vec::new();
    for leaf in stations.len() / 2..stations.len() {
        let mut path = vec![leaf.to_string()];
        let mut stop = leaf;
        while stop != 0 {
            stop = parent(stop);
            path.push(stop.to_string());
        }
        path.reverse();
        lines.push(Line { id: leaf.to_string(), paths: vec![path], ..Line::default() });
    }
    Network { stations, lines, ..Network::default() }
}

fn tree_edges(n: usize) -> Vec<[usize; 2]> {
    (0..n / 2).flat_map(|p| children(p).map(|c| [p, c])).collect()
}

fn drawing(depth: usize, seed: u32, spread: f64) -> (Vec<Point>, Vec<Point>) {
    let net = tree(depth, seed);
    let graph = graph::build(&net).unwrap_or_else(|e| panic!("seed={seed} depth={depth} {e:?}"));
    let n = (1 << (depth + 1)) - 1;
    assert_eq!(net.stations.len(), n, "seed={seed} depth={depth}");
    assert_eq!(graph.nodes.len(), n, "seed={seed} depth={depth}");
    assert_eq!(graph.node_of.len(), n, "seed={seed} depth={depth}");

    // Node numbers follow service traversal. Compare everything in station order.
    let mut actual = Vec::new();
    for edge in &graph.edges {
        let mut ends = edge.ends.map(|v| graph.nodes[v].station.unwrap_or_else(|| panic!("seed={seed} extra crossing")));
        ends.sort_unstable();
        actual.push(ends);
    }
    actual.sort_unstable();
    assert_eq!(actual, tree_edges(n), "seed={seed} depth={depth}");

    let targets = shape::plan(&graph, &Options { spread, ..Options::default() });
    assert_eq!(targets.len(), graph.nodes.len(), "seed={seed} depth={depth} spread={spread}");
    let mut raw = Vec::new();
    let mut planned = Vec::new();
    for (station, &node) in graph.node_of.iter().enumerate() {
        let v = node.unwrap_or_else(|| panic!("seed={seed} missing station {station}"));
        assert_eq!(graph.nodes[v].station, Some(station), "seed={seed}");
        raw.push(graph.nodes[v].at);
        planned.push(targets[v]);
    }
    (raw, planned)
}

fn vector([x, y]: Point, [u, v]: Point) -> Point {
    [u - x, v - y]
}

fn cross([x, y]: Point, [u, v]: Point) -> f64 {
    x * v - y * u
}

fn turn_order(points: &[Point], fork: usize, case: &str) -> [usize; 3] {
    let [left, right] = children(fork);
    let upstream = parent(fork);
    let mut neighbors = [upstream, left, right];
    let ray = |i: usize| vector(points[fork], points[i]);
    let second_half = |[x, y]: Point| y < 0.0 || (y == 0.0 && x < 0.0);
    let compare = |&a: &usize, &b: &usize| {
        let (u, v) = (ray(a), ray(b));
        second_half(u).cmp(&second_half(v)).then_with(|| cross(v, u).partial_cmp(&0.0).unwrap())
    };
    neighbors.sort_by(compare);
    for pair in neighbors.windows(2) {
        assert!(compare(&pair[0], &pair[1]).is_lt(), "{case} parent={fork} same ray to {pair:?}");
    }

    // Anchor both cycles on the incoming track, even if a ray crossed the angle cut.
    let start = neighbors.iter().position(|&i| i == upstream).unwrap();
    neighbors.rotate_left(start);
    neighbors
}

fn check_drawing(raw: &[Point], planned: &[Point], case: &str) {
    let edges = tree_edges(raw.len());
    for points in [raw, planned] {
        assert!(points.iter().flatten().all(|x| x.is_finite()), "{case} non-finite coordinate");
        let straddles = |[a, b]: [usize; 2], [c, d]: [usize; 2]| {
            let side = |p: usize| cross(vector(points[a], points[b]), vector(points[a], points[p]));
            side(c) * side(d) < 0.0
        };
        for (i, &[a, b]) in edges.iter().enumerate() {
            assert_ne!(points[a], points[b], "{case} collapsed edge {a}-{b}");
            for &other in &edges[i + 1..] {
                if other.contains(&a) || other.contains(&b) {
                    continue;
                }
                assert!(!(straddles([a, b], other) && straddles(other, [a, b])), "{case} crossing {a}-{b} and {other:?}");
            }
        }
    }

    // Only non-root internal stations have three incident tracks.
    for fork in 1..raw.len() / 2 {
        let before = turn_order(raw, fork, case);
        let after = turn_order(planned, fork, case);
        assert_eq!(after, before, "turn order changed {case} parent={fork}");
    }
}

#[test]
fn planning_preserves_turn_order_and_keeps_branches_disjoint() {
    for depth in [2, 3] {
        for seed in [17, 404, 1701, 0xc0ffee] {
            for spread in [0.0, 0.5, 1.0] {
                let (raw, planned) = drawing(depth, seed, spread);
                check_drawing(&raw, &planned, &format!("depth={depth} spread={spread} seed={seed}"));
            }
        }
    }
}

#[test]
#[should_panic(expected = "turn order changed seed=17 parent=5")]
fn swapping_sibling_leaves_reverses_their_fork_without_crossing_tracks() {
    let (raw, mut planned) = drawing(3, 17, 1.0);
    let [a, b] = children(5);
    planned.swap(a, b);
    check_drawing(&raw, &planned, "seed=17");
}
