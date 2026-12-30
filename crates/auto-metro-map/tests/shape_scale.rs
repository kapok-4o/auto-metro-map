use auto_metro_map::{
    graph::{Edge, Graph, Node},
    model::Point,
    shape::plan,
    Options,
};

fn chain(points: &[Point], path: &[usize]) -> Graph {
    // Station order deliberately differs from node order.
    let stations = (0..points.len()).rev();
    let nodes = points.iter().zip(stations.clone()).map(|(&at, i)| Node { at, station: Some(i), lines: vec![0] }).collect();
    let edges = path.windows(2).map(|w| Edge { ends: [w[0], w[1]], lines: vec![0] }).collect();
    Graph { nodes, edges, node_of: stations.map(Some).collect(), ..Graph::default() }
}

#[track_caller]
fn planned(graph: &Graph, spread: f64) -> Vec<Point> {
    let before = graph.clone();
    let points = plan(graph, &Options { spread, ..Options::default() });
    assert_eq!(points.len(), before.nodes.len());
    assert!(points.iter().flatten().all(|x| x.is_finite()), "spread {spread}: {points:?}");

    // Float equality would miss a changed zero sign and reject an unchanged NaN.
    assert_eq!(graph.nodes.len(), before.nodes.len());
    for (node, old) in graph.nodes.iter().zip(before.nodes) {
        assert_eq!(node.at.map(f64::to_bits), old.at.map(f64::to_bits));
        assert_eq!(node.station, old.station);
        assert_eq!(node.lines, old.lines);
    }
    assert_eq!(graph.edges.len(), before.edges.len());
    for (edge, old) in graph.edges.iter().zip(before.edges) {
        assert_eq!(edge.ends, old.ends);
        assert_eq!(edge.lines, old.lines);
    }
    assert_eq!(graph.links, before.links);
    assert_eq!(graph.node_of, before.node_of);
    points
}

#[track_caller]
fn assert_points(actual: &[Point], expected: &[Point]) {
    assert_eq!(actual.len(), expected.len());
    for (i, (p, q)) in actual.iter().zip(expected).enumerate() {
        assert!(length(delta(*p, *q)) < 1e-10, "node {i}: got {p:?}, expected {q:?}");
    }
}

#[test]
fn zero_spread_uses_the_upper_median_of_nonzero_hops_in_node_order() {
    // Node 1 is isolated. Nodes 0 and 4 share a location. The other hops
    // measure 2, 5, 10 and 20, so one grid cell spans 10 input units.
    let graph = chain(&[[-6., -6.], [-13., -1.], [-3., -2.], [-8., -6.], [-6., -6.], [-9., 6.], [11., 6.]], &[3, 0, 4, 2, 5, 6]);
    check_spread_limits(&graph, &[[0.7, 0.], [0., 0.5], [1., 0.4], [0.5, 0.], [0.7, 0.], [0.4, 1.2], [2.4, 1.2]]);
}

#[track_caller]
fn check_spread_limits(graph: &Graph, expected: &[Point]) {
    let zero = planned(graph, 0.0);
    assert_points(&zero, expected);
    for spread in [-0.25, f64::NEG_INFINITY, f64::NAN, f64::INFINITY] {
        assert_eq!(planned(graph, spread), zero, "spread {spread}");
    }
    let one = planned(graph, 1.0);
    for spread in [1.25, f64::MAX] {
        assert_eq!(planned(graph, spread), one, "spread {spread}");
    }
}

#[test]
fn no_usable_hops_leave_isolated_nodes_in_input_units() {
    check_spread_limits(&chain(&[[-7., -3.]], &[]), &[[0., 0.]]);
    check_spread_limits(&chain(&[[-7., -3.]; 3], &[0, 1, 2]), &[[0., 0.]; 3]);
    let points = [[-2., -4.], [3., -9.], [-2., -4.]];
    let expected = [[0., 5.], [5., 0.], [0., 5.]];
    check_spread_limits(&chain(&points, &[0, 2]), &expected);
    let isolated = chain(&points, &[]);
    check_spread_limits(&isolated, &expected);
    assert_points(&planned(&isolated, 0.5), &expected);
}

#[test]
fn invalid_components_are_zeroed_and_finite_extremes_are_bounded_per_axis() {
    let graph = chain(&[[f64::MIN, f64::NAN], [-0., f64::NEG_INFINITY], [f64::INFINITY, -5e11], [f64::MAX, 5e11]], &[0, 1, 2]);
    check_spread_limits(&graph, &[[0., 0.5], [1., 0.5], [1., 0.], [2., 1.]]);
}

fn delta([x, y]: Point, [u, v]: Point) -> Point {
    [u - x, v - y]
}

fn length([x, y]: Point) -> f64 {
    (x * x + y * y).sqrt()
}

