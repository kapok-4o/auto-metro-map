use auto_metro_map::{
    graph::{self, Graph},
    model::{Line, Point, Station},
    route::{self, Routed},
    shape, Network, Options,
};
use std::collections::BTreeMap;

const EPS: f64 = 1e-8;

fn grid(rows: usize, cols: usize, mut seed: u32) -> Vec<Vec<Point>> {
    // Keep each stop within a tenth of a grid step on each axis.
    let mut jitter = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        0.2 * (f64::from(seed) / f64::from(u32::MAX) - 0.5)
    };
    (0..rows).map(|r| (0..cols).map(|c| [c as f64 + jitter(), r as f64 + jitter()]).collect()).collect()
}

fn route_grid(points: &[Vec<Point>], seed: u32) -> (Graph, Routed) {
    let (rows, cols) = (points.len(), points[0].len());
    eprintln!("seed={seed} rows={rows} cols={cols}");
    let mut net = Network::default();
    for (i, &[x, y]) in points.iter().flatten().enumerate() {
        net.stations.push(Station {
            id: i.to_string(),
            name: format!("Stop {i}"),
            lon: x * 0.01,
            lat: -y * 0.01,
            ..Station::default()
        });
    }
    for r in 0..rows {
        let path = (0..cols).map(|c| (r * cols + c).to_string()).collect();
        net.lines.push(Line { id: format!("R{r}"), paths: vec![path], ..Line::default() });
    }
    for c in 0..cols {
        let path = (0..rows).map(|r| (r * cols + c).to_string()).collect();
        net.lines.push(Line { id: format!("C{c}"), paths: vec![path], ..Line::default() });
    }

    let graph = graph::build(&net).unwrap();
    let options = Options::default();
    let targets = shape::plan(&graph, &options);
    let routed = route::lay_out(&graph, &targets, &options).unwrap();
    (graph, routed)
}

#[derive(Debug, PartialEq)]
enum PathError {
    Endpoints,
    NonFinite(usize),
    ZeroLength(usize),
    OffAxis(usize),
}

fn check_path(path: &[Point], [start, end]: [Point; 2]) -> Result<(), PathError> {
    if path.len() < 2 || path.first() != Some(&start) || path.last() != Some(&end) {
        return Err(PathError::Endpoints);
    }
    for (i, [a, b]) in path.array_windows().enumerate() {
        let dx = (b[0] - a[0]).abs();
        let dy = (b[1] - a[1]).abs();
        if !dx.is_finite() || !dy.is_finite() {
            return Err(PathError::NonFinite(i));
        }
        if dx <= EPS && dy <= EPS {
            return Err(PathError::ZeroLength(i));
        }
        if dx > EPS && dy > EPS && (dx - dy).abs() > EPS {
            return Err(PathError::OffAxis(i));
        }
    }
    Ok(())
}

fn check_grid(points: &[Vec<Point>], seed: u32) {
    let (rows, cols) = (points.len(), points[0].len());
    let (graph, routed) = route_grid(points, seed);
    assert_eq!(graph.nodes.len(), rows * cols);
    assert_eq!(graph.node_of.len(), rows * cols);
    assert_eq!(routed.at.len(), graph.nodes.len());
    assert_eq!(routed.paths.len(), graph.edges.len());

    // Count right and down neighbours once, in input station order.
    let mut expected = BTreeMap::new();
    for i in 0..rows * cols {
        let (r, c) = (i / cols, i % cols);
        let v = graph.node_of[i].expect("missing station");
        assert_eq!(graph.nodes[v].station, Some(i));
        assert_eq!(graph.nodes[v].lines, [r, rows + c]);
        let p = routed.at[v];
        assert!(p.into_iter().all(f64::is_finite), "station {i} at {p:?}");
        assert!(!routed.at[..v].contains(&p), "station {i} overlaps another stop at {p:?}");

        if c + 1 < cols {
            expected.insert([i, i + 1], r);
        }
        if r + 1 < rows {
            expected.insert([i, i + cols], rows + c);
        }
    }

    for (edge, path) in graph.edges.iter().zip(&routed.paths) {
        let mut pair = edge.ends.map(|v| graph.nodes[v].station.unwrap());
        pair.sort_unstable();
        let line = expected.remove(&pair).unwrap_or_else(|| panic!("unexpected or duplicate hop {pair:?}"));
        assert_eq!(edge.lines, [line], "hop {pair:?}");

        // Only the station pair is unordered. The path follows the edge's stored direction.
        let ends = edge.ends.map(|v| routed.at[v]);
        assert_eq!(check_path(path, ends), Ok(()), "hop {pair:?} expected {ends:?}, got {path:?}");
    }
    assert!(expected.is_empty(), "missing hops {expected:?}");
}

#[test]
fn every_grid_hop_follows_its_edge_in_eight_directions() {
    for seed in [7, 1701] {
        for (rows, cols) in [(2, 3), (3, 3)] {
            let points = grid(rows, cols, seed);
            check_grid(&points, seed);
            let transposed: Vec<Vec<_>> = (0..cols).map(|c| points.iter().map(|row| [row[c][1], row[c][0]]).collect()).collect();
            check_grid(&transposed, seed);
        }
    }
}

#[test]
fn rejects_a_shifted_endpoint_even_when_the_segment_keeps_its_direction() {
    let seed = 7;
    let (graph, routed) = route_grid(&grid(3, 3, seed), seed);
    let ends = graph.edges[0].ends.map(|v| routed.at[v]);
    let path = &routed.paths[0];
    assert_eq!(check_path(path, ends), Ok(()));

    let last = path.len() - 1;
    for (i, neighbour) in [(0, 1), (last, last - 1)] {
        let mut shifted = path.clone();
        shifted[i] = [0, 1].map(|axis| (path[i][axis] + path[neighbour][axis]) / 2.);
        assert_eq!(check_path(&shifted, ends), Err(PathError::Endpoints));
    }
}

#[test]
fn rejects_an_off_axis_bend_between_correct_endpoints() {
    let seed = 1701;
    let (graph, routed) = route_grid(&grid(2, 3, seed), seed);
    let ends = graph.edges[0].ends.map(|v| routed.at[v]);
    let path = &routed.paths[0];
    assert_eq!(check_path(path, ends), Ok(()));

    let mut bent = path.clone();
    let [x, y] = bent[0];
    bent.insert(1, [x + 0.25, y + 0.125]);
    assert_eq!(check_path(&bent, ends), Err(PathError::OffAxis(0)));
}
