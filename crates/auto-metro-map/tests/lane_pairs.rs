use auto_metro_map::{
    graph::{Edge, Graph, Node},
    model::Point,
    order::{bundle, count_crossings},
    route::Routed,
};

fn tracks(points: &[Point], edges: &[([usize; 2], &[usize])]) -> (Graph, Routed) {
    let mut graph = Graph::default();
    for (i, &at) in points.iter().enumerate() {
        let mut lines: Vec<_> =
            edges.iter().filter(|(ends, _)| ends.contains(&i)).flat_map(|(_, lines)| lines.iter().copied()).collect();
        lines.sort_unstable();
        lines.dedup();
        graph.nodes.push(Node { station: Some(i), at, lines });
        graph.node_of.push(Some(i));
    }
    let mut routed = Routed { at: points.to_vec(), paths: Vec::new() };
    for &(ends, lines) in edges {
        graph.edges.push(Edge { ends, lines: lines.to_vec() });
        routed.paths.push(ends.map(|i| points[i]).to_vec());
    }
    (graph, routed)
}

fn split() -> (Graph, Routed) {
    tracks(&[[0., 0.], [1., 0.], [2., -1.], [2., 1.]], &[([0, 1], &[0, 1, 2]), ([1, 2], &[0, 1]), ([1, 3], &[2])])
}

#[test]
fn only_pairs_taking_different_exits_can_cross() {
    let (graph, routed) = split();
    let original = format!("{graph:?} {routed:?}");
    let mut reversed = graph.clone();
    let mut reversed_routes = routed.clone();
    for (edge, path) in reversed.edges.iter_mut().zip(&mut reversed_routes.paths) {
        edge.ends.reverse();
        path.reverse();
    }

    // Facing east, 0 and 1 take the upper exit together. Each one to the right of 2 crosses it.
    let cases = [([0, 1, 2], 0), ([1, 0, 2], 0), ([0, 2, 1], 1), ([1, 2, 0], 1), ([2, 0, 1], 2), ([2, 1, 0], 2)];
    for (lanes, crossings) in cases {
        for together in [[0, 1], [1, 0]] {
            let mut order = [lanes.to_vec(), together.to_vec(), vec![2]];
            assert_eq!(count_crossings(&graph, &routed, &order), crossings, "{order:?}");
            for row in &mut order {
                row.reverse();
            }
            assert_eq!(count_crossings(&reversed, &reversed_routes, &order), crossings, "reversed {order:?}");
        }
    }
    assert_eq!(format!("{graph:?} {routed:?}"), original);
}

#[test]
fn missing_orders_and_lanes_leave_only_complete_pairs() {
    let (graph, routed) = split();
    assert_eq!(count_crossings(&graph, &routed, &[]), 0);
    for (lanes, crossings) in [(vec![2, 0, 1], 2), (vec![2, 0], 1), (vec![2, 1], 1), (vec![1, 0], 0), (vec![2], 0), (vec![], 0)] {
        let order = [lanes];
        assert_eq!(count_crossings(&graph, &routed, &order), crossings, "{order:?}");
    }
}

#[test]
fn a_shared_exit_still_excludes_the_pair_when_one_line_also_goes_straight() {
    // At the west end, 0 goes straight or shares the northeast branch with 1.
    // Looking east, 2's northwest exit lies between those directions. Only
    // 1 before 2 and 2 before 0 matter, even when we rotate the whole junction.
    let points = [[0., 0.], [1., 0.], [-1., 0.], [1., -1.], [-2., -1.]];
    let edges: &[([usize; 2], &[usize])] = &[([0, 1], &[0, 1, 2]), ([0, 2], &[0]), ([0, 3], &[0, 1]), ([0, 4], &[2])];
    for at in [points, points.map(|[x, y]| [-y, x])] {
        let (graph, routed) = tracks(&at, edges);
        for (lanes, crossings) in [([1, 2, 0], 0), ([0, 1, 2], 1), ([0, 2, 1], 2)] {
            let order = [lanes.to_vec(), vec![0], vec![0, 1], vec![2]];
            assert_eq!(count_crossings(&graph, &routed, &order), crossings, "{at:?} {lanes:?}");
        }
    }
}

#[test]
fn disconnected_splits_add_and_bundle_matches_the_best_sample() {
    // The same two lines split in opposite directions on disconnected tracks.
    let (graph, routed) = tracks(
        &[[0., 0.], [1., 0.], [2., -1.], [2., 1.], [0., 4.], [1., 4.], [2., 5.], [2., 3.]],
        &[([0, 1], &[0, 1]), ([1, 2], &[0]), ([1, 3], &[1]), ([4, 5], &[0, 1]), ([5, 6], &[0]), ([5, 7], &[1])],
    );
    let automatic = bundle(&graph, &routed);
    assert_eq!(automatic.len(), graph.edges.len());
    for (mut lanes, edge) in automatic.iter().cloned().zip(&graph.edges) {
        lanes.sort_unstable();
        assert_eq!(lanes, edge.lines);
    }
    let cost = count_crossings(&graph, &routed, &automatic);
    for (first, a) in [([0, 1], 0), ([1, 0], 1)] {
        for (second, b) in [([1, 0], 0), ([0, 1], 1)] {
            let sample = [first.to_vec(), vec![0], vec![1], second.to_vec(), vec![0], vec![1]];
            let crossings = count_crossings(&graph, &routed, &sample);
            assert_eq!(crossings, a + b, "{sample:?}");
            assert_eq!(count_crossings(&graph, &routed, &sample[..3]), a);
            assert!(cost <= crossings, "{automatic:?} lost to {sample:?}");
        }
    }
}

#[test]
fn a_fourth_line_crossing_three_lanes_does_not_reverse_their_order() {
    let (mut graph, routed) = tracks(
        &[[0., 0.], [2., 0.], [1., -1.], [1., 1.], [1., 0.], [3., -1.], [3., 0.], [3., 1.]],
        &[
            ([0, 4], &[0, 1, 2]),
            ([1, 4], &[0, 1, 2]),
            ([2, 4], &[3]),
            ([3, 4], &[3]),
            ([1, 5], &[0]),
            ([1, 6], &[1]),
            ([1, 7], &[2]),
        ],
    );
    graph.nodes[4].station = None;
    let order = bundle(&graph, &routed);
    assert_eq!(order[0], [0, 1, 2]);
    assert_eq!(order[1], [2, 1, 0]);
    assert_eq!(count_crossings(&graph, &routed, &order), 0);
}

#[test]
fn the_express_lane_cannot_swap_back_at_a_local_stop_next_to_the_cut() {
    let (mut graph, routed) = tracks(
        &[[0., 0.], [1., 0.], [3., 0.], [2., -1.], [2., 1.], [2., 0.], [4., 1.], [4., -1.]],
        &[
            ([0, 1], &[0, 1]),
            ([1, 5], &[0, 1]),
            ([2, 5], &[0, 1]),
            ([3, 5], &[2]),
            ([4, 5], &[2]),
            ([2, 6], &[0]),
            ([2, 7], &[1]),
        ],
    );
    graph.nodes[1].lines = vec![0];
    graph.nodes[5].station = None;
    let order = bundle(&graph, &routed);
    assert_eq!(order[0], [1, 0]);
    assert_eq!(order[0], order[1]);
    assert_eq!(order[2], [0, 1]);
    assert_eq!(count_crossings(&graph, &routed, &order), 0);
}