#[test]
fn zero_spread_preserves_length_ratios_and_headings_across_changes_of_origin_and_units() {
    // Directed hops of lengths 5, 12 and 13. Small units expose a wrong
    // initial divisor that a second normalization could otherwise hide.
    let source = [[-14., 1.], [-11., -3.], [-11., -15.], [-23., -10.]];
    let expected = [[0.75, 16. / 12.], [1., 1.], [1., 0.], [0., 5. / 12.]];
    for (scale, dx, dy) in [(1., 0., 0.), (1., 50., -20.), (1e-6, 0., 0.), (7., 17., 30.)] {
        let input = source.map(|[x, y]| [scale * x + dx, scale * y + dy]);
        let graph = chain(&input, &[0, 1, 2, 3]);
        let points = planned(&graph, 0.0);
        assert_points(&points, &expected);
        for edge in &graph.edges {
            let [a, b] = edge.ends;
            let v = delta(input[a], input[b]);
            let w = delta(points[a], points[b]);
            let ratio = length(w) / length(v);
            assert!((ratio * (12. * scale) - 1.).abs() < 1e-10, "edge {a}-{b}, scale {scale}, ratio {ratio}");
            let error = delta(w, v.map(|x| x * ratio));
            assert!(length(error) < 1e-10, "edge {a}-{b} changed direction from {v:?} to {w:?}");
        }
    }
}

#[test]
fn positive_spread_opens_the_short_hop_of_an_uneven_chain() {
    let graph = chain(&[[-10., -3.], [-9., -3.], [-6., -3.], [4., -3.]], &[0, 1, 2, 3]);
    check_spread_limits(&graph, &[[0., 0.], [1. / 3., 0.], [4. / 3., 0.], [14. / 3., 0.]]);
    for spread in [0.5, 1.0] {
        let points = planned(&graph, spread);
        assert!(points.windows(2).all(|pair| pair[0][0] < pair[1][0]));
        assert!(length(delta(points[0], points[1])) >= 0.8, "{points:?}");
    }
}

#[test]
fn invalid_tracks_and_walks_do_not_change_the_pull_of_a_valid_transfer() {
    let mut graph = chain(&[[-1., -2.], [1., -2.], [-1., 6.], [1., 6.]], &[0, 1]);
    graph.edges.push(Edge { ends: [2, 3], lines: vec![0] });
    let apart = planned(&graph, 0.6);
    graph.links.push([0, 2]);
    let linked = planned(&graph, 0.6);
    let gap = |p: &[Point]| length(delta(p[0], p[2]));
    assert!(gap(&linked) < gap(&apart), "{apart:?} -> {linked:?}");

    let n = graph.nodes.len();
    for ends in [[n, 0], [1, n], [2, 2]] {
        graph.edges.push(Edge { ends, lines: vec![0] });
        graph.links.push(ends);
    }
    assert_points(&planned(&graph, 0.6), &linked);
}

#[test]
fn geographic_fallback_only_enforces_minimum_spacing_above_the_degenerate_threshold() {
    // Fitting the two concentric squares to identical rings would introduce
    // crossings. The fallback must preserve the original nested squares.
    for gap in [0., 1e-9, 0.125] {
        let mut graph = chain(
            &[
                [-0.5, -0.5],
                [0.5, -0.5],
                [0.5, 0.5],
                [-0.5, 0.5],
                [-0.25, -0.25],
                [0.25, -0.25],
                [0.25, 0.25],
                [-0.25, 0.25],
                [-gap / 2., 0.],
                [gap / 2., 0.],
            ],
            &[0, 1, 2, 3, 0],
        );
        for ends in [[4, 5], [5, 6], [6, 7], [7, 4], [8, 9]] {
            graph.edges.push(Edge { ends, lines: vec![0] });
        }
        let points = planned(&graph, 0.6);
        if gap <= 1e-9 {
            assert_points(&points, &planned(&graph, 0.0));
        } else {
            let shortest = length(delta(points[8], points[9]));
            assert!((0.8..0.800001).contains(&shortest), "{points:?}");
            assert!((length(delta(points[0], points[1])) / shortest - 8.).abs() < 1e-10);
        }
    }
}

#[test]
fn a_crowded_ring_can_expand_to_keep_its_inner_hop() {
    // The geographic fallback would leave every side more than three
    // times as long as the interior hop. A larger fitted ring has room for it.
    let mut graph = chain(&[[1., 2.], [-2., 0.], [1., -2.], [-0.5, 0.], [0.5, 0.]], &[0, 1, 2, 0]);
    graph.edges.push(Edge { ends: [3, 4], lines: vec![0] });
    let points = planned(&graph, 0.6);
    let inner = length(delta(points[3], points[4]));
    assert!(inner >= 0.8, "{points:?}");
    for edge in &graph.edges[..3] {
        let [a, b] = edge.ends;
        let side = length(delta(points[a], points[b]));
        assert!((1.0..2.0).contains(&(side / inner)), "{points:?}");
    }
}
